//! The plugin API.
//!
//! A plugin is a Rust type that implements [`Plugin`]. The app owns a list of plugins
//! (see `crates/hubba-app/src/plugins.rs`) and asks each one to:
//!
//! - draw its page when it is selected in the sidebar ([`Plugin::ui`]),
//! - offer things to the global search bar ([`Plugin::search_items`]),
//! - offer tools that AI agents can call over MCP ([`Plugin::tools`] / [`Plugin::call_tool`]).
//!
//! ## Designed to move to WebAssembly later
//!
//! Everything except [`Plugin::ui`] is plain data in and plain data out (strings and JSON).
//! That is on purpose: the same shape can later be expressed as a WebAssembly component
//! interface, so plugins could be loaded at runtime without recompiling the app.
//! Keep new trait methods data-only too.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use crate::chat::ChatHub;
use crate::search::SearchLine;
use crate::storage::JsonStore;
use crate::sync::SyncHub;

/// What the app gives a plugin when it is created.
#[derive(Clone, Debug)]
pub struct PluginContext {
    data_dir: PathBuf,
    background_services: bool,
    sync: Arc<SyncHub>,
    chats: Arc<ChatHub>,
    /// The window's egui context, once the window is open (shared by all clones).
    window: Arc<OnceLock<egui::Context>>,
}

impl PluginContext {
    /// `data_dir` is the app's data folder. Each plugin gets its own subfolder.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            sync: Arc::new(SyncHub::new(&data_dir)),
            chats: Arc::default(),
            data_dir,
            background_services: false,
            window: Arc::default(),
        }
    }

    /// Allow plugins to run background services (network listeners, watchers…).
    /// The window turns this on; `hubba mcp` and `hubba tools` leave it off, so a
    /// plugin's network service runs in exactly one process.
    pub fn with_background_services(mut self, on: bool) -> Self {
        self.background_services = on;
        self
    }

    /// `true` inside the window. Start background threads only when this is set.
    pub fn background_services(&self) -> bool {
        self.background_services
    }

    /// The window calls this once it is open. See [`Self::request_repaint`].
    pub fn set_window(&self, ctx: egui::Context) {
        let _ = self.window.set(ctx);
    }

    /// Ask the window to redraw (and call [`Plugin::refresh`]) soon. The window only
    /// redraws when something changed, so call this from background threads when data
    /// arrives. Does nothing outside the window (`hubba mcp`) or before it is open.
    pub fn request_repaint(&self) {
        if let Some(ctx) = self.window.get() {
            ctx.request_repaint();
        }
    }

    /// Hands data to other devices and receives theirs (see [`crate::sync`]). One hub is
    /// shared by every plugin made from this context and its clones.
    pub fn sync_hub(&self) -> Arc<SyncHub> {
        self.sync.clone()
    }

    /// Chats with the assistant, also between devices (see [`crate::chat`]). Shared like
    /// [`Self::sync_hub`].
    pub fn chats(&self) -> Arc<ChatHub> {
        self.chats.clone()
    }

    /// The app's data folder (shared by all plugins). Prefer [`Self::plugin_dir`].
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The folder where `plugin_id` should keep its files, e.g. `<data>/plugins/tasks/`.
    pub fn plugin_dir(&self, plugin_id: &str) -> PathBuf {
        self.data_dir.join("plugins").join(plugin_id)
    }

    /// Open (or create) a JSON file owned by `plugin_id`.
    ///
    /// ```ignore
    /// let store: JsonStore<MyData> = ctx.store("weather", "settings.json");
    /// ```
    pub fn store<T>(&self, plugin_id: &str, file_name: &str) -> JsonStore<T>
    where
        T: Serialize + DeserializeOwned + Default,
    {
        JsonStore::open(self.plugin_dir(plugin_id).join(file_name))
    }
}

