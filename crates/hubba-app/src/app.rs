//! The window: sidebar with plugins, global search bar on top, selected plugin in the middle.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Area, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers, Order,
    RichText, Sense, Stroke, TextEdit,
};
use hubba_core::search::{Matcher, SearchIndex, SearchLine};
use hubba_core::shortcuts::{self, Bindings};
use hubba_core::theme::{self, FilledButton, Nav, Palette, ThemedText};
use hubba_core::{
    Banner, BannerTone, JsonStore, Mark, MarkBox, NavListLook, NavStatus, Plugin, PluginContext,
    SearchAction, Sign,
};

use crate::commands::{self, Doer};
use crate::pictures::Pictures;
use crate::settings::{
    Settings, BACK, FORWARD, GO_DEVICES, GO_SETTINGS, GO_TASKS, NEW_TASK, SEARCH,
};
use crate::shortcuts_ui::Group;
use crate::sidebar;
use crate::tray::{Dot, Request, Requests, Tray};
use crate::updater::{Note, Refusal, State};
use crate::window_place::WindowPlace;

/// The sections in the Settings page's menu, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SettingsSection {
    General,
    Appearance,
    /// A plugin's own page there (its id), see [`Plugin::settings_page`].
    Plugin(&'static str),
    Shortcuts,
    Ai,
    Plugins,
}

impl SettingsSection {
    /// The whole menu, with the pages of the `plugins` that are switched on.
    fn all<'a>(
        plugins: &'a [Box<dyn Plugin>],
        settings: &'a crate::settings::Settings,
    ) -> impl Iterator<Item = Self> + 'a {
        let pages = plugins
            .iter()
            .filter(|p| p.has_settings() && p.settings_page() && settings.is_enabled(p.id()))
            .map(|p| Self::Plugin(p.id()));
        [Self::General, Self::Appearance]
            .into_iter()
            .chain(pages)
            .chain([Self::Shortcuts, Self::Ai, Self::Plugins])
    }

    fn name(self, plugins: &[Box<dyn Plugin>]) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Plugin(id) => plugins
                .iter()
                .find(|p| p.id() == id)
                .map_or("", |p| p.settings_title()),
            Self::Shortcuts => "Shortcuts",
            Self::Ai => "AI",
            Self::Plugins => "Plugins",
        }
    }

    /// What the search bar finds on it (T-265): what one does there, and words for it.
    fn finds(self, plugins: &[Box<dyn Plugin>]) -> Vec<commands::Page<Self>> {
        let name = self.name(plugins);
        let page = |title: &str, words| commands::Page::new(self, name, title, words);
        match self {
            Self::General => vec![
                page(
                    "Updates and what's new",
                    "version release changelog install about GitHub om uppdatera uppdateringar \
                     nyheter",
                ),
                page(
                    "How hubba starts and closes",
                    "window tray start autostart login close quit background fönster starta stänga",
                ),
                page("Uninstall hubba", "remove avinstallera ta bort"),
            ],
            Self::Appearance => vec![page(
                "Themes and colours",
                "theme colors look style dark light mode glass background picture \
                 tema teman utseende färg färger mörkt ljust läge bakgrund bild glas",
            )],
            Self::Plugin(_) => vec![commands::Page::new(
                self,
                name,
                format!("{name} settings"),
                "",
            )],
            Self::Shortcuts => vec![page(
                "Keyboard shortcuts",
                "keys hotkeys mouse buttons genväg genvägar kortkommando kortkommandon tangentbord",
            )],
            Self::Ai => vec![
                page(
                    "Connect your AI",
                    "Claude Codex ChatGPT Cursor Grok VS Code Copilot Antigravity Zed Hermes agent \
                     MCP koppla ansluta",
                ),
                page(
                    "hubba's own assistant",
                    "chat bubble Ollama local model assistent assistenten chatt bubbla",
                ),
            ],
            Self::Plugins => vec![page(
                "Add, update or switch off plugins",
                "install remove GitHub wasm turn on tillägg plugin lägga stänga av",
            )],
        }
    }
}

/// A place in the window, for the mouse back/forward buttons (T-71).
#[derive(Clone, PartialEq, Debug)]
enum Place {
    /// A plugin's page (by id), and where on it (see [`Plugin::location`]).
    Plugin(&'static str, String),
    Settings(SettingsSection),
}

/// Along the places in the history.
#[derive(Clone, Copy)]
enum Way {
    Back,
    Forward,
}

struct Hit {
    does: Does,
    /// The sign in front of it.
    icon: &'static str,
    title: String,
    /// To the right: where it is, or what it is about.
    note: String,
    /// A line under it: the words that were typed (T-251), or a question.
    under: Option<SearchLine>,
    /// It waits for the person's answer.
    waits: bool,
    /// What is above it, when it is the first of a group ([`hubba_core::StartGroup`]).
    heading: Option<String>,
}

/// What picking a [`Hit`] does.
#[derive(Clone)]
enum Does {
    /// Show this plugin's page, with this item (none = just the page).
    Open(usize, Option<String>),
    /// Show this page of Settings (T-265).
    Settings(SettingsSection),
    /// Something the search bar can do (T-201).
    Act(Doer, SearchAction),
}

/// An action with choices was picked: they are listed instead of what was found.
struct Choosing {
    doer: Doer,
    action: SearchAction,
}

pub struct HubApp {
    plugins: Vec<Box<dyn Plugin>>,
    /// The user's own plugins (after the built-in ones) and files that didn't start.
    own: crate::plugins::Own,
    ctx: PluginContext,
    selected: usize,
    /// The settings page is open instead of a plugin.
    show_settings: bool,
    settings: JsonStore<Settings>,
    query: String,
    hits: Vec<Hit>,
    /// How many there would be with room for them all.
    hits_all: usize,
    hits_for: Option<String>,
    /// The search bar was opened: with nothing typed it lists what to start with (T-254).
    started: bool,
    /// What the plugins had ([`Plugin::search_revision`]) when that was asked.
    start_for: Option<Vec<Option<u64>>>,
    /// Choosing one of an action's choices ("Move T-12 to another board").
    choosing: Option<Choosing>,
    /// What the search bar can do now, and where the window was when that was asked.
    offered: Vec<(Doer, SearchAction)>,
    offered_at: Option<Place>,
    /// One prepared search index per plugin (same order as `plugins`), kept between
    /// keystrokes and updated only when a plugin's data changes (T-85).
    indexes: Vec<SearchIndex>,
    highlighted: usize,
    last_refresh: Instant,
    /// [`hubba_core::sync::SyncHub::arrivals`] at the last refresh: when another device
    /// sent something, refresh at once instead of waiting for the next second (X7).
    sync_arrivals: u64,
    sync_hub: std::sync::Arc<hubba_core::sync::SyncHub>,
    /// The window is hidden in the tray.
    hidden: bool,
    /// The web page on a plugin's page, if one is shown.
    web: crate::web::Web,
    applied_palette: Option<Palette>,
    /// The window's picture takes colours as linear light (see `clear_color`).
    linear_window: bool,
    motion: crate::motion::Motion,
    /// Whose fonts and pictures are loaded ([`theme::Theme::id`]).
    applied_theme: &'static str,
    pictures: Pictures,
    window_icon: crate::app_icon::WindowIcon,
    /// Whose icon the tray and the shortcuts have ([`theme::Theme::id`]).
    icon_theme: &'static str,
    /// Plugins that panicked, with the message. They are not drawn until "Try again".
    crashed: std::collections::HashMap<&'static str, String>,
    /// The sidebar's edge is being dragged: what it is until the person lets go.
    sidebar_moving: Option<sidebar::Choice>,
    /// How its rows fit between the logo and what is at its bottom.
    sidebar_rows: sidebar::Rows,
    updater: crate::updater::Updater,
    last_update_check: Option<Instant>,
    /// "Open hubba" / "Quit hubba" from the tray or from a second start.
    requests: Requests,
    /// `None` when the desktop has no tray: then closing the window quits.
    tray: Option<Tray>,
    /// Set by "Quit hubba": let the next close go through instead of hiding.
    quitting: bool,
    /// The plugin and [`hubba_core::Notice::item`] of a notification that was clicked.
    notice_clicked: std::sync::Arc<std::sync::Mutex<Option<(&'static str, String)>>>,
    /// The window can really be hidden (false on Wayland without Xwayland, see
    /// [`Backend`]); otherwise closing it quits instead of doing nothing.
    can_hide: bool,
    ai: crate::ai_ui::AiPanel,
    assistant: crate::assistant::bubble::Bubble,
    /// How it writes, in Settings. Read when that is first shown.
    assistant_writes: Option<crate::assistant::sentence::Page>,
    /// What it needs on this computer.
    assistant_setup: crate::assistant::setup::Setup,
    /// Lets the person's other devices chat with the assistant here.
    assistant_host: std::sync::Arc<crate::assistant::host::Host>,
    /// The plugin whose settings show under its row in Settings > Plugins. None each time the
    /// page is opened (T-45), unless a plugin asked for its own (T-46).
    open_plugin: Option<String>,
    settings_section: SettingsSection,
    theme_previews: crate::theme_ui::Previews,
    /// The picture behind the page, in a theme that is drawn in glass.
    backdrop: crate::glass::Backdrop,
    data_dir: std::path::PathBuf,
    /// Installing, updating and logging in to the own plugins.
    manager: hubba_wasm::manage::Manager,
    /// Why "Uninstall hubba…" couldn't open its window, if it couldn't.
    uninstall_error: Option<String>,
    history: crate::history::History<Place>,
    /// Back or forward was pressed, and when: it waits until a text field that was being
    /// edited is saved.
    going: Option<(Way, Instant)>,
    /// The settings generation whose keyboard shortcuts the window listens to.
    shortcuts_for: Option<u64>,
    /// The command that gets new keys in Settings > Shortcuts, if any.
    editing_shortcut: Option<crate::shortcuts_ui::Editing>,
    /// Frames left in which to hide the window, when started in the tray (T-78).
    hide_frames: u8,
    /// The window has not been shown since hubba started in the tray ([`crate::start_hidden`]).
    #[cfg(target_os = "linux")]
    never_shown: bool,
    /// Where the window is and how big, for the next time.
    window_place: WindowPlace,
    news: crate::news::News,
    news_box: Option<NewsBox>,
    /// Whether hubba starts at login, read from the system when Settings opens (T-78).
    autostart: Option<bool>,
    /// Why turning "start at login" on or off failed, if it did.
    autostart_error: Option<String>,
}

/// `in_tray`: start hidden in the tray (started at login, T-78).
pub fn run(
    ctx: PluginContext,
    listener: Option<std::net::TcpListener>,
    in_tray: bool,
) -> eframe::Result {
    let theme = crate::settings::open(&ctx).get().theme();
    let viewport = egui::ViewportBuilder::default()
        .with_title("hubba")
        .with_app_id("hubba")
        .with_icon(crate::app_icon::for_new_window(theme));
    let window_place = WindowPlace::load(ctx.data_dir());
    let backend = Backend::detect();
    let options = eframe::NativeOptions {
        viewport: window_place.builder(viewport),
        event_loop_builder: backend.hook(),
        wgpu_options: crate::gpu::options(),
        ..Default::default()
    };
    eframe::run_native(
        "hubba",
        options,
        Box::new(move |cc| {
            hubba_core::edit::install(&cc.egui_ctx);
            if let Some(window) = cc.winit_window() {
                window_place.restore(&cc.egui_ctx, window);
            }
            let mut app = HubApp::new(ctx, cc.egui_ctx.clone(), window_place);
            hubba_core::fonts::install(&cc.egui_ctx, &app.settings.get().theme().fonts);
            app.can_hide = backend.can_hide();
            app.linear_window = cc
                .wgpu_render_state
                .as_ref()
                .is_some_and(|gpu| gpu.target_format.is_srgb());
            // eframe shows the window after its first frame whatever the builder says,
            // so hide it from the first two frames on (no tray: it is minimized instead).
            app.hide_frames = if in_tray { 2 } else { 0 };
            // On Linux it doesn't have to be shown at all.
            #[cfg(target_os = "linux")]
            if in_tray && app.can_hide && app.tray.is_some() && crate::start_hidden::prepare(cc) {
                app.never_shown = true;
                app.hidden = true;
                app.hide_frames = 0;
            }
            if let Some(listener) = listener {
                crate::instance::listen(listener, app.requests.sender());
            }
            Ok(Box::new(app))
        }),
    )
}

impl HubApp {
    fn new(ctx: PluginContext, egui_ctx: egui::Context, window_place: WindowPlace) -> Self {
        // First: it looks at what is saved already.
        let news = crate::news::News::open(ctx.data_dir(), crate::updater::current_build());
        ctx.set_window(egui_ctx.clone());
        crate::watch::start(ctx.data_dir().to_path_buf(), egui_ctx.clone());
        let (plugins, own) = crate::plugins::all(&ctx);
        let settings = crate::settings::open(&ctx);
        let requests = Requests::new(egui_ctx.clone());
        // Created here, on the main thread, after the event loop started (macOS needs both).
        let tray = Tray::start(requests.sender(), settings.get().theme());
        let selected = plugins
            .iter()
            .position(|p| p.id() == settings.get().last_plugin)
            .unwrap_or(0);
        let indexes = plugins.iter().map(|_| SearchIndex::default()).collect();
        Self {
            plugins,
            own,
            ctx: ctx.clone(),
            selected,
            show_settings: false,
            settings,
            query: String::new(),
            hits: Vec::new(),
            hits_all: 0,
            hits_for: None,
            started: false,
            start_for: None,
            choosing: None,
            offered: Vec::new(),
            offered_at: None,
            indexes,
            highlighted: 0,
            last_refresh: Instant::now(),
            sync_arrivals: 0,
            sync_hub: ctx.sync_hub(),
            hidden: false,
            web: crate::web::Web::default(),
            applied_palette: None,
            linear_window: false,
            motion: crate::motion::Motion::default(),
            applied_theme: "",
            pictures: Pictures::default(),
            window_icon: crate::app_icon::WindowIcon::default(),
            icon_theme: "",
            crashed: std::collections::HashMap::new(),
            sidebar_moving: None,
            sidebar_rows: sidebar::Rows::default(),
            updater: crate::updater::Updater::new(egui_ctx),
            last_update_check: None,
            requests,
            tray,
            notice_clicked: std::sync::Arc::default(),
            quitting: false,
            can_hide: true,
            ai: crate::ai_ui::AiPanel::new(ctx.data_dir()),
            assistant: crate::assistant::bubble::Bubble::default(),
            assistant_writes: None,
            assistant_setup: crate::assistant::setup::Setup::default(),
            assistant_host: crate::assistant::host::Host::new(
                ctx.chats(),
                ctx.data_dir().to_path_buf(),
            ),
            settings_section: SettingsSection::General,
            theme_previews: crate::theme_ui::Previews::default(),
            backdrop: crate::glass::Backdrop::default(),
            open_plugin: None,
            data_dir: ctx.data_dir().to_path_buf(),
            manager: hubba_wasm::manage::Manager::new(&ctx),
            uninstall_error: None,
            history: crate::history::History::default(),
            going: None,
            shortcuts_for: None,
            editing_shortcut: None,
            hide_frames: 0,
            #[cfg(target_os = "linux")]
            never_shown: false,
            window_place,
            news,
            news_box: None,
            autostart: None,
            autostart_error: None,
        }
    }

