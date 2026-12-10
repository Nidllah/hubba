# hubba plugin ABI, version 1

This is the contract between hubba and a plugin file. It is written so that any
language that compiles to WebAssembly can implement it. **Rust plugins don't need to
read this:** the `hubba-plugin` crate does all of it for you.

A plugin is one WebAssembly module (`<name>.wasm`, target `wasm32-unknown-unknown`) in
the `my-plugins` folder of hubba's data folder (`hubba where` prints it). hubba updates
never touch that folder, and hubba keeps every ABI version it ever shipped working, so
a plugin keeps running after updates.

## Rules that never change

- All text is UTF-8. All structured data is JSON.
- Pointers and lengths are `i32` (32-bit wasm memory).
- Data only moves **on the plugin's initiative**: the plugin copies bytes from hubba into
  its own memory (`input_read`, `result_read`) and hands bytes to hubba (`output_write`).
  hubba never allocates inside the plugin.
- The plugin runs in a sandbox. It can only do what the functions below allow: no files,
  no network, no clock, no threads of its own.
- A call that runs too long (an endless loop) or uses more than 256 MB of memory is
  stopped. The plugin is then restarted fresh on its next use; its saved data is kept.

## What the plugin exports

| Export | Signature | Meaning |
|---|---|---|
| `memory` | memory | The plugin's linear memory. |
| `hubba_api_version` | `() -> i32` | The ABI version the plugin was written for. Return `1`. |
| `hubba_call` | `(input_len: i32) -> i32` | One request from hubba. Read the request (JSON, `input_len` bytes) with `input_read`, answer with `output_write`. Return `0` = ok (output is the JSON result, empty = `null`), `1` = error (output is a plain-text message). |

### Requests (`hubba_call`)

Every request is a JSON object with a `method`. Answer unknown methods with ok and empty
output: new methods are only ever added, and an empty answer means "the default".

| `method` | Extra fields | Answer |
|---|---|---|
| `info` | | `{"id", "name", "icon", "description", "guide", "has_settings", "settings_title"}`. `id`: 1-32 chars `a-z 0-9 _`, starting with a letter, never changes (data folder and tool names use it). Only `id` and `name` are required. |
| `tools` | | `[{"name", "description", "input_schema"}]`, like MCP tools. Exposed to AI agents as `<id>_<name>`. |
| `call_tool` | `name`, `args` (object) | Any JSON. A JSON string is shown to the agent as plain text. Return error `1` for a failed call. |
| `search_items` | | `[{"id", "title", "subtitle", "keywords", "scopes"}]` for hubba's search bar. |
| `open_item` | `id` | The user picked a search result: show it. |
| `go_home` | | Show the start view. |
| `go_to_location` | `location` | Show a place the plugin reported with `set_location` (back/forward buttons). |
| `refresh` | | Called before tool calls and about once a second in the window: reload data that may have changed (see `store_generation`). |
| `switched_off` | | The user switched the plugin off. |

## What hubba provides (imports from module `hubba`)

| Import | Signature | Meaning |
|---|---|---|
| `input_read` | `(ptr: i32)` | Copy the current request (`input_len` bytes) to `ptr`. |
| `output_write` | `(ptr: i32, len: i32)` | Set the answer to the current request. |
| `result_read` | `(ptr: i32)` | Copy the bytes the last import that returned a length produced. |
| `log` | `(level: i32, ptr: i32, len: i32)` | Write a line to hubba's log. Level 0 error, 1 warning, 2 info. |
| `panic` | `(ptr: i32, len: i32)` | Say why the plugin is about to crash (shown to the user). |
| `store_read` | `(name_ptr, name_len) -> i32` | Read the JSON file `name` (e.g. `settings.json`: `A-Z a-z 0-9 _ -`, ends in `.json`) from the plugin's data folder. Returns its length (then `result_read`), or `-1` if it doesn't exist yet. |
| `store_write` | `(name_ptr, name_len, ptr, len) -> i32` | Save JSON to `name` (atomically, with history). `0` ok, `-1` bad name or not JSON. |
| `store_generation` | `(name_ptr, name_len) -> i64` | A number that changes whenever the file changes (also by another process, e.g. hubba's MCP server). Cheap: use it in `refresh` to decide whether to read again. |
| `now_ms` | `() -> i64` | Milliseconds since 1970-01-01 UTC. |
| `random` | `() -> i64` | 64 random bits (for ids). |
| `request_repaint` | `()` | Ask the window to redraw soon. |
| `set_location` | `(ptr, len)` | Where on its page the plugin is now (empty = start view). Every change is a step the user can go back to. |
| `set_nav_status` | `(kind: i32, count: i32)` | The plugin's sidebar entry: 0 normal, 1 active (green, `count` dashes), 2 wants attention. |
| `set_search_revision` | `(revision: i64)` | Changes whenever `search_items` would answer differently. `-1` = unknown (asked again after each `refresh`). |

`set_*` values are kept by hubba, so it never has to call the plugin just to draw the
sidebar.
