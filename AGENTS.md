# AGENTS.md: building on hubba with an AI agent

This file is for AI coding agents (Claude Code, Codex, Cursor, …) and for people
working with them. It explains how the app is put together and how to add a plugin.
`CLAUDE.md` points here.

## The idea in one paragraph

hubba is a blank-slate desktop app. **Every feature is a plugin.** The core only
provides a window with a sidebar, a global fuzzy search bar, local storage, and an MCP
server so agents can use the app. Plugins are ordinary Rust crates compiled into the app.
They implement one trait, `hubba_core::Plugin`. hubba is made for a person and an AI
working together: the person keeps the overview in hubba, the AI does the work and keeps
hubba up to date. So every feature is usable by an AI too, and explains itself to it.

## Layout

```
crates/hubba-core/     The plugin API. Plugins depend only on this.
  src/plugin.rs          Plugin trait, PluginContext, SearchItem, ToolSpec
  src/search.rs          Fuzzy, word-order-independent search (with tests)
  src/search/spot.rs     Where in a long text the words are: the line under a result
  src/shortcuts.rs       Keyboard shortcuts the user can change; a plugin lists its own
                           in `Plugin::shortcuts` and asks `shortcuts::pressed`
  src/storage.rs         JsonStore: atomic JSON files that reload when changed outside; the
                           window and every `hubba mcp` take turns saving (a lock per file)
  src/history.rs         Old versions of those files: which ones are kept, compressed
  src/sync.rs            SyncHub (hand data to other devices), version vectors, clocks
  src/theme/look.rs      What a theme is: colours, corners, text sizes, fonts, pictures
  src/theme/style.rs     How it draws a tag, the open card, a heading… (when colours aren't enough)
  src/theme/draw.rs      The drawing itself: dotted columns, hard shadows, switches…
  src/theme/glass.rs     Frosted glass on a picture: cards and panels in the themes that have one
  src/theme/ink.rs       Fits the user's own tag colours to a theme
  src/theme/fjord.rs …   A theme each (its fonts and pictures are in assets/themes/)
  src/theme/mod.rs       The list of themes, small widgets (card, chip, section_label, group)
  src/theme/dialog.rs    The frame of every dialog, and its row of buttons
  src/focus.rs           Going through hubba with Tab: the ring, and lists that scroll to it
  src/edit.rs            How a text field is left: saved, or put back with Esc (rule 6)
  src/exe.rs             Path of the running hubba (use it, not `current_exe`: see there)
  src/window.rs          Is a hubba window open? (for `hubba mcp`; also right after a crash)
  src/web.rs             Web addresses in text: where one ends, which site it goes to
  src/web_page.rs        A web page on a plugin's page: its place, how it is doing, its cookies
  src/fonts.rs           Bundled symbol font (icons look the same on every OS), and the
                           fonts a theme brings
  src/signs.rs           The lock, bin, folder… as thin lines: use these, never an emoji
crates/hubba-plugin/   The Rust SDK for your own plugins (.wasm files), ABI.md = the contract
crates/hubba-wasm/     Runs those files (wasmi sandbox) as ordinary `Plugin`s
  src/github.rs          Find and download a plugin from its own GitHub repository
  src/install.rs         What is installed from where, checked at every start; update, remove
  src/readme.rs          What a plugin's README says it is for: first lines, pictures
  src/suggest.rs         Plugins an AI suggests: only a link, and a no is remembered
  src/manage.rs          The dialogs around that: add from GitHub, update, log in, remove
  src/from_file.rs       A plugin file the user picks or drops on the window: same dialog
  src/http.rs, ws.rs     Requests and connections that stay open, to allowed hosts only
  src/login.rs           The user's own servers: address and key, never shown to the plugin
  src/web.rs             Web pages it may show: declared, asked about per address, forgotten
  src/limits.rs          What a plugin may use: memory, work, files, text
  src/clean.rs           Makes a plugin's own texts safe to show and to give an AI
  tests/attacks.rs       Hostile plugins that try to get out; add yours here
                         (tests/logins.rs: that try to get the user's key)
  tests/manage.rs        Clicks through the dialogs, with a pretend GitHub (tests/common/)
  tests/fixtures/        Plugin files built once for each plugin API: never rebuild them
                         (only testkit-latest.wasm, today's build, may be rebuilt)
examples/plugins/      How to write your own plugin + `jot`, a complete example
crates/hubba-app/      The binary `hubba`
  AGENT_GUIDE.md         The app's part of what an AI is told about hubba (see guide.rs)
  src/main.rs            CLI: `hubba`, `hubba mcp`, `hubba chat`, `hubba tools`, `hubba guide`, `hubba where`
  src/app.rs             Window: sidebar, search bar, central plugin area
  src/commands.rs        What the search bar (Ctrl+K) lists: things found + things it can do
  src/mcp.rs             MCP server (JSON-RPC over stdio)
  src/guide.rs           What an AI is told: on connecting (short) and by `hubba_guide` (full)
  src/assistant/         hubba's own assistant: a small model in Ollama on this computer that uses
                           some of the tools in mcp.rs. RULES.md = what it is told, tools.rs =
                           what it may do, asks first, and how a change is undone. Runs only
                           while a chat is open. host.rs = chats from paired devices (they
                           travel through hubba-core/src/chat.rs and the devices plugin).
                           errand.rs = the other side: what such a chat does on devices is done
                           by the device it is on, with its own permissions, never by the host.
                           bubble.rs = the button and chat in the window, off until
                           Settings → AI turns it on; setup.rs = what is missing there.
                           ollama.rs also starts Ollama; who.rs = which one answers, if two
  src/claude.rs          "Connect to Claude": add hubba to Claude Desktop / Claude Code
  src/news.rs            What's new, once after an update: which version it was shown for
  src/window_place.rs    The window opens where it was, as big as it was (window.json)
  src/sidebar.rs         How wide the sidebar is, and its edge that can be dragged
  src/pictures.rs        The logo and sidebar picture a theme brings
  src/glass.rs           The picture behind the page, and its blurred copy the glass shows
  src/art/               The themes' own pictures behind the page, painted by hubba: paint.rs =
                           the tools, fjord.rs … = a picture each
  src/backgrounds.rs     Pictures of the person's own behind the page: hubba's copies of them
  src/motion.rs          The computer's "less movement" setting (plugins ask `theme::still`)
  src/theme_ui.rs        Settings > Appearance: the small pictures of the themes, the previews
  src/theme_preview.rs   The example board in a theme hubba isn't drawn in, with its fonts
  src/shortcuts_ui.rs    Settings > Shortcuts: a list per place they work in, and its "press keys" window
  src/ai_apps.rs         Other AI apps (Codex, Cursor, VS Code…): where each keeps its settings
  src/ai_config.rs       Changes only hubba's entry in such a file (JSON with comments, TOML)
  src/ai_text.rs         Adds "keep the board up to date" to the instructions an AI app reads
  src/ai_yaml.rs         The same for YAML files (Hermes)
  src/ai_ui.rs           Settings → AI: the list of AI apps, the connected ones first
  src/plugins.rs         THE LIST OF PLUGINS (add yours here); own plugins reload on change
  src/new_plugin.rs      `hubba new-plugin` template + `hubba install-plugin`
  src/app_icon.rs        The theme's icon in the taskbar, tray, Start menu / app menu
  src/web/               Shows a web page over a plugin's page: WebView2 (Windows), WebKitGTK in
                         a process of its own (Linux, `hubba web-view`)
  src/tray.rs            Tray icon: closing the window hides it, the tray opens/quits
  src/instance.rs        One window per data folder: a second start shows the first
  src/uninstall.rs       `hubba uninstall`: what is removed, Windows "Installed apps" entry
  src/uninstall_ui.rs    The small "Uninstall hubba" window (asks first)
  tests/several_agents.rs  Several `hubba mcp` processes at once lose nothing
  assets/                hubba's own app icon (a theme brings its own, `Pictures::icon`)
plugins/tasks/         The first plugin: a task board
  AGENT_GUIDE.md         How an AI should use the boards and keep the person in the loop
  src/model.rs           Data and rules, no UI (easy to test)
  src/images.rs          Picture files (pasted screenshots), synced only to devices that ask
  src/pictures_ui.rs     Thumbnails in the task panel, paste (Ctrl+V), full-size view
  src/view.rs            Tag filter + column sort on this computer (view.json)
  src/ui.rs              The board UI (coloured tags, filter, sort, drag, copy for Claude)
  src/board_ui.rs        "New board" and "Board settings": name, tags (rename, colour), delete
  src/nav_ui.rs          The boards in the sidebar: open, drag, hide under "more", rename there
  src/find.rs            In the search bar: the line with the words, where a task then opens,
                           and what is listed before anything is typed
  src/glide.rs           Cards glide to a new place and glow, also when an AI moved them
  src/finished.rs        What is new in Done since the person looked, and where an empty column's
                           last card went
  src/sound.rs           The soft click when a card is dropped in Done: off from the start
  src/presets_ui.rs      "Tag presets": sets of tags for boards, opened from Board settings
  src/actions.rs         What the search bar can do here: new task, move the open one…
  src/archive_ui.rs      The archive page: tasks put away from the board (any column), per board
  src/restore.rs         Take one board, or one task on it, back to an older version (from `.history/`)
  src/phone.rs           The boards inside the Android app: what a page shows, what a press does
  src/versions_ui.rs     The Older versions page: pick a time, see the board as it was, restore all or one
  src/steps.rs           Steps in a task: each one merged on its own, kept by older hubbas
  src/waiting.rs         What waits for the person on every board: the sidebar's number, notifications
  src/short_notes.rs     Long notes an AI made shorter: only an AI's, the whole note is kept
  src/steps_ui.rs        The checklist in the open task, "3 of 5" and the bar on its card
  src/example.rs         The made-up board Settings > Appearance shows the themes with
  src/keys.rs            Task keys: every board numbers its own tasks (T-12, WEB-3)
  src/links.rs           Web links and task keys in notes and descriptions can be clicked
  src/quick.rs           "#bug !high" in a new task's title: what it means, suggestions
  src/quick_ui.rs        The "New task" field, and what is shown under it before Enter
  src/sync.rs            Sync rules: stamp local changes, merge another device's board
  src/random_sync.rs     Test: devices change and sync at random, must agree and lose nothing
  src/conflict_ui.rs     "Changed on two devices" dialog (side by side, word diff)
  src/lib.rs             Plugin impl + agent tools
plugins/devices/       Pair computers over wifi: clipboard + file transfer
  AGENT_GUIDE.md         How an AI should use the devices tools
  src/wire.rs            The network protocol (frames, messages, discovery packet)
  src/crypto.rs          Keys, TLS settings, device ids, pairing code
  src/link.rs            One encrypted connection (its own threads), file streaming
  src/docs.rs            Plugins' synced data of any size, compressed and in pieces
  src/service.rs         Background threads + all decisions (pairing, clipboard…)
  src/wait.rs            Sleep until a network socket has something, or someone wakes you
  src/clip.rs            The clipboard thread: looks only while sharing is on, reads it
                           only when something was copied
  src/model.rs           Saved data and helpers
  src/notify.rs          System notifications when a file or sent clipboard arrives, and the
                           app's quiet ones (`quietly`)
  src/fullscreen.rs      Is a game or a film in full screen? Then those stay away
  src/links.rs           "Open link there": check web links, open them in the browser
  src/battery.rs         This computer's battery (Linux /sys, Windows, macOS IOKit)
  src/browse.rs          Other devices browsing this computer's home folder and drives:
                           turns their paths into real ones, refuses anything outside
  src/input/             Mouse/keyboard sharing across the screen edge: layout.rs
                           (where devices' screens sit, edge arithmetic), capture_win.rs
                           (send: Windows low-level hooks), win/x11/uinput.rs (replay)
  src/net.rs             Which networks this computer is on, and the gate: nothing is sent,
                           heard or connected on a network the person doesn't trust
  src/networks_ui.rs     The Networks page, the strip and sign on every page, "are you sure?"
  src/ui.rs              The Devices page
  src/files_ui.rs        The Files page: this computer and a device side by side, drag to copy
  src/phone.rs, phone/   The same service inside the Android app (feature `phone`)
android/               The Android app, with its own versions: see android/README.md
```