    /// The look to draw this frame with. A new theme's fonts and pictures are loaded here.
    fn palette(&mut self, ctx: &egui::Context) -> Palette {
        let settings = self.settings.get();
        let (theme, p) = (settings.theme(), settings.palette());
        let p = match settings.glass(settings.dark, &self.data_dir) {
            Some(wanted) => {
                let (window, scale) = (ctx.content_rect(), ctx.pixels_per_point());
                self.backdrop.dress(ctx, &p, &wanted, window, scale)
            }
            None => {
                self.backdrop.clear();
                p
            }
        };
        if self.applied_palette != Some(p) {
            p.apply(ctx);
            // This frame has already begun in the old style. Without another one, a
            // theme changed from outside (an AI) would stay half drawn.
            ctx.request_repaint();
            self.applied_palette = Some(p);
        }
        if self.applied_theme != theme.id {
            // The first one's fonts are there since the window was made.
            if !self.applied_theme.is_empty() {
                hubba_core::fonts::install(ctx, &theme.fonts);
            }
            self.pictures = Pictures::load(ctx, &theme.pictures, p.sidebar);
            self.applied_theme = theme.id;
        }
        p
    }

    /// Let the icons outside the window follow the theme (T-193), also while it is hidden.
    fn update_icons(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let theme = self.settings.get().theme();
        self.window_icon.follow(theme, ctx, frame);
        if self.icon_theme != theme.id {
            self.icon_theme = theme.id;
            if let Some(tray) = &mut self.tray {
                tray.set_theme(theme);
            }
            crate::app_icon::update_shortcuts(theme, &self.data_dir, ctx);
        }
    }

    /// Start again with the update. This process ends at once, without closing anything, so
    /// the plugins save what they have first.
    fn restart(&mut self) {
        for plugin in &mut self.plugins {
            let _ = crate::guard::guard(|| plugin.refresh());
        }
        self.window_place.save();
        if let Err(e) = crate::updater::restart() {
            self.updater.fail(e);
        }
    }

    /// Give the tray icon its dot while a plugin has something to notice (T-157).
    fn update_tray_note(&mut self) {
        let Some(tray) = &mut self.tray else {
            return;
        };
        let enabled = self.settings.get();
        let on = || {
            let all = self.plugins.iter().map(AsRef::as_ref);
            all.filter(|p: &&dyn Plugin| {
                enabled.is_enabled(p.id()) && !self.crashed.contains_key(p.id())
            })
        };
        let waiting: u32 = on()
            .map(|p| match p.nav_status() {
                NavStatus::Waiting(n) => n,
                _ => 0,
            })
            .sum();
        let note = on().find_map(Plugin::tray_note).map(|n| (Dot::Note, n));
        let waiting = (waiting > 0).then(|| (Dot::Waiting, format!("{waiting} waiting for you")));
        tray.set_note(note.or(waiting));
    }

    /// A plugin file in `my-plugins` was added, replaced or removed: load the own plugins
    /// again, keeping the page the user is on (by id) when that plugin is still there.
    fn reload_own_plugins(&mut self) {
        let current = self.plugins.get(self.selected).map(|p| p.id());
        if !crate::plugins::reload_if_changed(&self.ctx, &mut self.plugins, &mut self.own) {
            return;
        }
        self.indexes.truncate(self.own.built_in);
        self.indexes
            .resize_with(self.plugins.len(), SearchIndex::default);
        let ids: Vec<&str> = self.plugins.iter().map(|p| p.id()).collect();
        self.crashed.retain(|id, _| ids.contains(id));
        self.selected = current
            .and_then(|c| ids.iter().position(|id| *id == c))
            .unwrap_or(0);
        // Rows and choices point at plugins by their place in the list.
        self.choosing = None;
        self.offered_at = None;
        self.hits_for = None;
    }

    fn enabled(&self, i: usize) -> bool {
        self.settings.get().is_enabled(self.plugins[i].id())
    }

    fn select(&mut self, i: usize) {
        self.selected = i;
        self.show_settings = false;
        let id = self.plugins[i].id().to_owned();
        if self.settings.get().last_plugin != id {
            self.settings.update(|s| s.last_plugin = id);
        }
    }

    /// A page was picked in the sidebar. The one that is open goes back to where it starts
    /// (Devices leaves Networks, Tasks its archive).
    fn page_clicked(&mut self, i: usize) {
        if i == self.selected && !self.show_settings {
            let plugin = &mut self.plugins[i];
            if let Err(e) = crate::guard::guard(|| plugin.go_home()) {
                self.crashed.insert(plugin.id(), e);
            }
        } else {
            self.select(i);
        }
    }

    /// The page's row in the sidebar was clicked, or the number on it.
    fn nav_clicked(&mut self, i: usize, on: NavClick) {
        match on {
            NavClick::Page => self.page_clicked(i),
            NavClick::Waiting => {
                self.select(i);
                self.with_plugin(i, |p| p.next_waiting());
            }
            NavClick::Fold(folded) => self.with_plugin(i, |p| p.fold_nav_list(folded)),
        }
    }

    /// The plugins' rows in the sidebar, each with its own list under it ([`Plugin::nav_list`]).
    /// Returns where they end.
    fn nav_rows(&mut self, ui: &mut egui::Ui, p: &Palette, icons: bool) -> f32 {
        let mut rows = std::mem::take(&mut self.sidebar_rows);
        let end = rows.show(ui, |ui| {
            for i in 0..self.plugins.len() {
                let id = self.plugins[i].id();
                if !self.settings.get().is_enabled(id) {
                    continue;
                }
                let on_page = i == self.selected && !self.show_settings;
                let plugin = &self.plugins[i];
                let fold = if self.crashed.contains_key(id) {
                    None
                } else {
                    plugin.nav_list().map(|l| l.folded)
                };
                let row = NavRow {
                    icon: plugin.icon(),
                    name: plugin.name(),
                    status: plugin.nav_status(),
                    on: on_page,
                    fold,
                };
                let clicked = if icons {
                    nav_icon(ui, p, &row)
                } else {
                    nav_row(ui, p, &row)
                };
                if fold == Some(false) {
                    let look = NavListLook { icons, on_page };
                    let plugin = &mut self.plugins[i];
                    match crate::guard::guard(|| plugin.nav_list_ui(ui, look)) {
                        Ok(true) => self.select(i),
                        Ok(false) => {}
                        Err(e) => {
                            self.crashed.insert(id, e);
                        }
                    }
                }
                if let Some(c) = clicked {
                    self.nav_clicked(i, c);
                }
            }
        });
        self.sidebar_rows = rows;
        end
    }

    fn with_plugin(&mut self, i: usize, run: impl FnOnce(&mut dyn Plugin)) {
        let plugin = &mut self.plugins[i];
        if let Err(e) = crate::guard::guard(|| run(plugin.as_mut())) {
            self.crashed.insert(plugin.id(), e);
        }
    }

    /// New things that wait for the person (T-246), as a quiet notification while they are
    /// somewhere else than in this window. In the window the sidebar's number is enough.
    fn tell_notices(&mut self, ctx: &egui::Context) {
        let away = self.hidden
            || ctx.input(|i| {
                let v = i.viewport();
                v.focused == Some(false) || v.minimized == Some(true)
            });
        for i in 0..self.plugins.len() {
            if !self.enabled(i) || self.crashed.contains_key(self.plugins[i].id()) {
                continue;
            }
            let mut notice = None;
            self.with_plugin(i, |p| notice = p.take_notice());
            let Some(n) = notice.filter(|_| away) else {
                continue;
            };
            let id = self.plugins[i].id();
            let (clicked, requests) = (self.notice_clicked.clone(), self.requests.sender());
            hubba_devices::quietly(n.title, n.text, move || {
                if let Ok(mut c) = clicked.lock() {
                    *c = Some((id, n.item.clone()));
                }
                requests.send(Request::Show);
            });
        }
    }

    /// The window is shown again: because a notification was clicked?
    fn open_notice(&mut self) {
        let clicked = self.notice_clicked.lock().ok().and_then(|mut c| c.take());
        let Some((id, item)) = clicked else { return };
        let page = self.plugins.iter().position(|p| p.id() == id);
        if let Some(i) = page.filter(|&i| self.enabled(i)) {
            self.select(i);
            self.with_plugin(i, |p| p.notice_clicked(&item));
        }
    }

    /// Runs every frame the search bar is drawn. Costs nearly nothing unless the query
    /// or a plugin's data changed: items are prepared once per change, not per keystroke
    /// (T-85), and nothing is prepared until the user actually searches.
    fn update_hits(&mut self) {
        let same_query = self.hits_for.as_deref() == Some(self.query.as_str());
        if let Some(c) = &self.choosing {
            if !same_query {
                (self.hits, self.hits_all) = choices(c, &self.query, &self.plugins);
                self.highlighted = 0;
                self.hits_for = Some(self.query.clone());
            }
            return;
        }
        if self.query.trim().is_empty() {
            self.update_start(same_query);
            return;
        }
        let mut data_changed = false;
        for (p, index) in self.plugins.iter().zip(&mut self.indexes) {
            if !self.settings.get().is_enabled(p.id()) || self.crashed.contains_key(p.id()) {
                continue;
            }
            let revision = crate::guard::guard(|| p.search_revision()).unwrap_or(None);
            data_changed |= index.refresh(revision, || {
                crate::guard::guard(|| p.search_items()).unwrap_or_default()
            });
        }
        data_changed |= self.update_offered(data_changed);
        if !data_changed && same_query {
            return;
        }
        if !same_query {
            self.highlighted = 0;
        }
        self.hits_for = Some(self.query.clone());
        let m = Matcher::new(&self.query);
        // (score, plugin, item); no item = the plugin itself ("tasks" opens the board).
        let mut found: Vec<(i32, (usize, Option<&hubba_core::SearchItem>))> = Vec::new();
        for (pi, p) in self.plugins.iter().enumerate() {
            if !self.settings.get().is_enabled(p.id()) {
                continue;
            }
            if let Some(s) = m.score_text(p.name()) {
                found.push((s + 50, (pi, None)));
            }
            if !self.crashed.contains_key(p.id()) {
                found.extend(
                    self.indexes[pi]
                        .search(&m)
                        .map(|(s, it)| (s, (pi, Some(it)))),
                );
            }
        }
        let plugins = &self.plugins;
        // Only the best become rows, so a long list of finds costs little.
        found.sort_by_key(|h| std::cmp::Reverse(h.0));
        let pages: Vec<_> = SettingsSection::all(plugins, self.settings.get())
            .flat_map(|s| s.finds(plugins))
            .collect();
        let pages = commands::pages(&m, &pages, found.iter().map(|h| h.0));
        self.hits_all = found.len() + pages.len();
        found.truncate(commands::ROWS);
        let found = found.into_iter().map(|(score, (pi, item))| {
            let p = &plugins[pi];
            let (title, about) = match item {
                Some(it) => (it.title.as_str(), it.subtitle.as_str()),
                None => (p.name(), "Open plugin"),
            };
            let hit = Hit {
                does: Does::Open(pi, item.map(|it| it.id.clone())),
                icon: p.icon(),
                title: title.to_owned(),
                note: format!("{} · {about}", p.name()),
                under: None,
                waits: item.is_some_and(|it| it.waits),
                heading: None,
            };
            (score, hit)
        });
        let pages = pages.into_iter().map(|(score, page)| {
            let hit = Hit {
                does: Does::Settings(page.to),
                icon: "⚙",
                title: page.title().to_owned(),
                note: format!("Settings › {}", page.name),
                under: None,
                waits: false,
                heading: None,
            };
            (score, hit)
        });
        let done = commands::matching(&m, &self.offered);
        self.hits_all += done.len();
        let done = done
            .into_iter()
            .map(|(score, doer, a)| (score, act(doer, a, plugins)));
        self.hits = commands::merge(done.collect(), found.chain(pages).collect());
        // Only for the rows that are shown: it looks through all their text.
        for h in &mut self.hits {
            if let Does::Open(pi, Some(id)) = &h.does {
                let find = || plugins[*pi].search_line(id, &self.query);
                h.under = crate::guard::guard(find).unwrap_or_default();
            }
        }
        // The data can change under an unchanged query: keep the highlight on a result.
        self.highlighted = self.highlighted.min(self.hits.len().saturating_sub(1));
    }

