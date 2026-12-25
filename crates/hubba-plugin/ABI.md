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
  no network except the hosts the user allowed (see Network), no threads of its own.
- A call that runs too long (an endless loop) or uses too much (see Limits) is stopped.
  The plugin is then restarted fresh on its next use; its saved data is kept.
- `info` and `tools` are asked of a separate copy that sees no saved data, no network and a
  clock that stands still, so the answers depend on the plugin file alone. What the user was
  shown when they said yes to a plugin can't become something else later. A plugin that is
  switched off isn't started at all.

## Limits

Generous for a real plugin; they are there for one that isn't.

| What | Most |
|---|---|
| Plugin file | 32 MB |
| Memory, all its memories together | 256 MB |
| Work per call in the window / per tool call | about 0.5 s / 10 s. What hubba does for the plugin (saving, laying out text) counts too |
| `refresh` over time | a few percent of one processor core; over that it is called less often |
| Holding a file (`store_hold`) | about 0.5 s of work |
| Saved files | 256 files, 16 MB each, 64 MB together |
| The plugin's answer to `hubba_call` / a server's answer to `http_request` | 8 MB / 16 MB |
| Text in one widget / text field | 100 kB (the rest is cut) / 1 MB |
| `name`, `description`, `guide` | 40, 300 and 8000 characters; `name` and `description` are one line. Characters nobody can see are taken out |
| `net` | 32 hosts: a plain name or IP address, no port or `https://`; other letters as `xn--…` |
| `logins` | 8; `name` and `secret` 40 characters, `help` 200 |
| `web` | 8 addresses, each with 16 hosts in `also` |
| `tools` | 100; `description` 2048 characters, `input_schema` 20 kB |
| `actions` | 50; `title` 100 characters, `keywords` 300 |
| Log | 100 lines per call, 2000 characters each |