## Rules for agents

1. **Keep plugins self-contained.** A plugin lives in `plugins/<id>/` and depends on
   `hubba-core` (and whatever crates it needs). It must not depend on another plugin or
   on `hubba-app`.
2. **Don't change `hubba-core`'s `Plugin` trait casually.** Every plugin implements it.
   If you must add a method, give it a default implementation so existing plugins still
   compile. Keep methods data-in/data-out (strings, JSON) so the API can later move to
   WebAssembly plugins.
3. **Store data only through `ctx.store(...)` (`JsonStore`).** Never write files
   elsewhere. (Binary files such as pictures go under `ctx.plugin_dir(<id>)`, with only
   a small reference in the JSON; see the tasks plugin's `images.rs`.) This keeps data in one folder and lets the window and the MCP server share
   it. They are separate processes that save the same files, so change data only inside
   `store.update(|data| …)`: decide what to write from the `data` it hands you, never from
   something read earlier. When a tool looks something up first and changes it in a second
   step, keep `let held = store.hold()?` until it's done, or another process may save in
   between. A tool must not answer "done" when `store.unsaved()` says it isn't. A save
   writes the whole file: never one per letter typed (`store.change_unsaved` shows it, save
   it on a pause; see `Typed` in the tasks plugin's `ui.rs`), and for work that usually
   changes nothing use `store.update_if`. To sync a plugin's data between computers, publish it with
   `ctx.sync_hub().publish(doc, json)` and merge what `take_inbox(doc)` returns (only in
   the window, i.e. when `ctx.background_services()`); see the tasks plugin's `sync.rs`.
4. **Separate data from UI.** Put data types and operations in `model.rs` with unit tests;
   `ui.rs` only draws and calls those operations; agent tools call the same operations.
5. **Every feature ships with its MCP tool.** hubba is "agents first": anything a person
   can do in the UI (a button, a switch, a setting, a list they can read) must also be an
   agent tool in the same pull request. A PR that adds a feature without its tool isn't
   done. Tool names are `snake_case`; they are exposed over MCP as `<plugin id>_<name>`.
   App-level features (not in a plugin, e.g. Settings) get a `hubba_*` tool in
   `crates/hubba-app/src/mcp.rs`. Check with `cargo run -- tools`. Write tools that small
   models can use: see [Tools any AI can use](#tools-any-ai-can-use).
   Deliberate exceptions, decided by the maintainer: accepting a device pairing, trusting
   a network (hiding on one is a tool), letting another device chat with the assistant here,
   letting other devices browse this computer's files, making a task board private
   or visible to agents, connecting or disconnecting AI apps, changing an AI app's own
   instructions, installing, updating or removing somebody's plugin (an AI can suggest one),
   and uninstalling hubba stay human-only (no agent tool). Turning browsing
   off is a tool.
6. **Use the theme.** Get colours with `theme::palette(ui.ctx())` and use `theme::card`,
   `theme::chip`, `theme::section_label` so the plugin matches the app in every theme.
   Never write a colour, a corner radius or a text size of your own: with `p` the palette,
   use `p.text`, `p.corner.card`, `.size(p.size.note)`, and `.title(&p)` / `.bold(&p)`
   instead of `.strong()` (`use theme::ThemedText`). Is what you need missing? Add it to
   `theme/look.rs`, named after what it is for. A theme changes how things look, never
   where information or buttons are.
   In most themes the page is a picture, and cards on it are glass (`theme/glass.rs`): show a
   frame of your own that lies on the page with `theme::pane(ui, &p, frame, …)`, filled with
   `p.sheet`. `p.panel` is for what lies on top of the page and is never see-through.
   A question or a window on top is a `theme::Dialog` with its buttons in `theme::answers`
   (it fits small windows by itself), a box to tick is `theme::checkbox`, a row in
   Settings is `theme::setting_switch` or `theme::setting`, a menu row with
   an icon is `theme::icon_row`, and a text button first on its line is
   `theme::text_button_first`. Call `focus::follow(ui)` last in a `ScrollArea`, so Tab can
   scroll it. Everything that can be clicked reacts to the mouse: a pointing hand and a
   change of colour.
   A new theme = one file like `theme/fjord.rs` plus its line in `theme::THEMES`; Settings
   and the agents' tool list it from there. Its fonts must allow being shipped (keep the
   licence beside the file). One with `glass` also needs a picture behind the page, which
   hubba paints itself as big as the window: a file like `hubba-app/src/art/fjord.rs` plus
   its line in `art::painter`. hubba's own two themes are what everything defaults to
   (`Style::PLAIN`, `Details::FULL`): add a style there first, so they never change.
   Editing works the same everywhere: no Save buttons. A field is saved when it is left
   (Enter or a click elsewhere), Esc puts the old value back, an empty name changes
   nothing; use `edit::left(&response)`. What Esc closes asks `edit::esc_closes(ctx)`.
   Ask "are you sure?" only about what can't be undone; otherwise do it and offer *Undo*.
7. **Every pull request starts with a release-notes section** in its description:
   `## Release notes` (or `## Nytt för dig`, the same in Swedish; the PR template has it
   ready). Short, plain-language bullets about what's new or fixed for the person using
   hubba (not file names or internals). It is for the maintainer reviewing the PR; the
   notes people read about an update come from `CHANGELOG.md` (see Releasing).
8. Before you finish: `cargo fmt`, `cargo clippy --all-targets` (no warnings),
   `cargo test`. Clippy runs with the `pedantic` group (see `[workspace.lints]` in
   `Cargo.toml`); allow a lint locally only with `#[expect(..., reason = "...")]`.
9. Every pull request is checked against a **performance budget** (see below). If a
   change is meant to cost more, update the budget in the same PR and say why.

## Your own plugin, or a built-in one?

- **Your own plugin** (for yourself, survives hubba updates, no pull request): a `.wasm`
  file made with the `hubba-plugin` crate. Follow
  [examples/plugins/README.md](examples/plugins/README.md), not the steps below.
- **A built-in plugin** (part of hubba for everyone, via a pull request): follow the
  steps below.

Rules for the plugin file API (`crates/hubba-plugin`, `crates/hubba-wasm`):

- **Never break a plugin file that already exists.** The ABI (`crates/hubba-plugin/ABI.md`)
  only grows: new requests and new imports are fine, changing or removing one is not.
  A breaking change needs a new API version that hubba runs *next to* the old one
  (`SUPPORTED_API`), and a new frozen fixture in `crates/hubba-wasm/tests/fixtures/`.
- Never rebuild `tests/fixtures/*-api<N>.wasm`: they prove old plugins still load.
- Keep the ABI language-neutral (bytes, JSON, `i32`/`i64`), so other languages can
  implement it.
- Anything a plugin can reach outside its sandbox (network, notifications…) is a new
  import that the user must be able to allow or refuse per plugin.
- **Plugin files are other people's code.** Every import charges for the work it causes and
  caps what it is given (`limits.rs`); text a plugin shows or tells an AI goes through
  `clean.rs`. An installed plugin's id belongs to its GitHub repository (by number), and its
  file is checked before it starts (`install.rs`). An AI can use an installed plugin only
  after the user said yes for that plugin (`Plugin::open_to_ai`). A new import or field gets
  an attack in `crates/hubba-wasm/tests/attacks.rs`.

## Adding a built-in plugin, step by step

Example: a "weather" plugin.

**1. Create the crate**

```
plugins/weather/
  Cargo.toml
  src/lib.rs
```

`plugins/weather/Cargo.toml`:

```toml
[package]
name = "hubba-weather"
version.workspace = true
edition.workspace = true
license.workspace = true

[dependencies]
hubba-core.workspace = true
serde.workspace = true
```

**2. Implement the trait** (`plugins/weather/src/lib.rs`), minimal version:

```rust
use hubba_core::egui;
use hubba_core::serde_json::{json, Value};
use hubba_core::theme::{self, ThemedText as _};
use hubba_core::{JsonStore, Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};
use serde::{Deserialize, Serialize};

pub const ID: &str = "weather";

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    city: String,
}

pub struct WeatherPlugin {
    settings: JsonStore<Settings>,
}

impl WeatherPlugin {
    pub fn new(ctx: &PluginContext) -> Self {
        Self { settings: ctx.store(ID, "settings.json") }
    }
}

impl Plugin for WeatherPlugin {
    fn id(&self) -> &'static str { ID }
    fn name(&self) -> &'static str { "Weather" }
    fn icon(&self) -> &'static str { "☀" }

    fn refresh(&mut self) {
        self.settings.reload_if_changed();
    }

    fn search_items(&self) -> Vec<SearchItem> {
        vec![SearchItem { id: "city".into(), title: format!("Weather in {}", self.settings.get().city), ..Default::default() }]
    }

    // The search items come only from this store: ask for them again only when it changes.
    fn search_revision(&self) -> Option<u64> {
        Some(self.settings.generation())
    }

    // What an AI is told about this plugin (see "Teach the AI your plugin" below).
    fn agent_guide(&self) -> &'static str {
        "Shows the weather for one city. weather_set_city changes the city; only do that when the person asks."
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new(
            "set_city",
            "Set which city the weather is shown for.",
            json!({"type": "object", "properties": {
                "city": {"type": "string", "description": "City name, e.g. \"Stockholm\""}
            }, "required": ["city"]}),
        )]
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        match name {
            "set_city" => {
                let city = hubba_core::plugin::args::required_str(&args, "city")?.to_owned();
                self.settings.update(|s| s.city = city.clone());
                Ok(json!({ "city": city }))
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui.ctx());
        egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
            ui.label(egui::RichText::new("Weather").size(p.size.page).title(&p));
            theme::section_label(ui, &p, "City");
            let mut city = self.settings.get().city.clone();
            if ui.text_edit_singleline(&mut city).changed() {
                self.settings.update(|s| s.city = city);
            }
        });
    }
}
```

**3. Register it**

- Root `Cargo.toml`: add `"plugins/weather"` to `members` and
  `hubba-weather = { path = "plugins/weather" }` under `[workspace.dependencies]`.
- `crates/hubba-app/Cargo.toml`: add `hubba-weather.workspace = true`.
- `crates/hubba-app/src/plugins.rs`: add `Box::new(hubba_weather::WeatherPlugin::new(ctx)),`.

**4. Check it**

```
cargo test && cargo clippy --all-targets
cargo run                 # see it in the sidebar
cargo run -- tools        # see its agent tools
```

## Notes on the trait

| Method | When it is called | Notes |
|---|---|---|
| `id`, `name`, `icon` | always | `id` is permanent (folder name, tool prefix) |
| `description` | Settings page | one sentence |
| `nav_status` | every frame | sidebar look: `Idle` grey, `Active(n)` faint green + n dashes, `Attention` "!", `Waiting(n)` the number of things that wait for the person's answer (the only count there), which also puts an orange dot on the tray icon |
| `nav_list`, `fold_nav_list`, `nav_list_ui` | every frame / the arrow is clicked / every frame while unfolded | a list of the plugin's own under its row in the sidebar (the boards). Draw rows with `theme::nav_back`, `nav_color` and `nav_font`, also for the sidebar with only icons (`look.icons`); return `true` to show the plugin's page |
| `next_waiting` | the number of `Waiting` is clicked | show the next thing that waits |
| `take_notice` / `notice_clicked` | after every `refresh` / a click on it | something new that waits for the person, once: a quiet notification while they are not in hubba's window, never over full screen |
| `tray_note` | every frame | one short sentence the person must notice even with the window hidden ("Laptop is controlling this computer"): the tray icon gets a dot, the sentence is its tooltip. Read a field, don't compute |
| `banner`, `banner_clicked` | every frame | a strip along the top of every page while something is off (hubba is hiding on this network). Rare: one that is always there is soon not seen |
| `mark`, `mark_clicked` | every frame | the small sign at the bottom of the sidebar, always there (which network this is) |
| `dialogs` | every frame, on any page | questions that must work on top of other pages, e.g. after `banner_clicked`; draw nothing otherwise |
| `takes_files` | every frame while selected | `true` while a file dropped on your page means something (a picture for the open task). Otherwise hubba takes a dropped plugin file (`.wasm`) and offers to add it |
| `refresh` | when something happened (at most 1×/s), once a minute when nothing does, and before each tool call | call `store.reload_if_changed()`. Something changed on your own thread? `request_repaint` brings the next one |
| `search_items` | when the user searches and your data changed since last time | return everything findable; hubba prepares the text once and keeps it, so it is not called per keystroke |
| `search_revision` | before each search | a number that changes when `search_items` would change, e.g. `store.generation()`; without it (`None`) items are asked for again after every `refresh` |
| `open_item` | user picked one of your search results | select/show that item |
| `actions` / `run_action` | while the user searches / picks one | things the search bar (Ctrl+K) can do right now ("Move T-12 to Done"). Start with the verb, offer only what can be undone and would change something; each must be an agent tool too |
| `tools` / `call_tool` | MCP `tools/list` / `tools/call` | args are JSON; return JSON (a plain JSON string is sent as plain text) or an error string |
| `agent_guide` | when an AI connects, and by `hubba_guide` | plain-English how-to for AIs; first paragraph = the short version (see below) |
| `ui` | every frame while selected | immediate-mode egui: draw from state each frame |
| `go_home` | the page's row in the sidebar is clicked while it is open | back to the start view: close sub-pages and what is open |
| `location`, `has_location`, `go_to_location` | after every frame / going back or forward | where on your page the person is, as a short text of your own (the open board and task). Every change is a step for the mouse's back and forward buttons and Alt+arrows; a place that is gone is skipped |
| `has_settings` / `settings_page` / `settings_title` / `settings_ui` | Settings page, while the plugin is on | optional settings, shown under the plugin's row in Settings > Plugins when it is pressed, or on a page of its own in the Settings menu (named `settings_title`, default: the plugin's name) with `settings_page`; draw each as a row with `theme::setting_switch` or `theme::setting`; to jump there from the plugin (e.g. a ⚙ button), call `hubba_core::plugin::open_settings(ctx, ID)`; still give each setting an agent tool |

## Teach the AI your plugin

hubba explains itself to every AI that connects, so the person doesn't have to. Your
plugin adds its own part with `agent_guide()`. For more than a line or two, keep the text
in `plugins/<id>/AGENT_GUIDE.md` and return `include_str!("../AGENT_GUIDE.md")`, like the
tasks and devices plugins do.

- **First paragraph** (everything before the first blank line): sent to every AI the
  moment it connects (MCP `instructions`). Two to four sentences: what the plugin is for
  and which tool to start with. All plugins share about 2000 characters here (Claude Code
  cuts the rest), so a plugin that doesn't fit is only named.
- **The rest**: shown when the AI calls `hubba_guide` (the AI is asked to do that once per
  conversation; `hubba guide` prints the same). Explain the words the person uses, which
  tool to use when, and what to be careful with (anything that deletes, sends or can't be
  undone: "only when the person asks").
- Write for a small model: short sentences, one idea each, real tool names, concrete
  examples. No hidden assumptions.

hubba's way of working with a person (keep the board up to date: *In progress* when
starting, a short note at each meaningful step, *Done* when finished) is in
`plugins/tasks/AGENT_GUIDE.md`. If your plugin does work the person should follow, say
how it fits that.