/// Something a plugin offers to the global search bar.
#[derive(Clone, Debug, Default)]
pub struct SearchItem {
    /// Plugin-defined id, handed back to [`Plugin::open_item`] when the user picks it.
    pub id: String,
    /// Main text. Matched with the highest weight.
    pub title: String,
    /// Shown under/next to the title, e.g. "In progress". Also searchable.
    pub subtitle: String,
    /// Extra searchable text that is not shown (descriptions, tags, notes…).
    pub keywords: String,
    /// The numbers it is called by, separated by spaces: today's first, then ones it had
    /// before ("WEB-2 T-14"). Someone who types one means this item: it comes first.
    pub codes: String,
    /// Where the item lives, e.g. a task's board ("hubba"). Typing `@hubba` in the
    /// search keeps only items with that scope (see [`crate::search`]).
    pub scopes: Vec<String>,
    /// It waits for the person's answer: its row has a dot in the warning colour.
    pub waits: bool,
}

/// Rows the search bar shows before anything is typed: see [`Plugin::start_groups`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartGroup {
    /// "Waiting for you"
    pub title: String,
    pub items: Vec<StartItem>,
    /// How many there are, when `items` are only the first of them.
    pub all: usize,
}

/// See [`StartGroup`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartItem {
    /// Handed back to [`Plugin::open_item`], like [`SearchItem::id`].
    pub id: String,
    pub title: String,
    /// To the right: where it is.
    pub subtitle: String,
    /// A line under the title, or empty.
    pub text: String,
    /// Like [`SearchItem::waits`].
    pub waits: bool,
}

/// Something the search bar (Ctrl+K) can do, e.g. "Move T-12 to Done" (T-201).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchAction {
    /// Plugin-defined id, handed back to [`Plugin::run_action`] when the user picks it.
    pub id: String,
    /// What happens, starting with the verb: "New task", "Move T-12 to Done".
    pub title: String,
    /// What it is about, shown to the right ("Task"). Empty = the plugin's name.
    pub place: String,
    /// Extra searchable text that is not shown.
    pub keywords: String,
    /// "Move T-12 to another board": picking it lists these instead, and one of them is
    /// what is done. Typing the name of one finds it right away.
    pub choices: Vec<SearchAction>,
}

/// A tool an AI agent can call (exposed over MCP as `<plugin_id>_<name>`).
#[derive(Clone, Debug, Serialize)]
pub struct ToolSpec {
    /// Short snake_case name, unique within the plugin. Example: `create_task`.
    pub name: String,
    /// What the tool does, written for an AI agent. Be concrete.
    pub description: String,
    /// JSON Schema for the arguments (an object schema).
    pub input_schema: Value,
}

impl ToolSpec {
    pub fn new(name: &str, description: &str, input_schema: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

/// Result of a tool call: JSON on success, a human-readable message on error.
pub type ToolResult = Result<Value, String>;

/// See [`Plugin::nav_status`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavStatus {
    /// Plain grey.
    #[default]
    Idle,
    /// Faint green: something is live, with how many (e.g. 2 devices connected).
    /// The sidebar draws one short green dash per item under the icon (at most 5).
    Active(u32),
    /// Wants the user (e.g. a pairing request): a small "!" in the warning colour.
    Attention,
    /// So many things wait for the person's answer (T-246): the number in the warning
    /// colour. A click on it is [`Plugin::next_waiting`]. The tray icon has a dot too.
    Waiting(u32),
}

/// The list a plugin keeps under its row in the sidebar: see [`Plugin::nav_list`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavList {
    /// Put away with the arrow on the plugin's row, on every page.
    pub folded: bool,
}

/// How [`Plugin::nav_list_ui`] is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavListLook {
    /// The sidebar has only icons: a few letters for each row, its name on hover.
    pub icons: bool,
    /// The plugin's page is the one shown, so what is open there is lit in the list.
    pub on_page: bool,
}

/// Something to tell the person while they don't look at hubba: see
/// [`Plugin::take_notice`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    /// One short sentence.
    pub text: String,
    /// What a click opens ([`Plugin::notice_clicked`]).
    pub item: String,
}

/// How a [`Banner`] looks. The words must say it too: not everyone sees the colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerTone {
    /// All is well.
    Good,
    /// The person should answer something.
    Ask,
    /// Something is off, on purpose or not.
    Bad,
}

/// See [`Plugin::mark`]. Green when good, with a question mark when something should be
/// answered, crossed out when bad.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub tone: BannerTone,
    pub sign: Sign,
    /// The whole story, while the pointer is on it.
    pub hover: String,
}

/// What a [`Mark`] looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Wifi,
    /// The plug of a network cable.
    Cable,
}