    /// With nothing typed: what to start with, once the bar was opened (T-254).
    fn update_start(&mut self, same_query: bool) {
        if !same_query {
            self.hits_for = Some(self.query.clone());
            self.highlighted = 0;
            self.hits.clear();
            self.offered_at = None;
            self.start_for = None;
        }
        if !self.started {
            return;
        }
        let on = |i: usize, p: &dyn Plugin| self.enabled(i) && !self.crashed.contains_key(p.id());
        let asked: Vec<Option<u64>> = (self.plugins.iter().enumerate())
            .map(|(i, p)| {
                let now = || crate::guard::guard(|| p.search_revision()).unwrap_or(None);
                on(i, p.as_ref()).then(now).flatten()
            })
            .collect();
        if self.start_for.as_ref() == Some(&asked) {
            return;
        }
        let mut hits = Vec::new();
        for (i, p) in self.plugins.iter().enumerate() {
            if !on(i, p.as_ref()) {
                continue;
            }
            for g in crate::guard::guard(|| p.start_groups()).unwrap_or_default() {
                let mut heading = Some(match g.items.len() {
                    shown if shown < g.all => format!("{} ({shown} of {})", g.title, g.all),
                    _ => g.title,
                });
                hits.extend(g.items.into_iter().map(|it| Hit {
                    does: Does::Open(i, Some(it.id)),
                    icon: p.icon(),
                    title: it.title,
                    note: it.subtitle,
                    under: (!it.text.is_empty()).then(|| SearchLine {
                        text: it.text,
                        ..SearchLine::default()
                    }),
                    waits: it.waits,
                    heading: heading.take(),
                }));
            }
        }
        self.hits_all = hits.len();
        self.hits = hits;
        self.highlighted = self.highlighted.min(self.hits.len().saturating_sub(1));
        self.start_for = Some(asked);
    }

    /// Ask what can be done now, when something may have changed that. Returns whether it
    /// did.
    fn update_offered(&mut self, data_changed: bool) -> bool {
        let place = self.place();
        if !data_changed && place.is_some() && self.offered_at == place {
            return false;
        }
        self.offered_at = place;
        let mut offered = Vec::new();
        for (i, p) in self.plugins.iter().enumerate() {
            if !self.enabled(i) || self.crashed.contains_key(p.id()) {
                continue;
            }
            let on_page = !self.show_settings && self.selected == i;
            let actions = crate::guard::guard(|| p.actions(on_page)).unwrap_or_default();
            offered.extend(actions.into_iter().map(|a| (Some(i), a)));
        }
        let themes = commands::themes(self.settings.get());
        offered.extend(themes.into_iter().map(|a| (None, a)));
        let changed = offered != self.offered;
        self.offered = offered;
        changed
    }

    /// Do what a row says. Returns whether the search goes on (there is a choice to make).
    fn pick_hit(&mut self, i: usize) -> bool {
        let Some(hit) = self.hits.get(i) else {
            return false;
        };
        let picked = hit.does.clone();
        let query = std::mem::take(&mut self.query);
        self.end_search();
        match picked {
            Does::Open(plugin, item) => {
                self.select(plugin);
                if let Some(item) = item {
                    self.plugins[plugin].open_found(&item, &query);
                }
            }
            Does::Settings(section) => {
                if self.settings_section != section {
                    self.open_plugin = None;
                }
                self.settings_section = section;
                self.show_settings = true;
            }
            Does::Act(doer, action) if !action.choices.is_empty() => {
                self.choosing = Some(Choosing { doer, action });
                return true;
            }
            Does::Act(Some(plugin), action) => {
                self.select(plugin);
                let p = &mut self.plugins[plugin];
                let id = p.id();
                if let Err(e) = crate::guard::guard(|| p.run_action(&action.id)) {
                    self.crashed.insert(id, e);
                }
            }
            Does::Act(None, action) => {
                self.settings.update(|s| commands::run(s, &action.id));
            }
        }
        false
    }

    /// The assistant's bubble, if it is on.
    fn show_assistant(&mut self, ctx: &egui::Context, p: &Palette) {
        if !self.settings.get().assistant {
            self.assistant.close();
            return;
        }
        let known = self.settings.get().assistant_host.clone();
        let open = (self.assistant).show(ctx, p, &self.ctx, known.as_deref());
        if let Some(host) = self
            .assistant
            .host()
            .filter(|h| known.as_deref() != Some(*h))
        {
            let host = host.to_owned();
            self.settings.update(|s| s.assistant_host = Some(host));
        }
        let Some(key) = open else {
            return;
        };
        let tasks = self.plugins.iter().position(|p| p.id() == hubba_tasks::ID);
        if let Some(tasks) = tasks.filter(|i| self.enabled(*i)) {
            self.select(tasks);
            self.plugins[tasks].open_item(&key);
        }
    }

    /// Empty the search bar and close its list.
    fn end_search(&mut self) {
        self.query.clear();
        self.choosing = None;
        self.hits.clear();
        self.hits_for = None;
        self.started = false;
        self.start_for = None;
        self.offered_at = None;
    }