## Tools any AI can use

Small models read only the tool's name, its description and its arguments. Make those
enough:

- **The description says what the tool does and when to use it**, in one to three
  sentences. Mention the tool to call first, if there is one ("Take the id from
  list_devices"). Keep it under 2048 characters: Claude Code cuts longer ones.
- **Every argument has a `description`** with an example, or an `enum` with the allowed
  values. A test (`every_tool_and_argument_is_explained` in `mcp.rs`) fails otherwise.
- **Accept what people and models tend to write**: "T-12" and 12, "in progress" and
  "in_progress", a device's name or part of it. Match names without caring about case.
- **Errors say what to do next**: not "invalid id" but "no task T-99 (see list_tasks)",
  not "unknown tool" but the list of the plugin's real tools.
- **Answer with what changed**, so the AI can check its work without another call.
- Anything risky (deleting, running commands, sending) says in its description to do it
  only when the person asked.

## Stability rules the app enforces

- **On/off per plugin.** The user can switch any plugin off in Settings. A switched-off
  plugin is not drawn, not searched, not refreshed and its tools are hidden from agents.
  Its data stays. Don't assume your plugin is always running.
- **Crash isolation.** If a plugin panics in `ui`, `refresh`, `search_items` or
  `call_tool`, the app catches it, shows "<plugin> stopped working" with a *Try again*
  button, and keeps running. Still: return `Err(...)` from tools instead of panicking,
  and never `unwrap()` on data from disk or from agents.
- **API version.** `hubba_core::API_VERSION` (now 1) changes only when the `Plugin` trait
  changes in a way that breaks plugins. New trait methods get default implementations so
  existing plugins keep compiling.
- **Speed.** `ui` runs every frame: don't do file or network work there. Load in `new`,
  pick up changes in `refresh`, and do slow work (network) on a background thread.
- **Sleep.** Nothing runs when there is nothing to do: a thread waits for an event (a
  channel, a socket through `wait.rs`), not in a loop with a short timeout. Is a clock
  really needed, use the longest one that works, and only while someone needs the answer.
- **Background services** (network listeners, watchers) may only start when
  `ctx.background_services()` is true. The window sets it; `hubba mcp` doesn't, so a
  service runs in exactly one process. Start lazily from `refresh`, and stop when
  `refresh` stops being called for a few seconds (that's how "switched off" looks from
  inside a plugin; see `plugins/devices/src/service.rs`). Agent tools that need the
  service can drop requests in a JSON file the service polls (`outbox.json` there).
- **History.** `JsonStore` keeps old versions of each file in `.history/` (one copy per
  10 min at most, compressed and sparser with age; `history.rs`). A file that can't be read
  any more is replaced with the newest version there that can. Use `.without_history()` for
  machine state and `.private()` for secrets.
- **Power cuts.** A save waits until the data is on the disk (some milliseconds). For a
  file that is saved while someone types or drags, add `.saved_often()`, so it doesn't.

## What CI checks (free, on GitHub's servers)

Every pull request and every push to `main` runs `.github/workflows/ci.yml`:

- **Linux, Windows:** fmt, clippy (pedantic, no warnings) and all tests; next to them a
  release build, whose window must open. Rust is pinned in `rust-toolchain.toml`, so a new Rust release can't change
  lints or numbers by surprise.
- **macOS** is not part of it, because GitHub often has no Mac free. `macos.yml` runs the
  same checks on `main` every morning; a red run there is fixed first thing. The pull request
  only runs clippy on the macOS code, from Linux (`ci/clippy_macos.sh`, works on your own
  machine too). After merging something that behaves differently on a Mac, start
  `gh workflow run macos.yml --ref main`.
- **Dependencies:** `cargo deny` (known security holes, licences, sources; rules in
  `deny.toml`) and `cargo machete` (dependencies nothing uses).
- **Resource budget** (Linux release build): `ci/perf/measure.py` seeds 200 tasks through
  `hubba mcp`, opens the window under Xvfb and measures time to first frame, idle CPU,
  memory, threads and how often one wakes up, plus the binary size on every OS.
- **Benchmarks:** `plugins/tasks/examples/bench.rs` workloads under valgrind count
  executed instructions (identical on every run, so a 3 % slowdown shows).
- **Heap budget:** `plugins/tasks/tests/heap.rs` counts allocations with dhat (part of
  `cargo test`, Linux).

All limits live in `ci/perf/budget.json` (and in `tests/heap.rs`); the job summary shows
a table with each number, its baseline and its limit. To accept a change on purpose:
`python3 ci/perf/measure.py <binary> [--bench] --update`, commit `budget.json`, and say
why in the PR. The macOS size has a wider limit, since it is only measured after merging
(`macos.yml`); the Linux and Windows sizes catch growth in the pull request.
`.github/workflows/nightly.yml` runs the slow checks every night: new
security advisories, the devices soak test, 10 minutes of idle, and Miri (undefined
behaviour) on the pure-logic tests.

## Versions

Versions look like `0.1.7`: `MAJOR.MINOR` come from `version` in the root `Cargo.toml`,
and `PATCH` is the release number.

**Releasing.** Merging to `main` does not publish anything. Small PRs are merged one at
a time, each tested by CI against the current `main`. A version is published only with
the maintainer's explicit consent: run the *Release* workflow on `main` (GitHub →
Actions → Release → Run workflow, or `gh workflow run release.yml --ref main`). It builds
Windows and Linux (`macos.yml` adds the macOS file to the same release the next morning, or
when started by hand; until then hubba on a Mac stays on its version) and uses the version's `CHANGELOG.md` entry as the release notes (GitHub
release and Settings → What's new); without an entry it stops before building.
Before releasing, add that entry (the version's last number is the Release workflow's
next run number). Write it like a game's patch notes, in English: groups `### Features`,
`### Improvements`, `### Bug fixes`, one bullet per change written as
`- **Short title.** One short sentence.`, with optional details in indented sub-bullets
(plain sentences about what changed for the user; a bug fix says what went wrong and that
it works now). The app's What's new shows only the title and the short sentence, with a
link to the full notes on GitHub. No task ids, PR numbers or internals. `python3 ci/release_notes.py --check`
(also run in CI) checks the format.

