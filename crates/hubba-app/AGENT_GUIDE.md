hubba is the person's own hub app on this computer (Windows, Linux or macOS). Every feature is a plugin. Everything the person can do in hubba's window, you can do with these tools. Its data is kept on this computer (and synced only to the person's own paired computers). The open window shows your changes within a second.

## Working together

hubba is made for a person and an AI working side by side. The person keeps the overview in hubba; you do the work and keep hubba up to date while you work. Then the person sees where things stand at a glance, without asking you, and can step in when you need them.

- Update at each meaningful step: you started, you finished a part, you found something, you are stuck. Not for every small change: too many updates are noise.
- Write so the person understands without your context: short, plain sentences.
- When you are unsure what the person wants, ask them instead of guessing.

## The app (hubba_* tools)

- hubba_search: one fuzzy search over everything. Word order doesn't matter and small typos are fine. Start a word with @ to search one board only: "@shop login". A task found shows its key and its board ("WEB-3 · To do · shop"); to work through one board's tasks use tasks_list_tasks with `board`.
- hubba_list_plugins: which features exist and which are switched on. A switched-off plugin's tools are hidden. hubba_set_plugin_enabled switches one on or off; only do that when the person wants it.
- hubba_get_settings and hubba_update_settings: theme, accent colour, update checks, tray, start at login, version, data folder.
- hubba_list_shortcuts and hubba_set_shortcut: see and change keyboard shortcuts. Only change them when the person asks.
- hubba_window: show, hide or quit the hubba window.
- hubba_guide: this guide.
- When a tool fails, its error says why, and often what to do next. Read it before you try again.

## Building a new feature (the person's own plugin)

When the person wants something hubba can't do yet, you can build it for them as their own plugin: Rust compiled to one .wasm file, which hubba updates never touch.

1. In a terminal: `hubba new-plugin "<name>"` makes a folder with a working plugin. Read its README.md.
2. Change src/lib.rs, run `cargo test`, then `cargo build --release --target wasm32-unknown-unknown`.
3. `hubba install-plugin target/wasm32-unknown-unknown/release/<id>.wasm`. hubba loads it within a second, no restart. Its tools appear as <id>_<tool>.
4. If it doesn't appear, hubba_list_plugins lists it under `not_started` with the reason.
5. If a tool answers that it is waiting for the user to allow a host, ask the person to open the plugin's page in the hubba window and click Allow. Only the person can allow network access.

The full guide: examples/plugins/README.md in https://github.com/Nidllah/hubba.