    /// Returns where the plugins' rows end.
    fn sidebar(&mut self, ui: &mut egui::Ui, p: &Palette) -> f32 {
        ui.add_space(4.0);
        if brand(ui, p, &self.pictures, true) {
            self.go_home();
        }
        ui.add_space(18.0);
        theme::section_label(ui, p, "Plugins");
        ui.add_space(2.0);

        let end = self.nav_rows(ui, p, false);

        let foot = ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            // bottom_up: the first thing added sits lowest, so the version is in the corner.
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("v{}", crate::updater::version_label()))
                        .size(p.size.label)
                        .color(p.muted),
                )
                .on_hover_text("Installed hubba version");
                // It is also in Settings > General.
                if ui.max_rect().width() >= ROOM_FOR_LINK {
                    ui.label(RichText::new("·").size(p.size.label).color(p.muted));
                    ui.hyperlink_to(
                        RichText::new("GitHub").size(p.size.label).color(p.muted),
                        crate::updater::repo_url(),
                    )
                    .on_hover_text("Open hubba's page on GitHub");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    self.mode_icon(ui, p, egui::vec2(22.0, 20.0));
                    self.marks(ui, p, egui::vec2(28.0, 22.0));
                });
            });
            ui.add_space(6.0);
            if nav_row(ui, p, &NavRow::new("⚙", "Settings", self.show_settings)).is_some() {
                self.open_settings();
            }
            self.update_banner(ui, p);
        });
        self.sidebar_rows.foot(ui.ctx(), foot.response.rect);
        end
    }

    /// Strips along the top of every page, for what plugins want seen everywhere (see
    /// [`Plugin::banner`]).
    fn banners(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.manager.suggestion(ui, p);
        for i in 0..self.plugins.len() {
            if !self.enabled(i) || self.crashed.contains_key(self.plugins[i].id()) {
                continue;
            }
            let Some(b) = self.plugins[i].banner() else {
                continue;
            };
            let id = self.plugins[i].id();
            let color = banner_color(p, b.tone);
            let clicked = egui::Panel::top(egui::Id::unique(("hubba-banner", id)))
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(lerp_color(p.bg, color, 0.16))
                        .inner_margin(Margin::symmetric(24, 8))
                        .stroke(Stroke::new(1.0, lerp_color(p.bg, color, 0.45))),
                )
                .show(ui, |ui| banner_strip(ui, p, &b, color))
                .inner;
            if clicked {
                self.plugins[i].banner_clicked();
            }
        }
    }

    /// The small signs plugins keep at the bottom of the sidebar ([`Plugin::mark`]), each
    /// with the box it opens.
    fn marks(&mut self, ui: &mut egui::Ui, p: &Palette, size: egui::Vec2) {
        let mut page = None;
        for i in 0..self.plugins.len() {
            let id = self.plugins[i].id();
            if !self.enabled(i) || self.crashed.contains_key(id) {
                continue;
            }
            let plugin = &mut self.plugins[i];
            let Some(m) = plugin.mark() else { continue };
            let resp = mark_sign(ui, p, &m, size);
            if resp.clicked() {
                plugin.mark_clicked();
            }
            let popup = egui::Popup::from_toggle_button_response(&resp)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .align(egui::RectAlign::TOP_START)
                .frame(
                    Frame::new()
                        .fill(p.panel)
                        .stroke(Stroke::new(1.0, p.line))
                        .corner_radius(p.corner.dialog)
                        .inner_margin(Margin::same(16)),
                );
            let popup_id = popup.get_id();
            let shown = popup.show(|ui| crate::guard::guard(|| plugin.mark_box(ui)));
            match shown.map(|s| s.inner) {
                None | Some(Ok(MarkBox::Stay)) => continue,
                Some(Ok(MarkBox::Close)) => {}
                Some(Ok(MarkBox::ShowPage)) => page = Some(i),
                Some(Err(e)) => {
                    self.crashed.insert(id, e);
                }
            }
            egui::Popup::close_id(ui.ctx(), popup_id);
        }
        if let Some(i) = page {
            self.select(i);
        }
    }

    /// Questions a plugin asks on top of any page ([`Plugin::dialogs`]).
    fn plugin_dialogs(&mut self, ui: &mut egui::Ui) {
        for i in 0..self.plugins.len() {
            let id = self.plugins[i].id();
            if !self.enabled(i) || self.crashed.contains_key(id) {
                continue;
            }
            let plugin = &mut self.plugins[i];
            if let Err(e) = crate::guard::guard(|| plugin.dialogs(ui)) {
                self.crashed.insert(id, e);
            }
        }
        let all: Vec<_> = self.plugins.iter().map(|p| (p.id(), p.name())).collect();
        self.manager.dialogs(ui, &all, &self.own.about);
    }

    /// A plugin file dragged onto the window can be dropped on every page that has no use for
    /// files itself.
    fn plugin_files(&mut self, ctx: &egui::Context, p: &Palette) {
        let page = self
            .plugins
            .get(self.selected)
            .filter(|_| !self.show_settings);
        if page.is_some_and(|p| self.settings.get().is_enabled(p.id()) && p.takes_files()) {
            return;
        }
        let settings = self.show_settings && self.settings_section == SettingsSection::Plugins;
        self.manager.take_dropped(ctx, settings);
        hubba_wasm::manage::drop_hint(ctx, p);
    }

    /// Clicking the logo or the name: back to the Tasks board, with no task open (T-58).
    /// Falls back to the first switched-on page when Tasks is off.
    fn go_home(&mut self) {
        let on = |i: &usize| self.enabled(*i);
        let home = (0..self.plugins.len())
            .filter(on)
            .find(|&i| self.plugins[i].id() == "tasks")
            .or_else(|| (0..self.plugins.len()).find(on));
        if let Some(i) = home {
            self.select(i);
            self.plugins[i].go_home();
        }
    }

    /// Where the window is now.
    fn place(&self) -> Option<Place> {
        if self.show_settings {
            return Some(Place::Settings(self.settings_section));
        }
        let plugin = self.plugins.get(self.selected)?;
        (self.enabled(self.selected) && !self.crashed.contains_key(plugin.id()))
            .then(|| Place::Plugin(plugin.id(), plugin.location()))
    }

    /// Show a place from the history.
    fn go_to(&mut self, place: &Place) {
        match place {
            Place::Settings(section) => {
                self.show_settings = true;
                self.settings_section = *section;
            }
            Place::Plugin(id, location) => {
                let Some(i) = self.plugins.iter().position(|p| p.id() == *id) else {
                    return;
                };
                self.select(i);
                let plugin = &mut self.plugins[i];
                if let Err(e) = crate::guard::guard(|| plugin.go_to_location(location)) {
                    self.crashed.insert(id, e);
                }
            }
        }
    }

    fn can_show(&self, place: &Place) -> bool {
        match place {
            Place::Settings(_) => true,
            Place::Plugin(id, location) => {
                let plugin = self.plugins.iter().find(|p| p.id() == *id);
                self.settings.get().is_enabled(id)
                    && !self.crashed.contains_key(id)
                    && plugin.is_some_and(|p| p.has_location(location))
            }
        }
    }

    /// Let the window listen to the keys from Settings, again when they changed.
    fn install_shortcuts(&mut self, ctx: &egui::Context) {
        let generation = self.settings.generation();
        if self.shortcuts_for != Some(generation) {
            self.shortcuts_for = Some(generation);
            let all = crate::settings::all_shortcuts(&self.plugins);
            Bindings::new(&all, &self.settings.get().shortcuts).install(ctx);
        }
    }

    /// The keys that open a page, or start a new task from any page.
    fn page_shortcuts(&mut self, ctx: &egui::Context) {
        for (s, id) in [
            (&GO_TASKS, "tasks"),
            (&NEW_TASK, "tasks"),
            (&GO_DEVICES, "devices"),
        ] {
            let pressed = if *s == NEW_TASK {
                shortcuts::pressed_anywhere(ctx, s)
            } else {
                shortcuts::pressed(ctx, s)
            };
            if !pressed {
                continue;
            }
            let page = self.plugins.iter().position(|p| p.id() == id);
            if let Some(i) = page.filter(|&i| self.enabled(i)) {
                self.select(i);
                if *s == NEW_TASK {
                    // It may be the search bar that was left.
                    self.end_search();
                    hubba_tasks::start_new_task(ctx);
                }
            }
        }
        if shortcuts::pressed(ctx, &GO_SETTINGS) {
            self.open_settings();
        }
    }

    /// The mouse buttons and keys from Settings go back and forward (T-71).
    fn back_and_forward(&mut self, ctx: &egui::Context) {
        let s = self.settings.get();
        let (back_btn, fwd_btn) = (s.back_button.egui(), s.forward_button.egui());
        let clicked = |b: Option<egui::PointerButton>| {
            b.is_some_and(|b| ctx.input(|i| i.pointer.button_pressed(b)))
        };
        let back = clicked(back_btn) || shortcuts::pressed(ctx, &BACK);
        let forward = clicked(fwd_btn) || shortcuts::pressed(ctx, &FORWARD);
        if back || forward {
            let way = if back { Way::Back } else { Way::Forward };
            self.going = Some((way, Instant::now()));
        }
        let Some((way, since)) = self.going else {
            return;
        };
        // What is being written is saved first, where it belongs.
        if !hubba_core::edit::leave(ctx) {
            if since.elapsed() > Duration::from_secs(2) {
                self.going = None; // a field that won't let go, or a button held down
            }
            return;
        }
        self.going = None;
        let mut history = std::mem::take(&mut self.history);
        let place = match way {
            Way::Back => history.back(|p| self.can_show(p)),
            Way::Forward => history.forward(|p| self.can_show(p)),
        };
        self.history = history;
        if let Some(place) = place {
            self.go_to(&place);
        }
    }

    /// Every command with its keys, in a card for each place they work in.
    fn shortcut_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let all = crate::settings::all_shortcuts(&self.plugins);
        let on = self.settings.get();
        let mut groups = vec![Group::new("⌘", "Everywhere")];
        for s in &all {
            let plugin = self.plugins.iter().find(|p| p.shortcuts().contains(s));
            if plugin.is_some_and(|p| !on.is_enabled(p.id())) {
                continue;
            }
            // "Files: up one folder" is for the page Files.
            let (place, name) = match s.name.split_once(": ") {
                Some((place, name)) => (place, name),
                None if *s == crate::settings::NEW_TASK => ("Tasks", s.name),
                None => (plugin.map_or("Everywhere", |p| p.name()), s.name),
            };
            let at = groups.iter().position(|g| g.name == place);
            let at = at.unwrap_or_else(|| {
                let of = self.plugins.iter().find(|p| p.name() == place);
                groups.push(Group::new(of.or(plugin).map_or("⌘", |p| p.icon()), place));
                groups.len() - 1
            });
            groups[at].add(*s, name);
        }
        let editing = &mut self.editing_shortcut;
        crate::shortcuts_ui::page(ui, p, &all, &groups, &mut self.settings, editing);
    }

    /// Show the Settings page. It always opens on General, wherever it was left (T-42).
    fn open_settings(&mut self) {
        if !self.show_settings {
            self.settings_section = SettingsSection::General;
            self.open_plugin = None;
            // Ask the system again: it may have been changed by an AI or by hand.
            self.autostart = None;
        }
        self.show_settings = true;
    }

    /// Settings where updates are, to read why one was not installed.
    fn open_updates(&mut self) {
        self.open_settings();
        self.settings_section = SettingsSection::General;
    }

    /// The sidebar with icons only: the logo and one icon per page, names on hover. Returns
    /// where the plugins' icons end.
    fn sidebar_icons(&mut self, ui: &mut egui::Ui, p: &Palette) -> f32 {
        ui.add_space(4.0);
        let home = ui
            .vertical_centered(|ui| brand(ui, p, &self.pictures, false))
            .inner;
        if home {
            self.go_home();
        }
        ui.add_space(18.0);
        let end = self.nav_rows(ui, p, true);
        let foot = ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.add_space(2.0);
            // The same icon as on the version line, sized like the other sidebar icons.
            self.mode_icon(ui, p, egui::vec2(38.0, 30.0));
            ui.add_space(4.0);
            self.marks(ui, p, egui::vec2(38.0, 30.0));
            ui.add_space(4.0);
            if nav_icon(ui, p, &NavRow::new("⚙", "Settings", self.show_settings)).is_some() {
                self.open_settings();
            }
            match self.updater.state() {
                State::Available { build, .. } => {
                    let text = format!("Update to {}", crate::updater::version_for(Some(build)));
                    if nav_icon(ui, p, &NavRow::new("⬆", &text, true)).is_some() {
                        self.updater.install();
                    }
                }
                State::Installed { .. }
                    if nav_icon(ui, p, &NavRow::new("↻", "Restart to finish update", true))
                        .is_some() =>
                {
                    self.restart();
                }
                State::Refused { .. }
                    if nav_icon(ui, p, &NavRow::new("⚠", "Update not installed", true))
                        .is_some() =>
                {
                    self.open_updates();
                }
                _ => {}
            }
        });
        self.sidebar_rows.foot(ui.ctx(), foot.response.rect);
        end
    }

    /// "Update available" / "Restart" button in the sidebar, only when there is something to do.
    fn update_banner(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (text, action) = match self.updater.state() {
            State::Available { build, .. } => (
                format!("⬆ Update to {}", crate::updater::version_for(Some(build))),
                1,
            ),
            State::Downloading { done, total, .. } => (
                format!(
                    "Downloading update… {}",
                    crate::updater::percent(done, total)
                ),
                0,
            ),
            State::Installed { .. } => ("↻ Restart to finish update".to_owned(), 2),
            State::Refused { .. } => ("⚠ Update not installed".to_owned(), 3),
            _ => return,
        };
        ui.add_space(4.0);
        let btn = egui::Button::new(RichText::new(text).color(p.on_fill).bold(p))
            .filled(p, p.accent)
            .corner_radius(p.corner.button)
            .min_size(egui::vec2(ui.available_width(), 34.0));
        if ui.add_enabled(action != 0, btn).clicked() {
            match action {
                1 => self.updater.install(),
                2 => {
                    self.restart();
                }
                3 => self.open_updates(),
                _ => {}
            }
        }
        ui.add_space(4.0);
    }

    /// The small light/dark icon at the right of the version line (T-65). It shows the
    /// mode you are in now (a moon when dark); click to switch. The narrow sidebar shows
    /// the same icon, bigger.
    fn mode_icon(&mut self, ui: &mut egui::Ui, p: &Palette, size: egui::Vec2) {
        let dark = self.settings.get().dark;
        let k = size.y / 20.0;
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let hot = resp.hovered();
        let bg = p.sidebar_icon_back(hot);
        let fg = if hot { p.text } else { p.muted };
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.rect_filled(rect, p.corner.icon, bg);
            let c = rect.center();
            if dark {
                moon(painter, c, k, fg);
            } else {
                painter.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "☀",
                    egui::FontId::proportional(p.size.body * k),
                    fg,
                );
            }
        }
        if resp
            .on_hover_text(if dark {
                "Dark mode. Click for light"
            } else {
                "Light mode. Click for dark"
            })
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            self.settings.update(|s| s.dark = !dark);
        }
    }

    /// The built-in settings page: a small menu of sections on the left, the chosen
    /// section on the right (scrolls on its own).
    fn settings_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        crate::theme_preview::prepare();
        let menu: Vec<_> = SettingsSection::all(&self.plugins, self.settings.get()).collect();
        if !menu.contains(&self.settings_section) {
            // The page of a plugin that was switched off since.
            self.settings_section = SettingsSection::Plugins;
        }
        Frame::new()
            .inner_margin(Margin::symmetric(24, 20))
            .show(ui, |ui| {
                ui.label(RichText::new("Settings").size(p.size.page).title(p));
                ui.add_space(16.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(150.0);
                        for s in menu {
                            let name = s.name(&self.plugins);
                            if settings_menu_item(ui, p, name, self.settings_section == s) {
                                if self.settings_section != s {
                                    self.open_plugin = None;
                                }
                                self.settings_section = s;
                            }
                        }
                    });
                    ui.add_space(20.0);
                    egui::ScrollArea::vertical()
                        .id_salt((
                            "settings_section",
                            self.settings_section.name(&self.plugins),
                        ))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            use crate::theme_ui::{beside, preview, BESIDE_GAP, SETTINGS_W};
                            let room = ui.available_width();
                            // Appearance shows the theme's preview to the right (T-192).
                            let right = (self.settings_section == SettingsSection::Appearance)
                                .then(|| beside(room))
                                .flatten();
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    // Less in a narrow window, or the right part is cut off.
                                    ui.set_max_width(room.min(SETTINGS_W));
                                    self.settings_section_ui(ui, p, right.is_some());
                                });
                                if let Some(width) = right {
                                    ui.add_space(BESIDE_GAP - ui.spacing().item_spacing.x);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(width);
                                        let (settings, shown) =
                                            (&mut self.settings, &mut self.theme_previews);
                                        let dir = &self.data_dir;
                                        preview(ui, p, settings, shown, dir, true);
                                    });
                                }
                            });
                            hubba_core::focus::follow(ui);
                        });
                });
            });
    }

    /// `preview_beside`: the preview of Appearance has a place of their own.
    fn settings_section_ui(&mut self, ui: &mut egui::Ui, p: &Palette, preview_beside: bool) {
        use hubba_core::theme::group;
        match self.settings_section {
            SettingsSection::General => {
                // First, so it is always within reach.
                group(ui, p, "⟳", "Updates", "", |ui| {
                    self.update_settings(ui, p);
                });
                group(ui, p, "□", "Start and close", "", |ui| {
                    self.window_settings(ui, p);
                });
                group(ui, p, "⚠", "Uninstall", "", |ui| {
                    self.uninstall_settings(ui, p);
                });
            }
            SettingsSection::Appearance => {
                let (settings, shown) = (&mut self.settings, &mut self.theme_previews);
                crate::theme_ui::themes(ui, p, settings, shown, &self.data_dir);
                if !preview_beside {
                    crate::theme_ui::preview(ui, p, settings, shown, &self.data_dir, false);
                }
            }
            SettingsSection::Plugin(id) => {
                if let Some(plugin) = self.plugins.iter_mut().find(|p| p.id() == id) {
                    let (icon, title) = (plugin.icon(), plugin.settings_title());
                    group(ui, p, icon, title, "", |ui| plugin.settings_ui(ui));
                }
            }
            SettingsSection::Shortcuts => self.shortcut_settings(ui, p),
            SettingsSection::Ai => {
                self.ai.ui(ui, p);
                self.assistant_settings(ui, p);
            }
            SettingsSection::Plugins => {
                self.plugin_list(ui, p);
            }
        }
    }

    /// hubba's own assistant: on or off, what is missing for it, and how it writes.
    fn assistant_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut on = self.settings.get().assistant;
        hubba_core::theme::group(ui, p, "◆", "hubba's own assistant", "", |ui| {
            let help = "A small AI that answers questions and changes tasks for you. It runs on \
                        your own computer, only while its chat is open.";
            if theme::setting_switch(ui, p, "Show its button in the corner", help, &mut on) {
                self.settings.update(|s| s.assistant = on);
            }
            if !on {
                return;
            }
            ui.add_space(4.0);
            let there = self.ctx.chats().hosts().into_iter().next();
            let known = self.settings.get().assistant_host.clone();
            let host = there.map(|h| h.name).or(known);
            if !self.assistant_setup.ui(ui, p, host.as_deref()) {
                return; // first what is missing
            }
            ui.add_space(8.0);
            let page = (self.assistant_writes)
                .get_or_insert_with(|| crate::assistant::sentence::Page::new(self.ctx.data_dir()));
            let here = self.assistant_setup.is_installed();
            page.ui(ui, p, host.as_deref().filter(|_| !here));
        });
    }

    /// The list of plugins: each on or off. A press on a row shows what can be set for it.
    fn plugin_list(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut toggled = None;
        let mut pressed = None;
        let mut add = None;
        let plugins = &mut self.plugins;
        let settings = &self.settings;
        let opened = self.open_plugin.as_deref();
        let (own, manager) = (&self.own, &mut self.manager);
        manager.look_for_updates(&own.about);
        hubba_core::theme::group_with(
            ui,
            p,
            "⚙",
            "Plugins",
            "Switched-off plugins are hidden from the sidebar and search, and agents can't \
             use their tools. Their data is kept.",
            |ui| add = hubba_wasm::manage::add_button(ui, p),
            |ui| {
                for (i, plugin) in plugins.iter_mut().enumerate() {
                    let id = plugin.id();
                    let about = i.checked_sub(own.built_in).and_then(|i| own.about.get(i));
                    if i > 0 {
                        ui.separator();
                    }
                    let on = settings.get().is_enabled(id);
                    let sets = on && plugin.has_settings() && !plugin.settings_page();
                    let can_open = about.is_some() || sets;
                    let open = can_open && opened == Some(id);
                    let row = plugin_row(ui, p, plugin.as_ref(), on, can_open.then_some(open), {
                        let version = about.and_then(hubba_wasm::manage::About::version);
                        (version, |ui: &mut egui::Ui| {
                            if let Some(about) = about {
                                manager.update_button(ui, p, about);
                            }
                        })
                    });
                    match row {
                        Some(PluginRow::Toggle) => toggled = Some((i, !on)),
                        Some(PluginRow::Open) => pressed = Some((!open).then(|| id.to_owned())),
                        None => {}
                    }
                    if !open {
                        continue;
                    }
                    Frame::new()
                        .fill(p.field)
                        .stroke(egui::Stroke::new(1.0, p.line))
                        .corner_radius(p.corner.choice)
                        .inner_margin(Margin::symmetric(14, 10))
                        .outer_margin(Margin {
                            left: 28,
                            bottom: 4,
                            ..Margin::ZERO
                        })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if let Some(about) = about {
                                manager.login_settings(ui, p, about);
                            }
                            if sets {
                                ui.push_id(id, |ui| plugin.settings_ui(ui));
                            }
                            if let Some(about) = about {
                                if sets {
                                    ui.separator();
                                }
                                manager.more_settings(ui, p, about);
                            }
                        });
                }
            },
        );
        match add {
            Some(hubba_wasm::manage::Add::GitHub) => self.manager.add(),
            Some(hubba_wasm::manage::Add::File) => self.manager.add_file(),
            None => {}
        }
        if let Some(open) = pressed {
            self.open_plugin = open;
        }
        if let Some((i, v)) = toggled {
            let id = self.plugins[i].id();
            self.settings.update(|s| s.set_enabled(id, v));
            self.hits_for = None;
            if !v {
                let plugin = &mut self.plugins[i];
                if let Err(e) = crate::guard::guard(|| plugin.switched_off()) {
                    self.crashed.insert(id, e);
                }
            }
        }
    }

    /// Opens the separate "Uninstall hubba" window (`hubba uninstall`), which asks first
    /// and quits this window before removing anything.
    fn uninstall_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let name = "Remove hubba from this computer";
        let help = "You are asked first, and choose whether your data is kept";
        if at_right(ui, p, name, help, 110.0, |ui| ui.button("Uninstall…")).clicked() {
            let started = hubba_core::exe::path().and_then(|exe| {
                std::process::Command::new(exe)
                    .arg("uninstall")
                    .arg("--data-dir")
                    .arg(&self.data_dir)
                    .spawn()
            });
            self.uninstall_error = started
                .err()
                .map(|e| format!("Couldn't open the uninstall window: {e}"));
        }
        if let Some(e) = &self.uninstall_error {
            ui.label(RichText::new(e).size(p.size.note).color(p.warning));
        }
    }

    fn window_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // Without a tray, or where windows can't be hidden, closing always quits: no
        // switch that does nothing (T-172).
        let stays = self.tray.is_some() && self.can_hide;
        let mut on = *self.autostart.get_or_insert_with(crate::autostart::is_on);
        let help = if stays {
            "Starts hidden in the tray, so devices and sync are ready"
        } else {
            "Starts minimized, so devices and sync are ready"
        };
        if theme::setting_switch(ui, p, "Start hubba when I log in", help, &mut on) {
            self.autostart_error = crate::autostart::set(on, &self.data_dir).err();
            self.autostart = Some(crate::autostart::is_on());
        }
        if let Some(e) = &self.autostart_error {
            ui.label(RichText::new(e).size(p.size.note).color(p.warning));
        }
        if !stays {
            return;
        }
        ui.separator();
        let mut on = self.settings.get().close_to_tray;
        let name = "Keep running when the window is closed";
        let help = "Devices stay connected. Quit from the tray.";
        if theme::setting_switch(ui, p, name, help, &mut on) {
            self.settings.update(|s| s.close_to_tray = on);
        }
    }

    /// Short "What's new" from the release notes on GitHub, folded: what the available update
    /// brings, and the running version.
    fn whats_new(&mut self, ui: &mut egui::Ui, p: &Palette) {
        use crate::updater::{version_for, version_label, CurrentNotes};
        if let State::Available { build, notes, .. } = self.updater.state() {
            let title = format!("Coming in {}", version_for(Some(build)));
            fold_row(ui, p, "coming", &title, |ui| {
                notes_list(ui, p, "coming", &notes);
                full_notes_link(ui, Some(build));
            });
            ui.separator();
        }
        let title = format!("What's new in {}", version_label());
        fold_row(ui, p, "current", &title, |ui| {
            let quiet = |ui: &mut egui::Ui, text| {
                ui.label(RichText::new(text).color(p.muted));
            };
            match self.updater.current_notes() {
                Some(CurrentNotes::Here(n)) if !n.is_empty() => notes_list(ui, p, "current", &n),
                Some(CurrentNotes::Here(_)) => quiet(ui, "No notes for this version."),
                Some(CurrentNotes::Failed) => quiet(ui, "Could not reach GitHub."),
                Some(CurrentNotes::Loading) => quiet(ui, "Loading…"),
                None => quiet(ui, "This is a local build, so there are no release notes."),
            }
            full_notes_link(ui, crate::updater::current_build());
        });
    }

    /// What's new, by itself: once, the first time a newer version is on screen.
    fn news_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        if self.hidden {
            return;
        }
        if self.news_box.is_none() {
            let wanted = self.settings.get().show_whats_new;
            let notes = |skipped_from: Option<u64>| {
                let notes = match skipped_from {
                    Some(build) => self.updater.notes_since(build),
                    None => self.updater.current_notes(),
                };
                notes.unwrap_or(crate::updater::CurrentNotes::Failed)
            };
            let Some(notes) = self.news.fetch(wanted, notes) else {
                return;
            };
            // The notes come a moment after the window: not on top of something begun.
            let busy = hubba_core::edit::typing(ctx)
                || egui::Popup::is_any_open(ctx)
                || ctx.memory(|m| m.top_modal_layer().is_some());
            if busy {
                return;
            }
            self.news_box = Some(NewsBox {
                notes,
                since: self.news.skipped_from(),
                stop: false,
                around: 150.0,
            });
        }
        let Some(news) = &mut self.news_box else {
            return;
        };
        let room = theme::Dialog::room(ctx).y;
        let modal = theme::Dialog::new("hubba-news", 480.0).show(ctx, |ui| {
            let top = ui.cursor().top();
            let title = match news.since {
                Some(b) => format!("What's new since {}", crate::updater::version_for(Some(b))),
                None => format!("What's new in {}", crate::updater::version_label()),
            };
            ui.label(RichText::new(title).size(p.size.section).title(p));
            ui.add_space(8.0);
            // Only the list scrolls: the title and the buttons are always there.
            // The box stays about as tall whatever there is to tell.
            let most = (room - news.around).clamp(60.0, 380.0);
            let list = ui.cursor().top();
            egui::ScrollArea::vertical()
                .max_height(most)
                .min_scrolled_height(most)
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin {
                            right: 12,
                            ..Margin::ZERO
                        })
                        .show(ui, |ui| note_rows(ui, p, &news.notes));
                    hubba_core::focus::follow(ui);
                });
            // From the cursor: a list shorter than `most` says it is as tall as that.
            let list = ui.cursor().top() - ui.spacing().item_spacing.y - list;
            // Several versions: to the page with all of them.
            let build = crate::updater::current_build().filter(|_| news.since.is_none());
            full_notes_link(ui, build);
            ui.add_space(12.0);
            let close = theme::answers(ui, |ui| {
                let close = theme::main_button(ui, p, "Got it")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    theme::checkbox(ui, &mut news.stop, "Don't show again")
                        .on_hover_text("You can turn it on again in Settings, under Updates.");
                });
                close
            });
            let around = close.response.rect.bottom() - top - list;
            if (around - news.around).abs() > 0.5 {
                news.around = around;
                ui.ctx().request_repaint();
            }
            close.inner
        });
        // Not with a click beside it: it opens by itself, maybe just as the person clicks.
        let esc = modal.is_top_modal && ctx.input(|i| i.key_pressed(Key::Escape));
        if modal.inner || esc {
            if news.stop {
                self.settings.update(|s| s.show_whats_new = false);
            }
            self.news.seen();
            self.news_box = None;
            ctx.request_repaint();
        }
    }

    /// The version, updates and what is in them.
    fn update_settings(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let state = self.updater.state();
        let can_update = state != State::Unsupported;
        let v = |b: u64| crate::updater::version_for(Some(b));
        let (msg, color) = match &state {
            State::Unsupported => (
                "This is a local build, so it doesn't update itself".to_owned(),
                p.muted,
            ),
            State::Checking => ("Checking…".to_owned(), p.muted),
            State::UpToDate => ("You have the latest version".to_owned(), p.success),
            State::Available { build, .. } => {
                (format!("Version {} is available", v(*build)), p.accent)
            }
            State::Downloading { build, done, total } => {
                let done = crate::updater::percent(*done, *total);
                (format!("Downloading {}… {done}", v(*build)), p.muted)
            }
            State::Installed { build } => (
                format!("Version {} is installed. Restart to use it.", v(*build)),
                p.success,
            ),
            State::Refused { build, .. } => (
                format!("Version {} was not installed", v(*build)),
                p.warning,
            ),
            State::Failed(e) => (format!("Update failed: {e}"), p.warning),
            State::Idle => (String::new(), p.muted),
        };
        let name = format!("hubba {}", crate::updater::version_label());
        let help = (msg.as_str(), color);
        if can_update {
            let busy = matches!(state, State::Checking | State::Downloading { .. });
            let check = at_right(ui, p, &name, help, 160.0, |ui| {
                ui.add_enabled(!busy, egui::Button::new("Check for updates"))
            });
            if check.clicked() {
                self.updater.check();
            }
        } else {
            theme::setting(ui, p, &name, help, 0.0, |_| ());
        }
        if let State::Refused { build, why } = state {
            ui.label(RichText::new(why.text()).color(p.warning));
            // Not for a file that was wrong: a link would only lead to the same file.
            if why == Refusal::NoChecksum {
                ui.hyperlink_to(
                    "Download it yourself from GitHub →",
                    crate::updater::release_url(build),
                );
            }
        }
        ui.separator();
        if can_update {
            let mut on = self.settings.get().check_updates;
            if theme::setting_switch(ui, p, "Check for updates automatically", "", &mut on) {
                self.settings.update(|s| s.check_updates = on);
            }
            ui.separator();
            let mut on = self.settings.get().show_whats_new;
            if theme::setting_switch(ui, p, "Show what's new after an update", "", &mut on) {
                self.settings.update(|s| s.show_whats_new = on);
            }
            ui.separator();
        }
        self.whats_new(ui, p);
        ui.separator();
        let api = format!("Plugin API v{}", hubba_core::API_VERSION);
        let open = at_right(ui, p, "hubba on GitHub", api.as_str(), 80.0, |ui| {
            theme::text_button(ui, "Open →", p.size.body, theme::Tone::Link)
        });
        if open.clicked() {
            let url = crate::updater::repo_url();
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }

    /// Draw the selected plugin, or an error card if it crashed.
    fn plugin_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let plugin = &mut self.plugins[self.selected];
        let id = plugin.id();
        if let Some(err) = self.crashed.get(id) {
            let mut retry = false;
            Frame::new()
                .inner_margin(Margin::symmetric(24, 20))
                .show(ui, |ui| {
                    hubba_core::theme::card(p, false).show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{} stopped working", plugin.name()))
                                .size(p.size.section)
                                .title(p),
                        );
                        ui.label(RichText::new(err).monospace().color(p.warning));
                        ui.label(
                            RichText::new("The rest of hubba is fine. Your data is safe.")
                                .color(p.muted),
                        );
                        retry = ui.button("Try again").clicked();
                    });
                });
            if retry {
                self.crashed.remove(id);
            }
            return;
        }
        if let Err(e) = crate::guard::guard(|| plugin.ui(ui)) {
            self.crashed.insert(id, e);
        }
    }

    fn search_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let search_id = Id::unique("hubba-global-search");
        if shortcuts::pressed(ui.ctx(), &SEARCH) {
            ui.memory_mut(|m| m.request_focus(search_id));
        }
        let focused = ui.memory(|m| m.has_focus(search_id));
        let before = self.highlighted;
        if focused && !self.hits.is_empty() {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                self.highlighted = (self.highlighted + 1).min(self.hits.len() - 1);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                self.highlighted = self.highlighted.saturating_sub(1);
            }
        }

        let hint = match (&self.choosing, shortcuts::hint(ui.ctx(), &SEARCH)) {
            (Some(c), _) => format!("{}…", c.action.title),
            (None, Some(keys)) => format!("Search or do something…   ({keys})"),
            (None, None) => "Search or do something…".to_owned(),
        };
        let mut field = TextEdit::singleline(&mut self.query)
            .id(search_id)
            .background_color(p.search)
            .hint_text(hint)
            .desired_width(ui.available_width().min(560.0))
            .margin(Margin::symmetric(12, 9));
        if let Some(frame) = theme::search_frame(p, focused) {
            field = field.frame(frame);
        }
        let back = ui.painter().add(egui::Shape::Noop);
        let resp = ui.add(field);
        ui.painter().set(back, p.frost(resp.rect, p.corner.search));
        theme::search_line(ui.painter(), p, resp.rect, focused);
        self.started |= resp.gained_focus();
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.end_search();
        }
        self.update_hits();

        let mut picked = None;
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.hits.is_empty() {
            picked = Some(self.highlighted);
        } else if self.choosing.is_some()
            || !self.query.trim().is_empty()
            || self.started && !self.hits.is_empty()
        {
            let (row, list) = self.search_results(ui, p, resp.rect, before != self.highlighted);
            picked = row;
            // Choosing is one step of something: a press anywhere else calls it off. What to
            // start with goes away as easily, also with Tab.
            let start = self.started && self.query.trim().is_empty();
            let elsewhere = |i: &egui::InputState| {
                let at = i.pointer.interact_pos();
                i.pointer.any_pressed()
                    && at.is_some_and(|at| !list.contains(at) && !resp.rect.contains(at))
            };
            let tab = start && resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Tab));
            if (self.choosing.is_some() || start) && ui.input(elsewhere) || tab {
                self.end_search();
            }
        }
        if picked.is_some_and(|i| self.pick_hit(i)) {
            ui.memory_mut(|m| m.request_focus(search_id));
            // The choices, without a frame of nothing in between.
            ui.ctx().request_repaint();
        }
    }

    /// The list under the search bar. `moved`: another row was just chosen with the keys, so
    /// it must be seen. Returns the row that was clicked, and where it is.
    fn search_results(
        &self,
        ui: &egui::Ui,
        p: &Palette,
        field: egui::Rect,
        moved: bool,
    ) -> (Option<usize>, egui::Rect) {
        let mut clicked = None;
        let area = Area::new(Id::unique("hubba-search-results"))
            .order(Order::Foreground)
            .fixed_pos(field.left_bottom() + egui::vec2(0.0, 6.0))
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style())
                    .fill(p.panel)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(p.corner.dialog)
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        // As wide as the field, with the space around the rows.
                        ui.set_width(field.width() - 14.0);
                        if self.hits.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("  Nothing found").color(p.muted));
                            ui.add_space(4.0);
                        }
                        let more = commands::more(self.hits.len(), self.hits_all);
                        // A low window: the rows scroll, and the line under them stays.
                        let foot = if more.is_some() { 34.0 } else { 0.0 };
                        let room = ui.ctx().content_rect().bottom() - ui.cursor().top();
                        let high = (room - foot - 14.0).max(80.0);
                        // Else it can't get higher than the list was the last time.
                        ui.set_max_height(high + foot);
                        egui::ScrollArea::vertical()
                            .max_height(high)
                            .show(ui, |ui| {
                                for (i, h) in self.hits.iter().enumerate() {
                                    if let Some(heading) = &h.heading {
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(10.0);
                                            theme::section_label(ui, p, heading);
                                        });
                                    }
                                    let (mut row, picked) =
                                        hit_row(ui, p, h, i == self.highlighted);
                                    if picked {
                                        clicked = Some(i);
                                    }
                                    if moved && i == self.highlighted {
                                        if h.heading.is_some() {
                                            row.min.y -= 40.0;
                                        }
                                        ui.scroll_to_rect(row, None);
                                    }
                                }
                            });
                        if let Some(more) = more {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(
                                    ui.available_width(),
                                    foot - ui.spacing().item_spacing.y,
                                ),
                                Sense::hover(),
                            );
                            ui.painter().hline(
                                rect.x_range(),
                                rect.top(),
                                Stroke::new(1.0, p.line),
                            );
                            ui.painter().text(
                                rect.left_center() + egui::vec2(10.0, 2.0),
                                egui::Align2::LEFT_CENTER,
                                more,
                                egui::FontId::proportional(p.size.small),
                                p.muted,
                            );
                        }
                    });
            });
        (clicked, area.response.rect)
    }
}