An `id` can't be, or start with, another plugin's id and `_` (tools are named
`<id>_<tool>`), and a `name` can't be one that is taken, such as "Tasks" or "Settings".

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
| `info` | | `{"id", "name", "icon", "description", "guide", "has_settings", "settings_title"}`. `has_settings`: the plugin draws a section on the Settings page (`settings_ui`). `net`: list of host names it wants to reach (see Network). `logins`: the user's own servers it works with (see Logins). `web`: addresses it shows web pages from (see Web pages). `id`: 1-32 chars `a-z 0-9 _`, starting with a letter, never changes (data folder and tool names use it). Only `id` and `name` are required. |
| `tools` | | `[{"name", "description", "input_schema"}]`, like MCP tools. Exposed to AI agents as `<id>_<name>`. Always the same list: it is asked for once, without saved data (see above). |
| `call_tool` | `name`, `args` (object) | Any JSON. A JSON string is shown to the agent as plain text. Return error `1` for a failed call. |
| `search_items` | | `[{"id", "title", "subtitle", "keywords", "scopes"}]` for hubba's search bar. |
| `open_item` | `id` | The user picked a search result: show it. |
| `actions` | `on_page` (bool) | `[{"id", "title", "keywords"}]`: what the search bar can do in the plugin right now ("Turn off the lamps"). `on_page`: the plugin's page is the one shown. Only what the user can undo: Enter does it at once. |
| `run_action` | `id` | The user picked one of the `actions`: do it. The plugin's page is shown. |
| `go_home` | | Show the start view. |
| `go_to_location` | `location` | Show a place the plugin reported with `set_location` (back/forward buttons). |
| `refresh` | | Called before tool calls and about once a second in the window: reload data that may have changed (see `store_generation`). |
| `switched_off` | | The user switched the plugin off. |
| `ui` | | Draw the plugin's page now with the `ui_*` imports (every frame while it is shown). A plugin that draws nothing gets a page listing its tools. |
| `settings_ui` | | Draw the plugin's section on the Settings page the same way. |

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
| `store_replace` | `(name_ptr, name_len, ptr, len) -> i32` | `store_write` for a file the plugin can't read (see Saving): the old file is kept beside the new one. `0` ok, `-1` also when it couldn't be kept: then nothing was saved. |
| `store_generation` | `(name_ptr, name_len) -> i64` | A number that changes whenever the file changes (also by another process, e.g. hubba's MCP server). Cheap: use it in `refresh` to decide whether to read again. |
| `store_hold` | `(name_ptr, name_len) -> i32` | Take the turn to change `name` (see Saving). `0` ok, `-1` someone else keeps it too long: go on, hubba saves it later. |
| `store_release` | `(name_ptr, name_len)` | Let the others go on. |
| `now_ms` | `() -> i64` | Milliseconds since 1970-01-01 UTC. |
| `random` | `() -> i64` | 64 random bits (for ids). |
| `request_repaint` | `()` | Ask the window to redraw soon. |
| `set_location` | `(ptr, len)` | Where on its page the plugin is now (empty = start view). Every change is a step the user can go back to. |
| `set_nav_status` | `(kind: i32, count: i32)` | The plugin's sidebar entry: 0 normal, 1 active (green, `count` dashes), 2 wants attention. |
| `set_search_revision` | `(revision: i64)` | Changes whenever `search_items` would answer differently. `-1` = unknown (asked again after each `refresh`). |

`set_*` values are kept by hubba, so it never has to call the plugin just to draw the
sidebar.

### Saving

hubba's window and every `hubba mcp` (an AI app starts one each) run the plugin at the same
time, with the same files. A change is "read the file, change it, write all of it back", so
two at once would undo each other. **Always change a file in this order:**

1. `store_hold`. The others now wait before they save it.
2. `store_generation`, and `store_read` if it isn't the number you had.
3. Change the data you have now, and `store_write` it.
4. `store_generation`, to remember the number of what you wrote.
5. `store_release`.

Keep it short, because the window may be waiting. While a plugin holds a file, the call has
at most the work of a call in the window left, and `http_wait` and `ws_wait` stop the plugin.
What is still held when the call ends is let go of. Each `store_hold` needs its own
`store_release`.

If others keep the file for too long (2 s in the window, 5 s in a tool call), hubba keeps
what the plugin wrote and saves it as soon as it can. In a tool call it is dropped instead,
and the AI is told that it wasn't saved, whatever the plugin answered.

`store_hold` and `store_release` came with hubba 0.2.31: an older one can't start a plugin
that uses them. A plugin without them still works, but can lose a change when two save at once.

**A file the plugin can't read** (saved by an older version of it, with another shape) must
not be written over. Go on with empty data, and save with `store_replace` the first time: the
old file becomes `<name>.broken-<unix time>`, so nothing in it is lost. After 20 such files (or 64 MB)
it goes to the old versions in `.history/` instead. Whatever the plugin does, hubba also puts
each file there just before a new build of the plugin saves it for the first time.

`store_replace` came with hubba 0.2.34: an older one can't start a plugin that uses it.

## Network (`http_*` and `ws_*` imports)

A plugin can only reach the hosts in its `info.net`, and each only after the user allowed
it. hubba asks on the plugin's page in the window ("<name> wants to reach <host>",
Allow / Don't allow), once per declared host, and the user can change the answer later
under Settings (a switch per host in the plugin's section). For a plugin installed from
GitHub, all of them are shown before it is installed and Install allows them; an update that
declares more asks about those first. The answers live in
`<data>/my-plugins/permissions.json`, outside the plugin's folder. Requests run in the
background and never block the window.

`http://` to another computer isn't encrypted, so it is a question of its own, with a
warning: a request answers `"permission": "ask"` until the user allowed that too, also when
the host itself is already allowed. Use `https://` where the server has it. Redirects are
followed (at most 10) only to hosts the user allowed; a redirect to anywhere else is an
`error`. Headers other than `Accept`, `Accept-Language` and `Content-Type` are not sent on
to another host. `Host` and the headers about the connection itself are hubba's to write.

An internet name that leads to a device on the home network (or this computer) is refused
over `http://`: use the device's address or its local name (`nas.local`), or `https://`.

| Import | Signature | Meaning |
|---|---|---|
| `http_request` | `(ptr, len) -> i64` | Start a request: JSON `{"method": "GET", "url", "headers": {..}, "body": "text", "timeout_ms": 30000}` (`method`, `headers`, `body`, `timeout_ms` optional; methods GET, HEAD, DELETE, POST, PUT, PATCH, and GET and HEAD send no body; `http`/`https` only). Returns a handle. |
| `http_poll` | `(handle: i64) -> i32` | `-1` = not done yet, else the length of the answer (then `result_read`): `{"status", "headers", "body"}` (any status, body as text, at most 16 MB) or `{"error": "...", "permission": "ask" \| "refused"}`. Each answer is given once. |
| `http_wait` | `(handle: i64, timeout_ms: i64) -> i32` | Like `http_poll`, but waits up to `timeout_ms`. Only a tool call can wait, 120 s in all; in the window it never waits. |

### Logins: the user's own servers

For a server whose address only the user knows, or that wants a key (Home Assistant, say).
hubba asks for both in its own window and keeps them; the plugin never sees the key. **Never
ask for a key or password on the plugin's own page.** Declared in `info`:

```json
"logins": [{
  "key": "home",
  "name": "Home Assistant",
  "address": "http://homeassistant.local:8123",
  "secret": "Long-lived access token",
  "help": "In Home Assistant: your profile, Security, Long-lived access tokens.",
  "header": "Authorization: Bearer {secret}",
  "first_message": "{\"type\": \"auth\", \"access_token\": \"{secret}\"}"
}]
```

- `key`: the plugin's name for it, written like an `id`. `name`, `secret` (what the server
  calls its key) and `help` are shown to the user; `address` is only a suggestion. One at
  home (`homeassistant.local`, `192.168.1.5`) is filled in for the user, one on the internet
  is only shown as an example.
- `header` is sent with every request. `first_message` is what hubba says first on every
  `ws_*` connection. `{secret}` stands once in each: that is where the key goes, and only
  there. One of the two is enough. The header must be one that is meant for a key
  (`Authorization`, `X-Api-Key`, `Private-Token`…).
- With no `secret`, `header` and `first_message`, only the address is asked for.

The plugin then uses `login:<key>/<path>` as the `url`, for `http_request`
(`login:home/api/states`) and `ws_open` (`login:home/api/websocket`) alike. Its host doesn't
have to be in `net`: giving the address was the user's yes. Until the user has logged in, the
answer is an `error` with `"permission": "ask"`, and hubba shows a "Log in" card above the
plugin's page. When they change the login or take it back, its connections are closed and the
plugin is started again, so it holds on to nothing from the old server.

The key goes to that server only (scheme, name and port), not to where it redirects, and is
replaced by `•••` where the server repeats it. What hubba can't stop: with the key in place,
the plugin can do on that server whatever the key allows. Advise users to make a key that
allows no more than the plugin needs. A key that belongs in the address (`?api_key=`) isn't
supported.

This came with hubba 0.2.29; an older one answers such a `url` with an `error`.

### Connections that stay open (`ws_*` imports)

For hearing at once when something happens (WebSocket), instead of asking again and again.
The same hosts, questions and rules as above: `ws://` counts as `http://`, `wss://` as
`https://`. Redirects aren't followed. A connection closes when the plugin closes it, stops,
is switched off, or the user takes back their yes. hubba answers pings itself.
These imports came with hubba 0.2.28: an older one can't start a plugin that uses them.

At most 4 are open at once, a message is at most 8 MB, and 8 MB (or 4096 messages) wait for
the plugin; after that the other side has to wait. While the plugin's page is shown, hubba
draws it again when a message comes (at most 20 times a second); otherwise the next
`refresh` picks them up.

| Import | Signature | Meaning |
|---|---|---|
| `ws_open` | `(ptr, len) -> i64` | Open a connection: JSON `{"url": "wss://…", "headers": {..}}` (`headers` optional; `Sec-WebSocket-Protocol` is the only `Sec-WebSocket-*` one allowed). Returns a handle. |
| `ws_send` | `(handle: i64, ptr, len) -> i32` | Send text (also before it is connected: it goes out then). `0` = taken, `-1` = closed, or too much is waiting to be sent already. |
| `ws_poll` | `(handle: i64) -> i32` | The length of the next message (then `result_read`), or `-1` = nothing new, `-2` = still connecting, `-3` = closed and nothing left. Only text: other messages are left out. |
| `ws_wait` | `(handle: i64, timeout_ms: i64) -> i32` | Like `ws_poll`, but waits up to `timeout_ms` for something, under the same rules as `http_wait`. |
| `ws_closed` | `(handle: i64) -> i32` | After `-3`: the length of `{"error": "...", "permission": "ask" \| "refused"}`, given once. `-1` = not closed. |
| `ws_close` | `(handle: i64)` | Close it. What was sent before goes out first. |

## Web pages (`ui_web`)

A plugin can show a finished web page inside its own page: a real browser view, with scripts,
live connections and signing in. The addresses are declared in `info`:

```json
"web": [{"address": "https://status.example.com", "also": ["cdn.example.net"]},
        {"address": "login:media"}]
```

- `address`: `http(s)://`, host and port; a path is left out. Or `login:<key>`: the address the
  user gave for that login. Only the address: the key never goes to the page.
- `also`: other hosts its pages may load things from. Each name covers its subdomains, as does
  the host in `address`; ports don't matter. A name needs a dot in it.

| Import | Signature | Meaning |
|---|---|---|
| `ui_web` | `(url_ptr, url_len, height: f32)` | The page at `url`: an `http(s)` address, or `login:<key>/<path>`. As wide as there is room and `height` points high (240-4000), or with `0` down to the end of the plugin's page. Call it on every frame it should be seen. Only during `ui`, and only the first one in a frame is shown. |

hubba asks the user once per address, on the plugin's page or before a plugin from GitHub is
installed, and again when an update wants more hosts in `also`. Until then, and when something is
wrong, hubba shows what is the matter in its place. **Nothing comes back**: not what is on the page,
not what is pressed, not whether it opened.

What the page can do is up to hubba, not the plugin:

- It can go anywhere on its own address (scheme, host and port), and nowhere else; frames in it
  neither. A link out of it that the user presses is offered to them for their browser.
- Requests of any kind to a host that isn't its own or in `also` are stopped before they are sent.
- No camera, microphone, location, notifications, downloads or new windows.
- Its cookies are kept per plugin and address in `<data>/my-plugins/.web/`, where no plugin can
  read them. The user can delete them in Settings, and they go with the plugin.
- It is closed when it hasn't been seen for five minutes.

Two things to know when you say yes to one: the plugin chooses which page at that address is
opened, also when you are signed in there; and what it puts in the `url` is read by that server.

This came with hubba 0.2.32: an older one can't start a plugin that uses `ui_web`.

## Drawing (`ui_*` imports, only during `ui` / `settings_ui`)

Immediate mode: the plugin draws its whole page on every frame from its own data, and a
widget's return value says what the user just did. Widgets use hubba's colours (dark and
light). Strings are `(ptr, len)`; "last widget" means the one added just before.

| Import | Signature | Meaning |
|---|---|---|
| `ui_text` | `(ptr, len, style: i32)` | Wrapping text. Style bits: 1 strong, 2 muted, 4 small, 8 monospace, 16 heading, 32 warning, 64 accent, 128 success. |
| `ui_section` | `(ptr, len)` | Small uppercase grey heading. |
| `ui_button` | `(ptr, len, style: i32) -> i32` | `1` on the frame it was clicked. Style: 0 normal, 1 primary (accent), 2 quiet text, 3 link, 4 danger, 5 remove "✕" (text may be empty). |
| `ui_hyperlink` | `(text_ptr, text_len, url_ptr, url_len)` | A link that opens an `http(s)` URL in the browser when clicked. |
| `ui_toggle` | `(ptr, len, on: i32) -> i32` | On/off switch with a label; returns the state after this frame. |
| `ui_checkbox` | `(ptr, len, on: i32) -> i32` | Same, as a checkbox. |
| `ui_text_input` | `(hint_ptr, hint_len, value_ptr, value_len, flags: i32) -> i32` | Text field showing `value`. `-1` = unchanged, else the length of the new text (then `result_read`). Flags: 1 multiline, 2 password. |
| `ui_slider` | `(ptr, len, value: f64, min: f64, max: f64, step: f64) -> f64` | The value after this frame. `step` 0 = any value. A value outside the range comes back as it is until the user moves the slider. |
| `ui_progress` | `(fraction: f32, ptr, len)` | Progress bar (0.0-1.0) with optional text. |
| `ui_chip` | `(ptr, len, rgb: i32, flags: i32) -> i32` | Small rounded label. `rgb` `0xRRGGBB` or `-1` = default. Flags: 1 clickable (then returns `1` when clicked). |
| `ui_separator` | `()` | Thin line. |
| `ui_space` | `(points: f32)` | Empty space (at most 400). |
| `ui_tooltip` | `(ptr, len)` | Hover text for the last widget. |
| `ui_last` | `(what: i32) -> i32` | About the last widget: 0 hovered, 1 clicked, 2 changed, 3 has focus, 4 lost focus, 5 Enter pressed in it. |
| `ui_available_width` | `() -> f32` | Width left in the current container. |
| `ui_begin` | `(kind: i32, width: f32)` | Open a container; everything until the matching `ui_end` goes inside. Kind: 0 row (side by side, wraps), 1 card, 2 selected card (accent border), 3 disabled (greyed out, not clickable), 4 column. `width` > 0 fixes the width (cards: a tile), 0 = as wide as there is room. At most 64 deep. |
| `ui_end` | `()` | Close the last container. Containers left open at the end of a frame are closed by hubba. |