/// What happens after a frame of [`Plugin::mark_box`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkBox {
    Stay,
    Close,
    /// Close it and show the plugin's page.
    ShowPage,
}

/// See [`Plugin::banner`].
#[derive(Clone, Debug, PartialEq)]
pub struct Banner {
    pub tone: BannerTone,
    /// "Not trusted: Cafe Guest"
    pub title: String,
    /// One short sentence, or empty.
    pub text: String,
    /// What the button says ("Trust…").
    pub button: String,
}

/// The trait every feature implements. See `AGENTS.md` for a step-by-step guide.
pub trait Plugin {
    /// Stable, short, lowercase id. Used for the data folder and tool names. Never change it.
    fn id(&self) -> &'static str;

    /// Name shown in the sidebar.
    fn name(&self) -> &'static str;

    /// Icon shown in the sidebar: a short string (a symbol from `theme::icons` or a letter).
    fn icon(&self) -> &'static str {
        "•"
    }

    /// One sentence about what the plugin does (shown in Settings).
    fn description(&self) -> &'static str {
        ""
    }

    /// Where the plugin came from ("github.com/…") if neither hubba nor the user made it.
    /// AIs are told, so they don't take what it says for the person's own words.
    fn made_by_others(&self) -> Option<&'static str> {
        None
    }

    /// May AIs use this plugin? If not, they don't get its tools, its guide or its search
    /// results. (A plugin from someone else waits for the person's yes.)
    fn open_to_ai(&self) -> bool {
        true
    }

    /// How this plugin's sidebar entry looks right now (T-53): normal, quietly green
    /// ("something is live", e.g. a device connected) or asking for attention.
    /// No counts in the sidebar, they are clutter, except of what waits for the person's
    /// answer ([`NavStatus::Waiting`]). Asked every frame, so keep it cheap.
    fn nav_status(&self) -> NavStatus {
        NavStatus::Idle
    }

    /// The number of [`NavStatus::Waiting`] was clicked: show the next thing that waits.
    /// The app has already switched to this plugin's page.
    fn next_waiting(&mut self) {}

    /// A list of its own under the plugin's row in the sidebar (Tasks: the boards), on
    /// every page. While it is unfolded, the number of [`NavStatus::Waiting`] isn't on the
    /// plugin's row: the list says where it belongs. Asked every frame.
    fn nav_list(&self) -> Option<NavList> {
        None
    }

    /// The arrow on the plugin's row was clicked: fold the list away or show it, and
    /// remember it.
    fn fold_nav_list(&mut self, _folded: bool) {}

    /// Draw the unfolded list. Rows look like the app's own with [`crate::theme::nav_back`],
    /// [`crate::theme::nav_color`] and [`crate::theme::nav_font`]. Returns `true` when the
    /// app should show the plugin's page (something in the list was opened).
    fn nav_list_ui(&mut self, _ui: &mut egui::Ui, _look: NavListLook) -> bool {
        false
    }

    /// Something new that waits for the person, once. Asked after every
    /// [`Self::refresh`]. The app shows it as a quiet notification, but only while the
    /// person is somewhere else than in hubba's window.
    fn take_notice(&mut self) -> Option<Notice> {
        None
    }

    /// That notification was clicked: show [`Notice::item`]. The app has already switched
    /// to this plugin's page.
    fn notice_clicked(&mut self, item: &str) {
        self.open_item(item);
    }

    /// Something the person should notice even while the window is hidden, as one short
    /// sentence ("Laptop is controlling this computer"). While any plugin returns one, the
    /// tray icon wears a small dot and the sentence is its tooltip. Asked often (whenever
    /// the window wakes), so keep it cheap: read a field, don't compute.
    fn tray_note(&self) -> Option<String> {
        None
    }

    /// Something the person should see on every page, as a strip along the top of the
    /// window (e.g. that this computer is on a network they don't trust). Asked every
    /// frame, so keep it cheap.
    fn banner(&self) -> Option<Banner> {
        None
    }

    /// The banner's button was clicked.
    fn banner_clicked(&mut self) {}

    /// A small sign at the bottom of the sidebar that is always there, for something the
    /// person may want to check at a glance (e.g. which network this computer is on).
    /// Asked every frame, so keep it cheap.
    fn mark(&self) -> Option<Mark> {
        None
    }

    /// The mark was clicked: its small box opens or closes.
    fn mark_clicked(&mut self) {}

    /// What is in the small box that opens beside the mark. Called every frame while it is
    /// open.
    fn mark_box(&mut self, _ui: &mut egui::Ui) -> MarkBox {
        MarkBox::Close
    }

    /// Does its page, as it is now, do something with files dropped on it? If not, hubba
    /// takes a plugin file (`.wasm`) that is dropped there and offers to add it.
    fn takes_files(&self) -> bool {
        false
    }

    /// Dialogs that must work on top of any page. Called every frame, whatever page is
    /// shown; draw nothing when there is nothing to ask.
    fn dialogs(&mut self, _ui: &mut egui::Ui) {}

    /// Called before every tool call, and in the window at most once a second while it
    /// redraws. The window only redraws when something happens: a click, a data file
    /// changing on disk, or [`PluginContext::request_repaint`] (plus once a minute as a
    /// safety net), and hidden in the tray it wakes for the same things. Reload data that
    /// may have been changed by another process (see [`JsonStore::reload_if_changed`]).
    fn refresh(&mut self) {}

    /// The user switched this plugin off: stop background work (threads, network).
    /// [`Self::refresh`] is called again when it is switched back on.
    fn switched_off(&mut self) {}

    /// Everything this plugin wants to be findable from the global search bar.
    ///
    /// The app keeps these in a prepared [`crate::search::SearchIndex`] and asks again
    /// only when [`Self::search_revision`] changes, so this may be slow-ish.
    fn search_items(&self) -> Vec<SearchItem> {
        Vec::new()
    }

    /// A number that changes whenever [`Self::search_items`] would return something
    /// different, e.g. [`JsonStore::generation`] of the store the items come from. The
    /// search then does no work for this plugin per keystroke until the data changes.
    ///
    /// `None` (the default) = "don't know": the items are asked for again after every
    /// [`Self::refresh`] (still not on every keystroke).
    fn search_revision(&self) -> Option<u64> {
        None
    }

    /// The user picked one of this plugin's search results. The app has already switched
    /// to this plugin's page; show the item.
    fn open_item(&mut self, _item_id: &str) {}

    /// Where in one of [`Self::search_items`] the words of this search are, when its title
    /// doesn't show them: the line under it in the list. Asked only for the rows that are
    /// shown. Find it with [`crate::search::Matcher::spot`].
    fn search_line(&self, _item_id: &str, _query: &str) -> Option<SearchLine> {
        None
    }

    /// [`Self::open_item`] for something that was searched for: show it at the place of
    /// [`Self::search_line`].
    fn open_found(&mut self, item_id: &str, _query: &str) {
        self.open_item(item_id);
    }

    /// What the search bar lists before anything is typed (T-254): what the person may want
    /// to start with. Asked when the bar is opened, and then again only when
    /// [`Self::search_revision`] changes.
    fn start_groups(&self) -> Vec<StartGroup> {
        Vec::new()
    }

    /// What the search bar can do in this plugin right now. Leave out what would change
    /// nothing. Only offer what can be undone, and nothing that needs an "are you sure?":
    /// Enter in the search bar does it at once. Each one must also be an agent tool.
    ///
    /// `on_page`: this plugin's page is the one shown, so actions on what is open there
    /// make sense. Asked again whenever the user searches and something happened, so keep
    /// it cheap.
    fn actions(&self, _on_page: bool) -> Vec<SearchAction> {
        Vec::new()
    }

    /// The user picked one of [`Self::actions`]. The app has already switched to this
    /// plugin's page. Things may have changed since it was listed: check that it still
    /// makes sense.
    fn run_action(&mut self, _action_id: &str) {}

    /// The user clicked this page in the sidebar while it was open, or the hubba logo when
    /// this page is home: show its start view (for Tasks: the board with no task open).
    fn go_home(&mut self) {}

    /// Where on this page the user is, for going back and forward (T-71) with the mouse or
    /// the keyboard: e.g. the open board and task. Empty = the page's start view. Every
    /// change becomes a step the user can go back to.
    fn location(&self) -> String {
        String::new()
    }

    /// Is there still something to show at a place [`Self::location`] gave earlier? If
    /// not (e.g. the task was deleted), going back and forward skips it.
    fn has_location(&self, _location: &str) -> bool {
        true
    }

    /// Go back or forward to a place [`Self::location`] gave earlier. If it is gone
    /// (e.g. the task was deleted), show the start view instead.
    fn go_to_location(&mut self, location: &str) {
        if location.is_empty() {
            self.go_home();
        } else {
            self.open_item(location);
        }
    }

    /// Keyboard shortcuts of this plugin, listed in Settings > Shortcuts where the user can
    /// change them. Ask [`crate::shortcuts::pressed`] for them while drawing.
    fn shortcuts(&self) -> &'static [crate::shortcuts::Shortcut] {
        &[]
    }

    /// Tools for AI agents (MCP). Return an empty list if the plugin has none.
    fn tools(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    /// Run one of the tools from [`Self::tools`]. `args` is a JSON object.
    /// Return JSON; a plain JSON string is shown to the agent as plain text.
    fn call_tool(&mut self, name: &str, _args: Value) -> ToolResult {
        Err(format!("unknown tool: {name}"))
    }

    /// What an AI agent should know to use this plugin well, in plain English: what it
    /// is for, which tool to use when, and what to be careful with. Write short sentences:
    /// small models read this too.
    ///
    /// The first paragraph (everything before the first blank line) is sent to every AI
    /// when it connects (MCP `instructions`), so keep it to a few lines. The whole text is
    /// shown when the AI calls `hubba_guide`. Empty (the default) means the tool
    /// descriptions say it all.
    fn agent_guide(&self) -> &'static str {
        ""
    }

    /// Draw the plugin's page. Called every frame while the plugin is selected.
    fn ui(&mut self, ui: &mut egui::Ui);

    /// Whether the plugin has a section on the Settings page (see [`Self::settings_ui`]).
    fn has_settings(&self) -> bool {
        false
    }

    /// Whether those settings are a page of their own in the Settings menu, named
    /// [`Self::settings_title`], instead of a folded card under Plugins. For a built-in
    /// plugin with settings people look for; the menu should stay short.
    fn settings_page(&self) -> bool {
        false
    }

    /// Title of the plugin's settings on the Settings page (Plugins section, folded
    /// away until clicked, or see [`Self::settings_page`]). Defaults to the plugin's name.
    fn settings_title(&self) -> &'static str {
        self.name()
    }

    /// Draw the plugin's settings on the Settings page, under [`Self::settings_title`].
    /// Only called when the plugin is on and [`Self::has_settings`] is true.
    fn settings_ui(&mut self, _ui: &mut egui::Ui) {}
}