/// A row for something the search bar can do. It has an arrow, not its plugin's icon, so
/// it never looks like something found.
fn act(doer: Doer, a: &SearchAction, plugins: &[Box<dyn Plugin>]) -> Hit {
    let note = match doer {
        Some(i) if a.place.is_empty() => plugins[i].name(),
        _ => &a.place,
    };
    Hit {
        does: Does::Act(doer, a.clone()),
        icon: "→",
        title: a.title.clone(),
        note: note.to_owned(),
        under: None,
        waits: false,
        heading: None,
    }
}

/// The rows while choosing: all of them until something is typed.
/// And how many there are with room for them all.
fn choices(c: &Choosing, query: &str, plugins: &[Box<dyn Plugin>]) -> (Vec<Hit>, usize) {
    let m = Matcher::new(query);
    let mut fit: Vec<_> = c
        .action
        .choices
        .iter()
        .filter_map(|a| {
            if m.is_empty() {
                Some((0, a))
            } else {
                m.score_action(a).map(|s| (s, a))
            }
        })
        .collect();
    fit.sort_by_key(|h| std::cmp::Reverse(h.0));
    let all = fit.len();
    let rows = fit.into_iter().take(commands::ROWS);
    (rows.map(|(_, a)| act(c.doer, a, plugins)).collect(), all)
}

