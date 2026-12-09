# AGENTS.md: building on hubba with an AI agent

This file is for AI coding agents (Claude Code, Codex, Cursor, …) and for people
working with them. It explains how the app is put together and how to add a plugin.
`CLAUDE.md` points here.

## The idea in one paragraph

hubba is a blank-slate desktop app. **Every feature is a plugin.** The core only
provides a window with a sidebar, a global fuzzy search bar, local storage, and an MCP
server so agents can use the app. Plugins are ordinary Rust crates compiled into the app.
They implement one trait, `hubba_core::Plugin`.

## Layout

```
crates/hubba-core/     The plugin API. Plugins depend only on this.
  src/plugin.rs          Plugin trait, PluginContext, SearchItem, ToolSpec
  src/search.rs          Fuzzy, word-order-independent search (with tests)
  src/storage.rs         JsonStore: atomic JSON files that reload when changed outside
  src/sync.rs            SyncHub (hand data to other devices), version vectors, clocks
  src/theme.rs           Palette + small widgets (card, chip, section_label)
  src/fonts.rs           Bundled symbol font (icons look the same on every OS)
crates/hubba-app/      The binary `hubba`
  src/main.rs            CLI: `hubba`, `hubba mcp`, `hubba tools`, `hubba where`
  src/app.rs             Window: sidebar, search bar, central plugin area
  src/mcp.rs             MCP server (JSON-RPC over stdio)
  src/claude.rs          "Connect to Claude": add hubba to Claude Desktop / Claude Code
  src/plugins.rs         THE LIST OF PLUGINS (add yours here)
  src/tray.rs            Tray icon: closing the window hides it, the tray opens/quits
  src/instance.rs        One window per data folder: a second start shows the first
  src/uninstall.rs       `hubba uninstall`: what is removed, Windows "Installed apps" entry
  src/uninstall_ui.rs    The small "Uninstall hubba" window (asks first)
  assets/                App icon (PNG) for the window and the tray
plugins/tasks/         The first plugin: Jira-style task board
  src/model.rs           Data and rules, no UI (easy to test)
  src/images.rs          Picture files (pasted screenshots), synced only to devices that ask
  src/pictures_ui.rs     Thumbnails in the task panel, paste (Ctrl+V), full-size view
  src/view.rs            Tag filter + column sort on this computer (view.json)
  src/ui.rs              The board UI (coloured tags, filter, sort, drag, copy for Claude)
  src/settings_ui.rs     Its section on the Settings page (tag colours, delete a tag)
  src/sync.rs            Sync rules: stamp local changes, merge another device's board
  src/conflict_ui.rs     "Changed on two devices" dialog (side by side, word diff)
  src/lib.rs             Plugin impl + agent tools
plugins/devices/       Pair computers over wifi: clipboard + file transfer
  src/wire.rs            The network protocol (frames, messages, discovery packet)
  src/crypto.rs          Keys, TLS settings, device ids, pairing code
  src/link.rs            One encrypted connection (one thread), file streaming
  src/service.rs         Background threads + all decisions (pairing, clipboard…)
  src/model.rs           Saved data and helpers
  src/notify.rs          System notifications when a file or sent clipboard arrives
  src/links.rs           "Open link there": check web links, open them in the browser
  src/input/             Mouse/keyboard sharing across the screen edge: layout.rs
                           (where devices' screens sit, edge arithmetic), capture_win.rs
                           (send: Windows low-level hooks), win/x11/uinput.rs (replay)
  src/ui.rs              The Devices page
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
   it. To sync a plugin's data between computers, publish it with
   `ctx.sync_hub().publish(doc, json)` and merge what `take_inbox(doc)` returns (only in
   the window, i.e. when `ctx.background_services()`); see the tasks plugin's `sync.rs`.
4. **Separate data from UI.** Put data types and operations in `model.rs` with unit tests;
   `ui.rs` only draws and calls those operations; agent tools call the same operations.
5. **Every feature ships with its MCP tool.** hubba is "agents first": anything a person
   can do in the UI (a button, a switch, a setting, a list they can read) must also be an
   agent tool in the same pull request. A PR that adds a feature without its tool isn't
   done. Tool names are `snake_case`; they are exposed over MCP as `<plugin id>_<name>`.
   App-level features (not in a plugin, e.g. Settings) get a `hubba_*` tool in
   `crates/hubba-app/src/mcp.rs`. Check with `cargo run -- tools`.
   Deliberate exceptions, decided by the owner: accepting a device pairing and
   uninstalling hubba stay human-only (no agent tool).
6. **Use the theme.** Get colours with `theme::palette(ui.ctx())` and use `theme::card`,
   `theme::chip`, `theme::section_label` so the plugin matches the app in dark and light mode.
7. **Every pull request starts with a `## Nytt för dig` section** (Swedish; `## Release
   notes` also works) in its description: short, plain-language bullets about what's new or fixed for the person using hubba (not
   file names or internals). When the next version is released, the sections of all
   PRs merged since the previous version are combined into its notes, so it is what
   people read about the update. The PR template has the section ready.
8. Before you finish: `cargo fmt`, `cargo clippy --all-targets` (no warnings),
   `cargo test`. Clippy runs with the `pedantic` group (see `[workspace.lints]` in
   `Cargo.toml`); allow a lint locally only with `#[expect(..., reason = "...")]`.
9. Every pull request is checked against a **performance budget** (see below). If a
   change is meant to cost more, update the budget in the same PR and say why.