/// Helpers for reading tool arguments.
pub mod args {
    use serde_json::Value;

    pub fn str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
        args.get(key).and_then(Value::as_str)
    }

    pub fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
        str(args, key).ok_or_else(|| format!("missing required string argument `{key}`"))
    }

    pub fn string_list(args: &Value, key: &str) -> Option<Vec<String>> {
        args.get(key).and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
    }
}

fn settings_request_id() -> egui::Id {
    egui::Id::unique("hubba-open-plugin-settings")
}

/// Ask the app to show this plugin's settings: Settings → Plugins with the plugin's
/// section unfolded, or its own page there (e.g. from a ⚙ button, T-46). Takes effect next frame.
pub fn open_settings(ctx: &egui::Context, plugin_id: &str) {
    ctx.data_mut(|d| d.insert_temp(settings_request_id(), plugin_id.to_owned()));
    ctx.request_repaint();
}

/// For the app: the plugin whose settings were asked for with [`open_settings`], if any.
pub fn take_settings_request(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(settings_request_id()))
}

fn side_panel_id() -> egui::Id {
    egui::Id::unique("hubba-side-panel")
}

/// Tell the app how wide a panel at the right edge of the page is, in every frame it is
/// shown: what floats in the window's corner then stays beside it.
pub fn side_panel(ctx: &egui::Context, width: f32) {
    ctx.data_mut(|d| d.insert_temp(side_panel_id(), width));
}

/// For the app: what [`side_panel`] said in this frame, 0 without a panel.
pub fn take_side_panel(ctx: &egui::Context) -> f32 {
    ctx.data_mut(|d| d.remove_temp::<f32>(side_panel_id()))
        .unwrap_or(0.0)
}