/// One row in the search bar's list: where it is, and whether it was clicked.
fn hit_row(ui: &mut egui::Ui, p: &Palette, h: &Hit, highlighted: bool) -> (egui::Rect, bool) {
    /// How high the line with the title is, and the one under it.
    const TITLE: f32 = 40.0;
    const UNDER: f32 = 18.0;
    let under = if h.under.is_some() { UNDER } else { 0.0 };
    let size = egui::vec2(ui.available_width(), TITLE + under);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), highlighted, &h.title)
    });
    // Only the row Enter opens is filled, so there are never two of them.
    if highlighted {
        ui.painter().rect_filled(rect, p.corner.button, p.chip);
    } else if r.hovered() {
        let line = Stroke::new(1.0, p.line);
        ui.painter()
            .rect_stroke(rect, p.corner.button, line, egui::StrokeKind::Inside);
    }
    let left = rect.left_top() + egui::vec2(10.0, TITLE / 2.0);
    if h.waits {
        ui.painter()
            .circle_filled(left + egui::vec2(7.0, 0.0), 4.0, p.warning);
    } else {
        ui.painter().text(
            left,
            egui::Align2::LEFT_CENTER,
            h.icon,
            egui::FontId::proportional(p.size.item),
            if matches!(h.does, Does::Act(..)) {
                p.accent
            } else {
                p.muted
            },
        );
    }
    // One line each. The note gets at most half, the title what is left.
    let line = |text: &str, size: f32, color: Color32, width: f32| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat::simple(egui::FontId::proportional(size), color),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let paint = |x: f32, text: std::sync::Arc<egui::Galley>| {
        let at = egui::pos2(x, left.y - text.size().y / 2.0);
        ui.painter().galley(at, text, p.text);
    };
    let (from, to) = (left.x + 24.0, rect.right() - 10.0);
    let note = line(&h.note, p.size.small, p.muted, (to - from) / 2.0);
    let title = line(
        &h.title,
        p.size.item,
        p.text,
        to - from - note.size().x - 12.0,
    );
    paint(from, title);
    paint(to - note.size().x, note);
    if let Some(under) = &h.under {
        let galley = ui.painter().layout_job(under_job(p, under, to - from));
        let at = egui::pos2(from, rect.top() + TITLE - 7.0);
        ui.painter().galley(at, galley, p.muted);
    }
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    (rect, r.clicked())
}

/// The line under a row: `Claude, notes: “…the [words] are here”`, the words marked.
fn under_job(p: &Palette, line: &SearchLine, width: f32) -> egui::text::LayoutJob {
    let font = egui::FontId::proportional(p.size.small);
    let plain = egui::TextFormat::simple(font.clone(), p.muted);
    let marked = egui::TextFormat {
        background: p.accent.gamma_multiply(0.35),
        ..egui::TextFormat::simple(font, p.text)
    };
    let mut job = egui::text::LayoutJob::default();
    let quoted = !line.place.is_empty();
    if quoted {
        job.append(&format!("{}: “", line.place), 0.0, plain.clone());
    }
    let mut done = 0;
    for m in &line.marks {
        job.append(&line.text[done..m.start], 0.0, plain.clone());
        job.append(&line.text[m.clone()], 0.0, marked.clone());
        done = m.end;
    }
    job.append(&line.text[done..], 0.0, plain.clone());
    if quoted {
        job.append("”", 0.0, plain);
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    job
}

/// The most often plugins' `refresh` runs, however busy the window is.
const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// An idle window, shown or hidden, still wakes this often, in case a change slipped past
/// the file watcher (and to keep the devices heartbeat alive).
const SAFETY_NET: Duration = Duration::from_secs(60);

impl eframe::App for HubApp {
    /// The page in a theme without a picture behind it: every frame starts by filling the
    /// window anyway, so the page needs no layer of its own.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        let page = self.applied_palette.map_or(Color32::BLACK, |p| p.bg);
        // Nothing converts this colour on its way, as egui does with all it draws. Direct3D
        // and OpenGL always have a window that takes it as it is, a Vulkan driver may not.
        if self.linear_window {
            egui::Rgba::from(page).to_array()
        } else {
            page.to_normalized_gamma_f32()
        }
    }

    fn on_exit(&mut self) {
        self.window_place.save();
        self.assistant.quit();
        self.assistant_host.quit();
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        input.events.append(&mut self.web.take_keys());
    }

    /// Runs before every frame, also while the window is hidden in the tray, so plugins
    /// (devices, sync) keep working without a visible window.
    ///
    /// Shown or hidden, the window only wakes when something happens (T-56, T-83): input,
    /// a data file changing on disk (`watch.rs`), a plugin's `request_repaint`, or the
    /// one-minute safety net below. An idle window costs no CPU. (Hidden matters as much:
    /// winit can't always tell that a window is, and then every wake draws it too.)
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(id) = hubba_core::plugin::take_settings_request(ctx) {
            self.show_settings = true;
            let page = self.plugins.iter().find(|p| p.id() == id);
            self.settings_section = page
                .filter(|p| p.settings_page())
                .map_or(SettingsSection::Plugins, |p| {
                    SettingsSection::Plugin(p.id())
                });
            self.open_plugin = Some(id);
        }
        // Pick up changes made outside the window (agents via MCP, other devices), at most
        // once a second. If we skip it now, come back when it is due, so a change made in
        // this frame (e.g. a task edit to sync) is never left waiting.
        let since = self.last_refresh.elapsed();
        let arrivals = self.sync_hub.arrivals();
        if since < REFRESH_EVERY && arrivals == self.sync_arrivals {
            ctx.request_repaint_after(REFRESH_EVERY.saturating_sub(since));
        } else {
            self.reload_own_plugins();
            self.manager.refresh();
            for plugin in &mut self.plugins {
                let id = plugin.id();
                if self.settings.get().is_enabled(id) && !self.crashed.contains_key(id) {
                    if let Err(e) = crate::guard::guard(|| plugin.refresh()) {
                        self.crashed.insert(id, e);
                    }
                }
            }
            // Plugins without a search revision may have new data now; the others tell
            // the search themselves (`Plugin::search_revision`).
            for index in &mut self.indexes {
                index.mark_stale();
            }
            self.offered_at = None;
            if self.settings.reload_if_changed() {
                self.hits_for = None; // a plugin may have been switched on or off
            }
            self.last_refresh = Instant::now();
            self.sync_arrivals = arrivals;
            self.tell_notices(ctx);
        }
        self.update_icons(ctx, frame);
        if self.hidden || ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.web.away(ctx);
        }
        // Also while the window is hidden.
        // Without Ollama this computer has no assistant to share.
        let on = self.settings.get().assistant && self.assistant_setup.is_installed();
        self.assistant_host.set(on);
        if self.hidden {
            // Nobody sees the chat, so the graphics card is free for something else.
            self.assistant.close();
        }
        self.update_tray_note();
        // The user's own plugins are promised a `refresh` a second (ABI.md), also in a window
        // nobody touches: they may fetch something then, or connect again.
        let own = self.plugins[self.own.built_in..]
            .iter()
            .any(|p| self.settings.get().is_enabled(p.id()) && !self.crashed.contains_key(p.id()));
        ctx.request_repaint_after(if own { REFRESH_EVERY } else { SAFETY_NET });
        let due = self
            .last_update_check
            .is_none_or(|t| t.elapsed() >= Duration::from_hours(6));
        if due && self.settings.get().check_updates {
            self.last_update_check = Some(Instant::now());
            self.updater.check();
        }

        if !self.hidden && self.hide_frames == 0 {
            self.window_place.follow(ctx);
        }

        if self.hide_frames > 0 {
            self.hide_frames -= 1;
            self.requests.sender().send(Request::Hide);
        }
        while let Some(r) = self.requests.poll() {
            match r {
                Request::Show => {
                    let was_hidden = std::mem::take(&mut self.hidden);
                    #[cfg(target_os = "linux")]
                    if std::mem::take(&mut self.never_shown) {
                        crate::start_hidden::undo(frame);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    if was_hidden {
                        self.window_place.show_again(ctx);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.open_notice();
                }
                Request::Hide if self.tray.is_some() && self.can_hide => {
                    self.hidden = true;
                    self.window_place.save();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                Request::Hide => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                Request::Quit => {
                    self.quitting = true;
                    crate::instance::quitting();
                    exit_soon();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Closing the window hides it to the tray instead, unless the user quit from the
        // tray, turned this off, there is no tray to come back from, or the window can't
        // be hidden here (then hiding would do nothing and hubba would look stuck, T-76).
        let close = ctx.input(|i| i.viewport().close_requested());
        let hide = !self.quitting
            && self.can_hide
            && self.tray.is_some()
            && self.settings.get().close_to_tray;
        if close && hide {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
            self.window_place.save();
        } else if close && !self.quitting {
            self.quitting = true;
            crate::instance::quitting();
            exit_soon();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.motion.follow(ui.ctx());
        let p = self.palette(&ui.ctx().clone());
        self.install_shortcuts(ui.ctx());
        self.back_and_forward(&ui.ctx().clone());
        self.page_shortcuts(ui.ctx());

        self.plugin_files(ui.ctx(), &p);
        self.assistant.esc(ui.ctx());

        let saved = {
            let s = self.settings.get();
            sidebar::Choice {
                width: s.sidebar_width,
                icons: s.sidebar_icons,
            }
        };
        let width = self
            .sidebar_moving
            .unwrap_or(saved)
            .width_in(ui.ctx().content_rect().width());
        // Otherwise it is only a colour: `clear_color`.
        if p.glass.is_some() {
            ui.painter().add(p.page(ui.ctx().content_rect()));
        }
        let side = egui::Panel::left("hubba-sidebar")
            .resizable(false)
            .exact_size(width)
            .frame(
                Frame::new()
                    .inner_margin(Margin::same(14))
                    .stroke(p.panel_edge()),
            )
            .show(ui, |ui| {
                let whole = ui.max_rect().expand(14.0);
                let back = p.panel_back(whole, egui::CornerRadius::ZERO, p.sidebar_fill());
                ui.painter().add(back);
                let art = ui.painter().add(egui::Shape::Noop);
                let free = if width < sidebar::NARROWEST {
                    self.sidebar_icons(ui, &p)
                } else {
                    self.sidebar(ui, &p)
                };
                // Behind everything, so the rows' own colours stay on top of it.
                if let Some(shape) = self.pictures.sidebar(whole, sidebar::WIDEST, free) {
                    ui.painter().set(art, shape);
                }
            })
            .response
            .rect;

        self.banners(ui, &p);
        egui::Panel::top("hubba-topbar")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.page_fill())
                    .inner_margin(Margin::symmetric(24, 14))
                    .stroke(p.panel_edge()),
            )
            .show(ui, |ui| ui.horizontal(|ui| self.search_bar(ui, &p)));

        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(p.page_fill()))
            .show(ui, |ui| {
                if self.show_settings {
                    self.settings_page(ui, &p);
                } else if self.selected < self.plugins.len() && self.enabled(self.selected) {
                    self.plugin_page(ui, &p);
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label("Pick a plugin in the sidebar, or switch one on in Settings.")
                    });
                }
            });
        if self.hidden
            || !self.show_settings
            || self.settings_section != SettingsSection::Appearance
        {
            self.theme_previews = crate::theme_ui::Previews::default();
        }
        // After the page, to lie on top of it.
        match sidebar::edge(ui, &p, side, saved, self.sidebar_moving) {
            sidebar::Edge::Moving(to) => self.sidebar_moving = Some(to),
            sidebar::Edge::Done(to) => {
                self.sidebar_moving = None;
                self.settings.update(|s| {
                    s.sidebar_width = to.width;
                    s.sidebar_icons = to.icons;
                });
            }
            sidebar::Edge::Still => self.sidebar_moving = None,
        }
        self.show_assistant(ui.ctx(), &p);
        self.plugin_dialogs(ui);
        self.news_dialog(ui.ctx(), &p);
        hubba_core::focus::ring(ui.ctx(), &p);
        let unseen = self.hidden || ui.input(|i| i.viewport().minimized == Some(true));
        self.web.update(ui.ctx(), frame, unseen);
        if let Some(place) = self.place() {
            self.history.visit(place);
        }
        hubba_core::edit::end_frame(ui.ctx());
        report_first_frame();
    }
}