## Adding a plugin, step by step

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
use hubba_core::{theme, JsonStore, Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};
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

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new(
            "set_city",
            "Set which city the weather is shown for.",
            json!({"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}),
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
            ui.label(egui::RichText::new("Weather").size(22.0).strong());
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
| `nav_status` | every frame | sidebar look: `Idle` grey, `Active(n)` faint green + n dashes, `Attention` "!" (no counts) |
| `refresh` | ~1×/s and before each tool call | call `store.reload_if_changed()` |
| `search_items` | when the user searches and your data changed since last time | return everything findable; hubba prepares the text once and keeps it, so it is not called per keystroke |
| `search_revision` | before each search | a number that changes when `search_items` would change, e.g. `store.generation()`; without it (`None`) items are asked for again after every `refresh` |
| `open_item` | user picked one of your search results | select/show that item |
| `tools` / `call_tool` | MCP `tools/list` / `tools/call` | args are JSON; return JSON or an error string |
| `ui` | every frame while selected | immediate-mode egui: draw from state each frame |
| `has_settings` / `settings_title` / `settings_ui` | Settings page, while the plugin is on | optional settings, folded away under the Appearance section with `settings_title` (default: the plugin's name); to jump there from the plugin (e.g. a ⚙ button), call `hubba_core::plugin::open_settings(ctx, ID)`; still give each setting an agent tool |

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
- **Background services** (network listeners, watchers) may only start when
  `ctx.background_services()` is true. The window sets it; `hubba mcp` doesn't, so a
  service runs in exactly one process. Start lazily from `refresh`, and stop when
  `refresh` stops being called for a few seconds (that's how "switched off" looks from
  inside a plugin; see `plugins/devices/src/service.rs`). Agent tools that need the
  service can drop requests in a JSON file the service polls (`outbox.json` there).
- **History.** `JsonStore` keeps old versions of each file in `.history/` (one copy per
  10 min at most). Use `.without_history()` for machine state and secrets.

## What CI checks (free, on GitHub's servers)

Every pull request and every push to `main` runs `.github/workflows/ci.yml`:

- **Linux, Windows, macOS:** fmt, clippy (pedantic, no warnings), all tests, a release
  build. Rust is pinned in `rust-toolchain.toml`, so a new Rust release can't change
  lints or numbers by surprise.
- **Dependencies:** `cargo deny` (known security holes, licences, sources; rules in
  `deny.toml`) and `cargo machete` (dependencies nothing uses).
- **Resource budget** (Linux job): `ci/perf/measure.py` seeds 200 tasks through
  `hubba mcp`, opens the window under Xvfb and measures time to first frame, idle CPU,
  memory and threads, plus the binary size on every OS.
- **Benchmarks:** `plugins/tasks/examples/bench.rs` workloads under valgrind count
  executed instructions (identical on every run, so a 3 % slowdown shows).
- **Heap budget:** `plugins/tasks/tests/heap.rs` counts allocations with dhat (part of
  `cargo test`, Linux).

All limits live in `ci/perf/budget.json` (and in `tests/heap.rs`); the job summary shows
a table with each number, its baseline and its limit. To accept a change on purpose:
`python3 ci/perf/measure.py <binary> [--bench] --update`, commit `budget.json`, and say
why in the PR. `.github/workflows/nightly.yml` runs the slow checks every night: new
security advisories, the devices soak test, 10 minutes of idle, and Miri (undefined
behaviour) on the pure-logic tests.

## Versions

Versions look like `0.1.7`: `MAJOR.MINOR` come from `version` in the root `Cargo.toml`,
and `PATCH` is the release number.

**Releasing.** Merging to `main` does not publish anything. Small PRs are merged one at
a time, each tested by CI against the current `main`. A version is published only when
the owner asks for it ("släpp"): run the *Release* workflow on `main` (GitHub → Actions
→ Release → Run workflow, or `gh workflow run release.yml --ref main`). It builds all
platforms and writes combined notes from every PR merged since the last version.
Before releasing, add a short entry for the coming version to `CHANGELOG.md` (the
version's last number is the Release workflow's next run number).

- Stay on `0.x` until **1.0**, which means full KDE Connect-level features (syncing and
  talking between your own computers).
- Bump `MINOR` in `Cargo.toml` (e.g. `0.1.0` → `0.2.0`) when a milestone lands, like a new
  plugin or a big feature. Never change `PATCH` by hand.
- Release tags stay `build-<N>` because installed apps use them to find updates. Don't
  rename them.

## MCP (how agents use the running app's data)

`hubba mcp` starts an MCP server on stdin/stdout. It shares the data folder with the
window. Users connect it with **Settings → Claude → Connect to Claude** (or
`hubba connect-claude`), which edits Claude Desktop's config (merge only, backup first)
and runs `claude mcp add`. By hand, for example Claude Code:

```
claude mcp add --scope user hubba -- /path/to/hubba mcp
```

A tool can hand pictures to the agent: return them under `mcp_images`
(`[{"data": <base64>, "mime_type": "image/png"}]`) and the MCP server sends them as
image content (see `tasks_get_image`).

Tools: the app's own `hubba_search` (all plugins), `hubba_list_plugins`,
`hubba_set_plugin_enabled`, `hubba_get_settings`, `hubba_update_settings`, `hubba_window` (show/hide/quit), plus each
switched-on plugin's tools, e.g. `tasks_list_tasks`, `tasks_resolve_conflict`,
`devices_get_status`, `devices_send_file`, `devices_open_link`. When a plugin is switched on or off the server
sends `notifications/tools/list_changed`. Device tools that need the network are carried
out by the open window (through `outbox.json`); `devices_get_status` reads `status.json`.

To try things without touching real data, set `HUBBA_DATA_DIR=/tmp/hubba-test`.