- Stay on `0.x` until **1.0**, which means full KDE Connect-level features (syncing and
  talking between your own computers).
- Bump `MINOR` in `Cargo.toml` (e.g. `0.1.0` → `0.2.0`) when a milestone lands, like a new
  plugin or a big feature. Never change `PATCH` by hand.
- hubba installs an update only if the download matches the checksum GitHub shows for that
  release file (`digest`, which GitHub adds by itself). Don't replace a file in a published
  release while people may be downloading it: make a new release.
- Release tags stay `build-<N>` because installed apps use them to find updates. Don't
  rename them.

## MCP (how agents use the running app's data)

`hubba mcp` starts an MCP server on stdin/stdout. It shares the data folder with the
window. Users connect it with **Settings → AI → Connect** next to Claude (or
`hubba connect-claude`), which edits Claude Desktop's config (merge only, backup first)
and runs `claude mcp add`. Any other AI app that speaks MCP over stdio just runs
`/path/to/hubba mcp`. By hand, for example Claude Code:

```
claude mcp add --scope user hubba -- /path/to/hubba mcp
```

**What the AI is told.** On `initialize` the server sends `instructions`: what hubba is,
the first paragraph of each switched-on plugin's `agent_guide`, and "call hubba_guide".
`hubba_guide` returns the whole guide as plain text (`crates/hubba-app/AGENT_GUIDE.md`,
then every plugin's guide). Some apps ignore `instructions` (Claude Desktop did at the
end of 2026), which is why `hubba_guide`'s own description asks to be called first.
`hubba guide` prints the guide in a terminal.

A tool can hand pictures to the agent: return them under `mcp_images`
(`[{"data": <base64>, "mime_type": "image/png"}]`) and the MCP server sends them as
image content (see `tasks_get_image`).

Tools: the app's own `hubba_guide`, `hubba_search` (all plugins), `hubba_list_plugins`,
`hubba_set_plugin_enabled`, `hubba_get_settings`, `hubba_update_settings`, `hubba_window` (show/hide/quit), plus each
switched-on plugin's tools, e.g. `tasks_list_tasks`, `tasks_resolve_conflict`,
`devices_get_status`, `devices_send_file`, `devices_open_link`. When a plugin is switched on or off the server
sends `notifications/tools/list_changed`. Device tools that need the network are carried
out by the open window (through `outbox.json`); `devices_get_status` reads `status.json`.

To try things without touching real data, set `HUBBA_DATA_DIR=/tmp/hubba-test`.