/// When the process started (set first thing in `main`).
pub static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// With `HUBBA_PERF` set, print once how long it took from start to the first frame.
/// CI's resource budget (ci/perf) reads it; costs one atomic load per frame otherwise.
fn report_first_frame() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let (Some(_), Some(t)) = (std::env::var_os("HUBBA_PERF"), STARTED.get()) {
            eprintln!("hubba-perf first_frame_ms={}", t.elapsed().as_millis());
        }
    });
}

fn banner_color(p: &Palette, tone: BannerTone) -> Color32 {
    match tone {
        BannerTone::Good => p.success,
        BannerTone::Ask => p.warning,
        BannerTone::Bad => p.danger,
    }
}

/// A sign beside the colour, for who can't tell the colours apart.
fn banner_sign(tone: BannerTone) -> &'static str {
    match tone {
        BannerTone::Good => "✓",
        BannerTone::Ask => "?",
        BannerTone::Bad => "✕",
    }
}

/// A crescent: a disc of 5.5 points with a smaller one cut out of it. Drawn as what is left,
/// so it can lie on anything.
pub(crate) fn moon(painter: &egui::Painter, center: egui::Pos2, k: f32, color: Color32) {
    const STEPS: u16 = 24;
    let (big, small) = (5.5, 5.0);
    let away = egui::vec2(3.0, -2.5);
    let apart = away.length();
    // The two circles cross this far (as angles) from the line between their middles.
    let on_big = ((big * big + apart * apart - small * small) / (2.0 * big * apart)).acos();
    let on_small = ((small * small + apart * apart - big * big) / (2.0 * small * apart)).acos();
    let toward = away.angle();
    let back = toward + std::f32::consts::PI;
    let mut mesh = egui::Mesh::default();
    let mut edge = Vec::new();
    let mut inner = Vec::new();
    for i in 0..=STEPS {
        let t = f32::from(i) / f32::from(STEPS) * 2.0 - 1.0;
        let outer = toward + std::f32::consts::PI + t * (std::f32::consts::PI - on_big);
        let hollow = back + t * on_small;
        let a = center + egui::Vec2::angled(outer) * big * k;
        let b = center + (away + egui::Vec2::angled(hollow) * small) * k;
        mesh.colored_vertex(a, color);
        mesh.colored_vertex(b, color);
        edge.push(a);
        inner.push(b);
    }
    for i in 0..u32::from(STEPS) {
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        mesh.add_triangle(2 * i + 1, 2 * i + 2, 2 * i + 3);
    }
    painter.add(mesh);
    // Smooth edges.
    edge.extend(inner.into_iter().rev());
    painter.add(egui::Shape::closed_line(edge, Stroke::new(0.5, color)));
}

/// A plugin's sign in the sidebar.
fn mark_sign(ui: &mut egui::Ui, p: &Palette, m: &Mark, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = p.sidebar_icon_back(resp.hovered());
        ui.painter().rect_filled(rect, p.corner.sign, bg);
        let color = banner_color(p, m.tone);
        let draw = match m.sign {
            Sign::Wifi => wifi_sign,
            Sign::Cable => cable_sign,
        };
        draw(ui.painter(), rect.center(), color);
        let gap = if bg == Color32::TRANSPARENT {
            p.sidebar
        } else {
            bg
        };
        tone_sign(ui.painter(), rect.center(), color, gap, m.tone);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
        // The box says it all.
        return resp;
    }
    resp.on_hover_text(&m.hover)
}

/// The wifi sign: a dot with three arcs over it.
fn wifi_sign(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let dot = center + egui::vec2(0.0, 5.5);
    painter.circle_filled(dot, 1.8, color);
    for r in [5.0f32, 8.6, 12.2] {
        let points: Vec<egui::Pos2> = (0..=12u8)
            .map(|i| {
                let a = (45.0 + 7.5 * f32::from(i)).to_radians();
                dot + egui::vec2(a.cos(), -a.sin()) * r
            })
            .collect();
        painter.add(egui::Shape::line(points, Stroke::new(1.7, color)));
    }
}

/// The plug of a network cable: four pins at the top, the clip and the cable below.
fn cable_sign(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let at = |x: f32, y: f32| center + egui::vec2(x, y);
    let stroke = Stroke::new(1.5, color);
    let plug = egui::Rect::from_min_max(at(-7.0, -7.5), at(7.0, 3.0));
    painter.rect_stroke(
        plug,
        CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Middle,
    );
    for x in [-3.5, 0.0, 3.5] {
        painter.line_segment([at(x, -7.5), at(x, -4.0)], stroke);
    }
    let clip = vec![at(-3.5, 3.0), at(-3.5, 5.5), at(3.5, 5.5), at(3.5, 3.0)];
    painter.add(egui::Shape::line(clip, stroke));
    painter.line_segment([at(0.0, 5.5), at(0.0, 8.5)], stroke);
}

/// Over a sign: a question mark, or crossed out, so it doesn't take seeing the colour.
fn tone_sign(
    painter: &egui::Painter,
    center: egui::Pos2,
    color: Color32,
    bg: Color32,
    tone: BannerTone,
) {
    match tone {
        BannerTone::Good => {}
        BannerTone::Ask => {
            let at = center + egui::vec2(7.0, 4.0);
            painter.circle_filled(at, 5.5, bg);
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(12.0),
                color,
            );
        }
        BannerTone::Bad => {
            let line = [
                center + egui::vec2(-8.0, -7.5),
                center + egui::vec2(8.0, 7.5),
            ];
            painter.line_segment(line, Stroke::new(4.5, bg));
            painter.line_segment(line, Stroke::new(1.7, color));
        }
    }
}

/// What is in a plugin's strip. True when its button was clicked.
fn banner_strip(ui: &mut egui::Ui, p: &Palette, b: &Banner, color: Color32) -> bool {
    egui::Sides::new()
        .shrink_left()
        .truncate()
        .show(
            ui,
            |ui| {
                let title = RichText::new(format!("{}  {}", banner_sign(b.tone), b.title))
                    .bold(p)
                    .color(lerp_color(color, p.text, 0.25));
                if b.text.is_empty() {
                    ui.label(title);
                    return;
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(title);
                    ui.label(RichText::new(&b.text).size(p.size.note).color(p.muted));
                });
            },
            |ui| {
                let button = if b.tone == BannerTone::Ask {
                    egui::Button::new(RichText::new(&b.button).bold(p).color(p.on_warning()))
                        .filled(p, color)
                } else {
                    egui::Button::new(&b.button)
                };
                ui.add(button.corner_radius(p.corner.button))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            },
        )
        .1
}

/// Text colour of a sidebar entry: faint green while a plugin is [`NavStatus::Active`] (T-53).
fn nav_fg(p: &Palette, status: NavStatus, on: bool, hot: bool) -> Color32 {
    let own = p.style.nav != Nav::Fill;
    let base = if on { p.nav_on_text } else { p.nav_text };
    if on && own {
        return base;
    }
    if matches!(status, NavStatus::Active(_)) {
        return lerp_color(base, p.success, if own { 1.0 } else { 0.6 });
    }
    theme::nav_color(p, on, hot)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// One short green dash per live item, centred under `icon_center` (T-53, style C).
fn active_ticks(painter: &egui::Painter, p: &Palette, icon_center: egui::Pos2, status: NavStatus) {
    let NavStatus::Active(n) = status else {
        return;
    };
    let n = n.min(5) as f32;
    let (w, gap) = (5.0, 2.5);
    let total = n * w + (n - 1.0) * gap;
    let y = icon_center.y + 12.0;
    for i in 0..n as usize {
        let x = icon_center.x - total / 2.0 + i as f32 * (w + gap);
        let r = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, 1.5));
        painter.rect_filled(r, CornerRadius::same(1), p.success);
    }
}

/// A small "!" for [`NavStatus::Attention`], centred on `pos`.
fn attention_mark(painter: &egui::Painter, p: &Palette, pos: egui::Pos2, size: f32) {
    painter.text(
        pos,
        egui::Align2::CENTER_CENTER,
        "!",
        egui::FontId::proportional(size),
        p.warning,
    );
}

/// What was clicked on a page's row in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavClick {
    Page,
    /// The number of [`NavStatus::Waiting`].
    Waiting,
    /// The arrow: fold the plugin's list away (`true`) or show it.
    Fold(bool),
}

/// What a row or icon in the sidebar shows.
struct NavRow<'a> {
    icon: &'a str,
    name: &'a str,
    status: NavStatus,
    /// Its page is open.
    on: bool,
    /// It has a list under it, folded or not.
    fold: Option<bool>,
}

impl<'a> NavRow<'a> {
    fn new(icon: &'a str, name: &'a str, on: bool) -> Self {
        Self {
            icon,
            name,
            status: NavStatus::Idle,
            on,
            fold: None,
        }
    }

    /// An unfolded list shows itself what is open and what waits, so the row doesn't.
    /// Returns the status and whether the row is lit.
    fn shown(&self) -> (NavStatus, bool) {
        match (self.fold, self.status) {
            (Some(false), NavStatus::Waiting(_)) => (NavStatus::Idle, false),
            (Some(false), status) => (status, false),
            (_, status) => (status, self.on),
        }
    }
}

/// The arrow on a row with a list, `click` big: a button of its own on top of the row.
/// Returns what it does when it was clicked.
fn fold_button(ui: &egui::Ui, p: &Palette, click: egui::Rect, row: &NavRow) -> Option<NavClick> {
    let folded = row.fold?;
    let id = egui::Id::unique(("hubba-nav-fold", row.name));
    let r = ui.interact(click, id, Sense::click());
    r.widget_info(|| {
        let what = format!("List under {}", row.name);
        egui::WidgetInfo::selected(egui::Role::Button, true, !folded, what)
    });
    let hot = r.hovered() || r.has_focus();
    if hot {
        let back =
            egui::Rect::from_center_size(click.center(), click.size().min(egui::vec2(22.0, 22.0)));
        ui.painter()
            .rect_filled(back, p.corner.icon, p.sidebar_icon_back(true));
    }
    let color = theme::nav_color(p, folded && row.on, hot);
    theme::chevron(ui.painter(), click.center(), !folded, color);
    let clicked = r
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if folded {
            "Show the list"
        } else {
            "Fold the list"
        })
        .clicked();
    clicked.then_some(NavClick::Fold(!folded))
}

/// How wide the arrow of a row with a list is.
const FOLD_WIDTH: f32 = 30.0;

/// One row in the sidebar (icon, name, status look). Returns what was clicked.
fn nav_row(ui: &mut egui::Ui, p: &Palette, row: &NavRow) -> Option<NavClick> {
    let (status, on) = row.shown();
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), Sense::click());
    let arrow = if row.fold.is_some() { FOLD_WIDTH } else { 0.0 };
    theme::nav_back(
        ui.painter(),
        p,
        rect,
        p.corner.nav.into(),
        (on, resp.hovered()),
        row.fold.is_none(),
    );
    let listed = row.fold == Some(false);
    let fg = nav_fg(p, status, on, resp.hovered() || listed);
    let left = rect.left_center() + egui::vec2(12.0, 0.0);
    let painter = ui.painter();
    painter.text(
        left,
        egui::Align2::LEFT_CENTER,
        row.icon,
        egui::FontId::proportional(p.size.nav_icon),
        fg,
    );
    let at = left + egui::vec2(26.0, 0.0);
    let font = theme::nav_font(p, p.size.nav, on);
    let mut job = egui::text::LayoutJob::simple_singleline(row.name.into(), font, fg);
    let count = match status {
        NavStatus::Waiting(n) => theme::waiting_count_size(p, n as usize).x + 14.0,
        _ => 0.0,
    };
    let room = rect.right() - at.x - 6.0 - count - arrow;
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let text = painter.layout_job(job);
    painter.galley(at - egui::vec2(0.0, text.size().y / 2.0), text, fg);
    active_ticks(painter, p, left + egui::vec2(7.0, 0.0), status);
    // What is at the end of the row, before the arrow.
    let end = rect.right_center() - egui::vec2(arrow, 0.0);
    if status == NavStatus::Attention {
        attention_mark(painter, p, end - egui::vec2(16.0, 0.0), p.size.body);
    }
    let mut waiting = false;
    if let NavStatus::Waiting(n) = status {
        let size = theme::waiting_count_size(p, n as usize);
        let gap = if row.fold.is_some() { 2.0 } else { 10.0 };
        let center = end - egui::vec2(gap + size.x / 2.0, 0.0);
        let wide = size.x + if row.fold.is_some() { 4.0 } else { 12.0 };
        let click = egui::Rect::from_center_size(center, egui::vec2(wide, rect.height()));
        let id = egui::Id::unique(("hubba-waiting", row.name));
        waiting = theme::waiting_button(ui, p, id, center, click, n as usize);
    }
    let fold = fold_button(ui, p, rect.with_min_x(rect.right() - arrow), row);
    let page = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    fold.or(waiting.then_some(NavClick::Waiting))
        .or(page.then_some(NavClick::Page))
}

/// How wide the version line must be for the link to GitHub to fit too.
const ROOM_FOR_LINK: f32 = 190.0;

/// A setting with a button at its right end.
fn at_right<'a>(
    ui: &mut egui::Ui,
    p: &Palette,
    name: &str,
    help: impl Into<theme::Help<'a>>,
    width: f32,
    button: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    theme::setting(ui, p, name, help, width, |ui| {
        let layout = Layout::right_to_left(Align::Center);
        ui.with_layout(layout, button).inner
    })
}

/// A setting with something long to read under it, closed until "Show" is pressed.
fn fold_row(
    ui: &mut egui::Ui,
    p: &Palette,
    key: &str,
    name: &str,
    inside: impl FnOnce(&mut egui::Ui),
) {
    let id = egui::Id::unique(("settings-fold", key));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let show = at_right(ui, p, name, "", 80.0, |ui| {
        let text = if open { "Hide" } else { "Show ▾" };
        theme::text_button(ui, text, p.size.body, theme::Tone::Link)
    });
    if show.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if open {
        ui.vertical(inside);
    }
}

/// What was clicked on a row of Settings > Plugins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PluginRow {
    /// The switch.
    Toggle,
    /// The row: show or hide what can be set.
    Open,
}

/// One plugin: what it is, and its switch. `open`: whether its settings show under it, `None`
/// if it has none. `beside` is drawn left of the switch.
fn plugin_row(
    ui: &mut egui::Ui,
    p: &Palette,
    plugin: &dyn Plugin,
    on: bool,
    open: Option<bool>,
    (version, beside): (Option<String>, impl FnOnce(&mut egui::Ui)),
) -> Option<PluginRow> {
    let id = egui::Id::unique(("plugin-row", plugin.id()));
    // The text leaves room for what is beside it, as wide as that was last time.
    let taken = ui.data(|d| d.get_temp(id)).unwrap_or(60.0);
    let back = ui.painter().add(egui::Shape::Noop);
    let mut clicked = None;
    let row = ui.horizontal(|ui| {
        let icon = RichText::new(plugin.icon()).size(p.size.icon);
        let icon = egui::Label::new(icon).selectable(false);
        ui.add_sized([20.0, p.size.icon], icon);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_max_width((ui.available_width() - taken - 8.0).max(60.0));
            let name = RichText::new(plugin.name()).bold(p);
            ui.add(egui::Label::new(name).selectable(false));
            let about = [Some(plugin.description().to_owned()), version];
            for text in about.into_iter().flatten().filter(|t| !t.is_empty()) {
                let text = RichText::new(text).size(p.size.note).color(p.muted);
                ui.add(egui::Label::new(text).wrap().selectable(false));
            }
        });
        let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut v = on;
            let toggle = theme::toggle(ui, &mut v).on_hover_text(if on { "On" } else { "Off" });
            if toggle.changed() {
                clicked = Some(PluginRow::Toggle);
            }
            let arrow = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
            beside(ui);
            (ui.min_rect(), arrow.0)
        });
        right.inner
    });
    let (right, arrow) = row.inner;
    ui.data_mut(|d| d.insert_temp(id, right.width()));
    let open = open?;
    let all = row.response.rect;
    // All of it but the switch, and a button if there is one.
    let end = if right.left() < arrow.left() - 1.0 {
        right.left() - 4.0
    } else {
        arrow.right()
    };
    let press = egui::Rect::from_min_max(all.min, egui::pos2(end, all.max.y));
    let r = ui.interact(press, id, Sense::click());
    let small = ui.interact(arrow, id.with("arrow"), Sense::CLICK);
    r.widget_info(|| {
        let name = format!("Settings of {}", plugin.name());
        egui::WidgetInfo::selected(egui::Role::Button, true, open, name)
    });
    let hot = r.hovered() || r.has_focus() || small.hovered();
    if hot {
        let fill = p.chip.gamma_multiply(0.5);
        let around = all.expand2(egui::vec2(6.0, 4.0));
        let shape = egui::Shape::rect_filled(around, p.corner.small, fill);
        ui.painter().set(back, shape);
    }
    let color = if hot { p.text } else { p.muted };
    theme::chevron(ui.painter(), arrow.center(), open, color);
    let hand = egui::CursorIcon::PointingHand;
    if r.on_hover_cursor(hand).clicked() || small.on_hover_cursor(hand).clicked() {
        clicked = Some(PluginRow::Open);
    }
    clicked
}

/// One icon in the narrow sidebar; its name shows on hover. Returns what was clicked.
fn nav_icon(ui: &mut egui::Ui, p: &Palette, row: &NavRow) -> Option<NavClick> {
    let (status, on) = row.shown();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), Sense::click());
    theme::nav_back(
        ui.painter(),
        p,
        rect,
        p.corner.nav.into(),
        (on, resp.hovered()),
        false,
    );
    let listed = row.fold == Some(false);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        row.icon,
        egui::FontId::proportional(p.size.nav_icon),
        nav_fg(p, status, on, resp.hovered() || listed),
    );
    active_ticks(ui.painter(), p, rect.center(), status);
    if status == NavStatus::Attention {
        attention_mark(
            ui.painter(),
            p,
            rect.right_top() + egui::vec2(-7.0, 9.0),
            p.size.label,
        );
    }
    let mut waiting = false;
    if let NavStatus::Waiting(n) = status {
        let center = rect.right_top() + egui::vec2(-6.0, 6.0);
        let size = theme::waiting_count_size(p, n as usize);
        let click = egui::Rect::from_center_size(center, size).expand(2.0);
        let id = egui::Id::unique(("hubba-waiting", row.name));
        waiting = theme::waiting_button(ui, p, id, center, click, n as usize);
    }
    let page = resp
        .on_hover_text(row.name)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    // The arrow has a line of its own here.
    let fold = row.fold.and_then(|_| {
        let (line, _) = ui.allocate_exact_size(egui::vec2(38.0, 14.0), Sense::hover());
        fold_button(ui, p, line, row)
    });
    fold.or(waiting.then_some(NavClick::Waiting))
        .or(page.then_some(NavClick::Page))
}

/// The open box with what's new after an update.
struct NewsBox {
    notes: Vec<Note>,
    /// The build used before, if versions between it and this one were skipped.
    since: Option<u64>,
    /// "Don't show again" is ticked. It counts once the box is closed.
    stop: bool,
    /// How tall everything but the list was in the last frame.
    around: f32,
}

/// How many lines of release notes show before "Show all".
const NOTES_PREVIEW: usize = 10;

/// Link under a version's short notes to its full notes on GitHub (or to all versions,
/// for a local build).
fn full_notes_link(ui: &mut egui::Ui, build: Option<u64>) {
    ui.add_space(2.0);
    match build {
        Some(b) => ui.hyperlink_to(
            "Read the full notes on GitHub →",
            crate::updater::release_url(b),
        ),
        None => ui.hyperlink_to(
            "All versions on GitHub →",
            format!("{}/releases", crate::updater::repo_url()),
        ),
    };
}

/// How many of the lines show at first. Not a heading last, with nothing under it.
fn preview_of(lines: &[Note]) -> usize {
    let most = lines.len().min(NOTES_PREVIEW);
    let item = |l: &Note| matches!(l, Note::Item { .. });
    lines[..most].iter().rposition(item).map_or(most, |i| i + 1)
}

/// Release notes, short form: group headings, and per change its bold title and one
/// short sentence. The first few lines show, with a button to show (or hide) the rest.
/// `key` keeps each list's open/closed state apart.
fn notes_list(ui: &mut egui::Ui, p: &Palette, key: &str, lines: &[Note]) {
    let id = egui::Id::unique(("notes_open", key));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    ui.vertical(|ui| {
        let preview = preview_of(lines);
        let shown = if open { lines.len() } else { preview };
        note_rows(ui, p, &lines[..shown]);
        let hidden = (lines[preview..].iter())
            .filter(|l| matches!(l, Note::Item { .. }))
            .count();
        if hidden > 0 {
            ui.add_space(4.0);
            let text = if open {
                "Show less".to_owned()
            } else {
                format!("Show all ({hidden} more)")
            };
            if ui.link(RichText::new(text).color(p.accent)).clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(id, open));
            }
        }
    });
}

/// Every line of release notes, below each other.
fn note_rows(ui: &mut egui::Ui, p: &Palette, lines: &[Note]) {
    for (i, l) in lines.iter().enumerate() {
        match l {
            Note::Group(name) => {
                if i > 0 {
                    ui.add_space(6.0);
                }
                ui.add(egui::Label::new(RichText::new(name).bold(p).color(p.text)).wrap());
            }
            Note::Item { title, text } => {
                // Title in the strong text colour (like `.bold()`), the short
                // sentence muted, wrapped as one paragraph.
                let font = egui::TextStyle::Body.resolve(ui.style());
                let fmt = |color| egui::TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                };
                let strong = ui.visuals().strong_text_color();
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = ui.available_width();
                job.append("• ", 0.0, fmt(p.muted));
                if !title.is_empty() {
                    job.append(title, 0.0, fmt(strong));
                    job.append(" ", 0.0, fmt(strong));
                }
                job.append(text, 0.0, fmt(p.muted));
                ui.add(egui::Label::new(job).wrap());
            }
        }
    }
}

/// One row in the Settings page's section menu. Returns true when clicked.
fn settings_menu_item(ui: &mut egui::Ui, p: &Palette, name: &str, on: bool) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::click());
    let painter = ui.painter();
    let corner = if p.style.nav == Nav::Fill {
        p.corner.small
    } else {
        p.corner.nav
    };
    theme::nav_back(painter, p, rect, corner.into(), (on, resp.hovered()), true);
    if on && p.style.nav == Nav::Fill {
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
        painter.rect_filled(bar, CornerRadius::same(2), p.accent);
    }
    painter.text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        theme::nav_font(p, p.size.item, on),
        if on { p.nav_on_text } else { p.muted },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// The logo (and the "hubba" wordmark when `with_name`) at the top of the sidebar.
/// Returns true when clicked.
fn brand(ui: &mut egui::Ui, p: &Palette, pictures: &Pictures, with_name: bool) -> bool {
    let mark = 28.0;
    let gap = 10.0;
    let name = with_name.then(|| {
        ui.painter().layout_no_wrap(
            "hubba".into(),
            egui::FontId::new(20.0, hubba_core::fonts::wordmark()),
            p.text,
        )
    });
    let name_size = name
        .as_ref()
        .map(|g| pictures.wordmark_size().unwrap_or(g.size()));
    let width = mark + name_size.map_or(0.0, |s| gap + s.x);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(width, mark), Sense::click());
    let mark_rect = egui::Rect::from_min_size(r.min, egui::vec2(mark, mark));
    if resp.hovered() {
        let around = r.expand2(egui::vec2(6.0, 4.0));
        ui.painter()
            .rect_filled(around, p.corner.nav, p.nav_hover());
    }
    if !pictures.paint_logo(ui.painter(), mark_rect) {
        crate::logo::paint_mark(ui.painter(), mark_rect, p.dark, p.line);
    }
    if let (Some(galley), Some(size)) = (name, name_size) {
        let top = mark_rect.center().y - size.y / 2.0;
        let rect = egui::Rect::from_min_size(egui::pos2(mark_rect.max.x + gap, top), size);
        if pictures.wordmark_size().is_some() {
            pictures.paint_wordmark(ui.painter(), rect);
        } else {
            ui.painter().galley(rect.min, galley, p.text);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Home")
        .clicked()
}

/// Quitting must always end hubba: if shutting down hangs anywhere (a window that won't
/// close, a background thread, a plugin's cleanup), exit anyway after a few seconds. Runs
/// on its own thread because the window may stop ticking once it starts closing.
fn exit_soon() {
    let _ = std::thread::Builder::new()
        .name("hubba-exit".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_secs(3));
            std::process::exit(0);
        });
}

/// Which window system the window talks to. On Linux under Wayland a window can't be
/// hidden (winit ignores it), so "keep running in the tray" did nothing and the close
/// button looked broken (T-76, Steam Deck). There hubba runs through Xwayland instead,
/// where hiding works like on X11 and the hidden window keeps ticking (devices and sync
/// need that). Only Wayland without Xwayland stays native; then closing quits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    /// Windows, macOS, X11, or Wayland through Xwayland.
    Default,
    X11OverWayland,
    WaylandOnly,
}

impl Backend {
    fn detect() -> Self {
        Self::from_env(cfg!(target_os = "linux"), |k| {
            std::env::var_os(k).is_some_and(|v| !v.is_empty())
        })
    }

    fn from_env(linux: bool, set: impl Fn(&str) -> bool) -> Self {
        if !linux || !set("WAYLAND_DISPLAY") {
            Backend::Default
        } else if set("DISPLAY") {
            Backend::X11OverWayland
        } else {
            Backend::WaylandOnly
        }
    }

    fn can_hide(self) -> bool {
        self != Backend::WaylandOnly
    }

    #[cfg_attr(
        not(target_os = "linux"),
        expect(clippy::unused_self, reason = "Linux only")
    )]
    fn hook(self) -> Option<eframe::EventLoopBuilderHook> {
        #[cfg(target_os = "linux")]
        if self == Backend::X11OverWayland {
            return Some(Box::new(|b| {
                use winit::platform::x11::EventLoopBuilderExtX11;
                b.with_x11();
            }));
        }
        None
    }
}

#[cfg(test)]
mod backend_tests {
    use super::Backend;

    #[test]
    fn wayland_uses_xwayland_when_it_is_there() {
        let env = |vars: &'static [&'static str]| move |k: &str| vars.contains(&k);
        assert_eq!(
            Backend::from_env(false, env(&["WAYLAND_DISPLAY", "DISPLAY"])),
            Backend::Default
        );
        assert_eq!(Backend::from_env(true, env(&["DISPLAY"])), Backend::Default);
        assert_eq!(
            Backend::from_env(true, env(&["WAYLAND_DISPLAY", "DISPLAY"])),
            Backend::X11OverWayland
        );
        assert_eq!(
            Backend::from_env(true, env(&["WAYLAND_DISPLAY"])),
            Backend::WaylandOnly
        );
        assert!(Backend::X11OverWayland.can_hide());
        assert!(!Backend::WaylandOnly.can_hide());
    }
}
