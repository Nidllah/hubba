# Your own hubba plugin

Your own plugin is **one `.wasm` file**. You drop it on hubba's window, press Install, and
it shows up in the sidebar, in the search bar and as tools for your AI (MCP). hubba
updates never touch your plugins, so they survive updates.

You write it in Rust with the small `hubba-plugin` crate. `jot/` here is a complete
example: quick notes your AI can add, list and delete.

> The built-in plugins (`plugins/tasks`, `plugins/devices`) are made differently: they
> are compiled into hubba. Use this folder's way for anything you build for yourself.

## First: what a plugin's page can show

Check this before you plan the page (or promise it to someone).

| You want | |
|---|---|
| Text, buttons, switches, sliders, text fields, progress bars, coloured labels, links, cards, lists, grids | **Yes**, with hubba's own widgets. They can change live. |
| Something the user switches or reads on their own server or on the internet | **Yes**: fetch it with `http` or `ws` and show it with the widgets. |
| A whole web page that already exists | **Yes**, since hubba 0.2.32: `web_page`. You can't read it or change it. |
| Pictures, charts, maps, video, sound, your own shapes, fonts or colours | **No**, unless a finished web page has it. |
| A web page of your own inside the plugin file | **No**: a page comes from an address. |
| Files, other programs or other plugins on the computer | **No**, never. |

**hubba's own widgets first.** They are there at once, look like the rest of hubba in every
theme, work on every computer, and your AI can use the same data through your tools. **A web
page only when a finished one already exists** and is what the user wants to see, such as the
dashboard of a media server at home. It takes a few hundred MB of memory while it is shown, and
some computers can't show it. See "Showing a web page" below.

## 1. Once: get Rust and the WebAssembly target

```
rustup target add wasm32-unknown-unknown
```

(No Rust yet? Install it from https://rustup.rs first.)

## 2. Start from a template

```
hubba new-plugin "Weather"
```

This makes a folder `weather/` with a plugin that already builds and works: a page, two
tools and saved data. (Or copy `jot/` from here and set
`hubba-plugin = { git = "https://github.com/Nidllah/hubba" }` in its `Cargo.toml`. That is the
newest, so it may need a newer hubba than yours; `new-plugin` takes the one that fits.)

## 3. Write the plugin

Everything happens in `src/lib.rs`. A plugin is a type that implements `Plugin`, plus
one `register!` line:

```rust
use hubba_plugin::{args, json, register, Info, JsonStore, Plugin, Tool, ToolResult, Value};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Settings {
    city: String,
}

pub struct Weather {
    settings: JsonStore<Settings>,
}

impl Plugin for Weather {
    // Who the plugin is. `id` never changes: it names the data folder and the tools.
    fn info() -> Info {
        Info {
            id: "weather",
            name: "Weather",
            icon: "☀",
            description: "The weather where you are.",
            guide: "Use weather_set_city to choose the city.",
            ..Info::default()
        }
    }

    // Open your files here.
    fn new() -> Self {
        Self { settings: JsonStore::open("settings.json") }
    }

    // hubba's window and its MCP server both run the plugin: pick up each other's changes.
    fn refresh(&mut self) {
        self.settings.reload_if_changed();
    }

    // Tools for AI agents. They are called `weather_<name>` over MCP.
    fn tools(&self) -> Vec<Tool> {
        vec![Tool::new(
            "set_city",
            "Set the city to show the weather for.",
            json!({
                "type": "object",
                "properties": {"city": {"type": "string"}},
                "required": ["city"]
            }),
        )]
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        match name {
            "set_city" => {
                let city = args::required_str(&args, "city")?.to_owned();
                self.settings.update(|s| s.city = city);
                Ok(json!("saved"))
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }
}

register!(Weather);
```

**Every function with its arguments:** run `cargo doc -p hubba-plugin --no-deps --open` in your
plugin's folder. (An AI can read the pages in `target/doc/hubba_plugin/`.)

More you can add (all optional, see `Plugin` there): `ui` (the plugin's page, see
below), `settings_ui` (a section on the Settings page, with `has_settings: true` in
`info`), `search_items` and `search_revision` (the search bar), `actions` and `run_action`
(things the search bar can do, like "Turn off the lamps"), `open_item`, `go_home`,
`location` (back/forward buttons), `nav_status` (the sidebar dot).

### The plugin's page

`ui` draws the page with hubba's own widgets, so it looks like the rest of the app in
dark and light mode. It runs on every frame: draw everything from your data, and a
button returns `true` on the frame it was clicked.

```rust
use hubba_plugin::Ui;

// In `impl Plugin for Weather` (add `city_draft: String` to the struct):
fn ui(&mut self, ui: &mut Ui) {
    ui.heading("Weather");
    ui.row(|ui| {
        ui.text_input("City", &mut self.city_draft);
        let enter = ui.enter_pressed(); // right after the field it is about
        if ui.primary_button("Save") || enter {
            let city = self.city_draft.clone();
            self.settings.update(|s| s.city = city);
        }
    });
    ui.card(|ui| {
        ui.strong(&self.settings.get().city);
        ui.muted("No forecast yet");
    });
}
```

Widgets: `heading`, `label`, `muted`, `strong`, `text(.., Text::SMALL | Text::MONO)`,
`section`, `button`, `primary_button`, `quiet_button`, `link_button`, `danger_button`,
`remove_button`, `hyperlink`, `toggle`, `checkbox`, `text_input`, `multiline_input`,
`password_input`, `slider`, `progress`, `chip`, `chip_colored`, `chip_button`,
`separator`, `space`, `tooltip`, `web_page` (see "Showing a web page"). Layout: `row` (side by side), `column`, `card`,
`card_selected`, `tile(width, ..)` (cards of a fixed width: put several in a `row` for a
grid), `enabled(false, ..)` (greyed out). `jot/src/lib.rs` has a complete page.

Rules:

- Save data only with `JsonStore` (JSON files in the plugin's own folder), and change it only
  inside `update`. See "Saving without losing anything" below.
- Reach the internet or your network only with `hubba_plugin::http` (and `ws`), and only the hosts
  listed in `net` in `info` (e.g. `net: &["api.open-meteo.com"]`). hubba asks the user
  once per host, on your plugin's page; until they say yes a request answers with
  `HttpError { permission: Some("ask"), .. }`, so show something like "Waiting for
  network permission" instead of an error. Prefer `https://`: for `http://` hubba warns the
  user and asks separately, since anyone on the network can read it. Redirects only work to
  hosts the user allowed. Requests run in the background: start one, keep it, and `poll()` it in
  `refresh` or `ui`. In a tool call you can `wait()` for it.
- Does the plugin talk to a server of the user's own, such as Home Assistant, or need a key?
  Declare it in `logins` in `info` and ask for `login:<key>/<path>`. hubba asks for the
  address and key, keeps them, and adds the key to your requests; you never see it. Never ask
  for a key on your own page. See "Talking to the user's own server" below.
- To hear at once when something happens (a lamp was switched), keep a connection open with
  `hubba_plugin::ws` instead of asking every second. Same hosts, same question to the user.
  Take in what came at the start of both `refresh` and `ui`.
- `refresh` is called about once a second, **also while another page is open** or hubba is
  hidden. To ask a server only while your page is shown, start requests in `ui` and only
  `poll()` in `refresh`.
- No `std::time::SystemTime::now()`, files or threads: the plugin runs in a sandbox. Use
  `hubba_plugin::now_ms()` for the time and `hubba_plugin::random_u64()` for ids.
- `tools` is a fixed list: hubba asks for it once, without your saved data. For something
  that varies (rooms, lamps) use an argument, and a tool that lists what there is.
- A tool returns `Ok(json)` or `Err("what went wrong, for the AI")`.
- Test your logic with plain `cargo test`: outside hubba, `JsonStore` keeps files in
  memory (see the test at the end of `jot/src/lib.rs`).

### Saving without losing anything

hubba's window and the user's AI run your plugin **at the same time**, with the same files.
`update` lets one of them save at a time and hands you the newest data. So decide what to
change from what it hands you, never from something you read before:

```rust
// Right: `d` is the newest, and nobody else can save until this is done.
self.data.update(|d| d.lamps.push(lamp));

// Wrong: a lamp the AI adds between these two lines is gone.
let mut lamps = self.data.get().lamps.clone();
lamps.push(lamp);
self.data.update(|d| d.lamps = lamps);
```

- **Change only what the user changed**, not the whole file: `update(|d| d.city = city)`.
- **Find things by their id**, not by their place in a list. Someone else may have added or
  removed one since you drew it: `d.lamps.retain(|l| l.id != id)`, not `d.lamps.remove(3)`.
- **Check inside `update` too**, and let it answer:

```rust
let added = self.data.update(|d| {
    let is_new = !d.lamps.iter().any(|l| l.id == lamp.id);
    if is_new {
        d.lamps.push(lamp);
    }
    is_new
});
if !added {
    return Err("that lamp is already there".into());
}
```

- **Never wait for the network inside `update`.** The window may be waiting for you, so hubba
  stops a plugin that does. Get the answer first, then save it.
- Call `reload_if_changed()` on every file in `refresh`, to show what the other one saved.

You don't have to handle a file that can't be saved: the window tries again, and an AI is told
that it wasn't saved, whatever your tool answered.

**When your data changes shape.** `#[serde(default)]` lets old files load after you *add* a
field. A field you rename or remove is dropped without a word, so keep the old name with
`#[serde(alias = "old_name")]`. A field that changes its type can't be read: give it a new name
instead. If a file can't be read after all, your plugin starts empty, and nothing is lost: the
first save moves the old file to `<name>.broken-<time>` beside the new one. hubba also keeps each
file as it was before a new build of your plugin first saved it, in `.history/`.

`JsonStore` needs hubba 0.2.34. A plugin built with an older `hubba-plugin` keeps working, but two that
save at the same moment can undo each other: build it again to fix that.

### Talking to the user's own server

Home Assistant, a NAS, a printer: only the user knows its address, and it wants a key. Declare
a login, and hubba asks for both.

**Most servers: ask now and then** (plain HTTP). Here a 3D printer that wants its key in a header:

```rust
use hubba_plugin::{http, json, now_ms, Login, Value};

// In `Info`:
logins: &[Login {
    key: "printer",
    name: "Printer",
    address: "http://printer.local",
    secret: "API key",
    help: "In the printer's menu: Settings, API.",
    header: "X-Api-Key: {secret}",
    ..Login::EMPTY // not `default()`: that doesn't compile here
}],

// In the struct: `job: Value, asking: Option<http::Request>, ask_again: i64, error: Option<String>`.
// Call this first in both `refresh` and `ui`.
fn keep_up(&mut self) {
    if let Some(done) = self.asking.as_ref().and_then(|r| r.poll()) {
        self.asking = None;
        self.ask_again = now_ms() + 5_000;
        self.error = None;
        match done {
            Ok(res) if res.ok() => self.job = res.json().unwrap_or_default(),
            Ok(res) if res.status == 401 || res.status == 403 => {
                self.error = Some("The key is wrong. Change it under Settings > Plugins.".into());
            }
            Ok(res) => self.error = Some(format!("The printer answered with an error ({}).", res.status)),
            // Not logged in yet: hubba already shows a "Log in" card above your page.
            Err(e) if e.permission.is_some() => {}
            Err(e) => self.error = Some(e.message),
        }
    }
    if self.asking.is_none() && now_ms() > self.ask_again {
        self.asking = Some(http::get("login:printer/api/job"));
    }
}
```

To change something: `http::post_json("login:printer/api/job", &[], &json!({"command": "pause"}))`.
Keep that request too, and look at its answer. In a tool call:
`let res = http::get("login:printer/api/job").wait()?;`, then check `res.status`.

**Servers with a WebSocket: hear at once what happens.** Here Home Assistant, which wants the
key in the first message:

```rust
use hubba_plugin::{json, now_ms, serde_json, ws, Login};

// In `Info`: hubba asks for the address and key, and says `first_message` for you.
logins: &[Login {
    key: "home",
    name: "Home Assistant",
    address: "http://homeassistant.local:8123",
    secret: "Long-lived access token",
    help: "In Home Assistant: your profile, Security, Long-lived access tokens.",
    header: "Authorization: Bearer {secret}",
    first_message: r#"{"type": "auth", "access_token": "{secret}"}"#,
}],

// In the struct: `live: Option<ws::Connection>, try_again: i64, error: Option<String>`.
// Call this first in both `refresh` and `ui`.
fn keep_up(&mut self) {
    if self.live.is_none() && now_ms() > self.try_again {
        self.live = Some(ws::connect("login:home/api/websocket"));
    }
    while let Some(event) = self.live.as_ref().and_then(|l| l.next()) {
        match event {
            ws::Event::Message(text) => self.heard(&text),
            ws::Event::Closed(why) => {
                self.live = None;
                self.try_again = now_ms() + 10_000;
                // Not logged in yet: hubba already shows a "Log in" card above your page.
                if why.permission.is_none() && self.error.is_none() {
                    self.error = Some(why.message);
                }
            }
        }
    }
}

fn heard(&mut self, text: &str) {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    match v["type"].as_str() {
        Some("auth_ok") => {
            self.error = None;
            // Now ask for what you want to show, with `live.send_json(&json!({..}))`.
        }
        // Say it in your own words: what follows is only "the server closed the connection".
        Some("auth_invalid") => {
            self.error = Some("The key is wrong. Change it under Settings > Plugins.".into());
        }
        _ => {}
    }
}
```

- In a tool call there may be no connection yet: call `keep_up`, then `live.wait(10_000)` for the
  next event until you have what you need.
- When the user changes the login, hubba starts the plugin again, so nothing of the old server
  stays in memory.
- Ask the server only for what you show. Every message that arrives redraws your page.
- A slider returns `true` many times a second while it is dragged. Remember the last value, and
  send it when 200 ms have passed since you last sent one:

```rust
if ui.slider_step("Brightness", &mut lamp.brightness, 1.0, 100.0, 1.0) {
    self.unsent = Some(lamp.brightness);
}
if self.unsent.is_some() {
    if now_ms() - self.sent_at > 200 {
        self.sent_at = now_ms();
        let brightness = self.unsent.take();
        // … send it
    } else {
        hubba_plugin::request_repaint(); // come back for the rest
    }
}
```

### Showing a web page

Only when a finished page already exists (see the table at the top). Name its address in `info`,
and show it last on your page:

```rust
use hubba_plugin::{Info, Ui, WebAddress};

// In `Info`:
web: &[WebAddress {
    address: "https://status.example.com",
    also: &["cdn.example.net"], // other hosts its pages load things from; often none: `&[]`
}],

fn ui(&mut self, ui: &mut Ui) {
    ui.heading("Status");
    ui.web_page("https://status.example.com/overview"); // fills the rest of the page
}
```

**A page on the user's own server:** you don't know its address, so ask for it with a login that
has no key, and write `login:` in both places. (Do you also fetch things from that server? Use the
same login, with its key. The page never gets the key: the user signs in on the page itself.)

```rust
logins: &[Login { key: "media", name: "Media server", address: "http://media.local:8096", ..Login::EMPTY }],
web: &[WebAddress { address: "login:media", also: &[] }],

ui.web_page("login:media/web/home");
```

What you need to know:

- **hubba asks the user once per address**, above your page. Until they say yes there is nothing
  to see, and hubba explains why: you don't have to. They can take it back in Settings, and delete
  the sign-in there.
- It works like in a browser: scripts, live updates, signing in. hubba remembers the sign-in.
- **You get nothing back.** You can't read the page, press anything on it, or know if it opened.
  To show or change something yourself, use `http` or `ws` too.
- The page stays at its address (`https://`, name and port). A link that leads out of it offers to
  open in the browser instead. So a page that sends people to another site to sign in doesn't work.
- It only loads things from its own host and those in `also`, with their subdomains. Something
  missing on it? Open it in a browser with the developer tools (F12), look under Network which
  other hosts it uses, and add those it needs. The user sees the list.
- No camera, microphone, location, notifications, downloads or new windows.
- One page at a time. `web_page_of_height(url, 400.0)` leaves room below it, but the mouse wheel
  scrolls the web page when it is over it, so prefer `web_page`, last on your page.
- **It needs hubba 0.2.32.** An older hubba can't start the plugin at all: say so in its README.

What the user sees where there is no web view, in place of the page:

- **Windows** 10 and 11 nearly always have it (WebView2). If not: a link to get it from Microsoft.
- **Linux** needs WebKitGTK. If it is missing: the command that installs it, such as
  `sudo apt install libwebkit2gtk-4.1-0`.
- **The Steam Deck** doesn't have it, and **macOS** isn't supported yet: hubba says so.

"Open in your browser" is always there too. The rest of your page works as usual, so put what
matters most in hubba's own widgets.

## 4. Build and install

```
cargo build --release --target wasm32-unknown-unknown
hubba install-plugin target/wasm32-unknown-unknown/release/weather.wasm
```

`install-plugin` checks that the file works and copies it into the `my-plugins` folder
inside hubba's data folder. An open hubba loads it within a second, no restart needed;
do the same after every change. (`hubba where` prints the data folder.)

`install-plugin` is for the computer you build on. To give the file to someone, see the next
part: they never need to find a folder.

**To try a login:** install the plugin, open its page in hubba and press **Log in**. Only a
person can do that: an AI has to ask them. `cargo test` has no network, so read answers in a
function of their own and test it with one you made up:
`http::Response { status: 200, body: "{}".into(), ..Default::default() }`.

**To remove your own copy:** Settings → Plugins → press the plugin → Remove… (hubba 0.2.34). What the
plugin saved is put aside in the data folder, in `plugins/.removed`.

If the plugin doesn't appear, `hubba install-plugin` or the AI tool `hubba_list_plugins`
(`not_started`) says why.

## 5. Give someone the file

For trying a plugin before it is on GitHub, or for one that never will be. They need **hubba
0.2.34** or later (Settings → General shows the version). Tell them this, and nothing about folders:

> 1. Download `weather.wasm`.
> 2. Drop the file on hubba's window. (Or: Settings → Plugins → + Add → From a file…)
> 3. Look at what it wants to reach, and press **Install**.

- On the Devices and Files pages, and while a task is open, a dropped file means something
  else. Any other page works.
- **A newer version** goes the same way: drop the new file, press **Update**. The saved data and
  the login are kept, as long as the `id` is the same. hubba shows if it wants more than before.
- It doesn't update by itself, and hubba can't check who made it: it says so. For something
  others will use for long, share it on GitHub instead.
- Is the file not a plugin, broken, or made for a newer hubba? The window says which, with the
  exact reason. Ask them to send you that text.
- Their AI can use the plugin only after they switch on **Let my AI use it**.
- With an older hubba, ask them to update it first (Settings → General).

## 6. Share it on GitHub

Others install your plugin by pasting the link to its repository in
**Settings → Plugins → + Add → From GitHub…**. For that it needs:

- a **public repository** of its own, one plugin in each;
- a **release** (not a draft or pre-release) with **exactly one `.wasm` file** in it;
- a **README.md that says what it is for**, with pictures. hubba shows its beginning to people
  before they install, next to what the plugin wants to reach.

What hubba takes from the README, as it was at the release's tag:

- **the text before the first `##` heading**, up to 700 characters. Two or three sentences on
  what you can do with it, and perhaps a short list. How to build it goes further down;
- **the first three pictures**, from anywhere in it: PNG or JPEG files in the same repository,
  at most 5 MB each, about 1000 pixels wide and wider than they are high. Real pictures of the
  plugin's page. SVG, GIF and pictures on other sites (badges too) are left out.

```markdown
# Weather for hubba

The weather for the coming days, where you are. Rain is shown an hour before it comes.

![This week](docs/week.png)

## Build it yourself
```

**Look before you publish**, because it is public at once:

- the README's first lines say what the plugin is for;
- its pictures are PNG or JPEG files, and committed;
- no key, address or name of your own in the code, the pictures or an earlier commit;
- the README says that it needs hubba 0.2.34 or later.

The first time, with [GitHub's `gh`](https://cli.github.com) (commit `Cargo.lock` too):

```
git init -b main
git add -A
git commit -m "First version"
gh repo create hubba-weather --public --source . --push
```

Then, for every version:

```
git tag v1.0.0
git push origin v1.0.0
gh release create v1.0.0 target/wasm32-unknown-unknown/release/weather.wasm --notes "First version"
```

An update is a new release with a new tag, and the notes are what people read under "What's
new". People press **Update** themselves; nothing updates on its own.

- Never change the plugin's `id` between releases: its saved data and permissions belong to it.
- Declare only the hosts it needs. People see all of them before they install, and an update
  that wants more asks them again.
- Need a key or the address of the user's own server? Declare it in `Info.logins`. hubba asks
  for it and keeps it; never ask for one on your own page, and never put one in the code.
- An AI can't use an installed plugin until its user switches that on, so the page must be
  useful without one.
- hubba compares the file with GitHub's checksum. Don't replace a file in a release: make a
  new release.

To try it as others get it, first remove your own copy (Settings → Plugins → press the
plugin → Remove…), then add it from GitHub.

## What hubba protects you from

A plugin can't take hubba down. If it crashes, runs forever (an endless loop) or uses
more than 256 MB of memory, hubba stops it, shows why on its page, and starts it again
the next time it's used. Its saved data is kept, and hubba keeps old versions of every
file in a `.history` folder.

It can't reach anything else either: not your files, programs or other plugins' data, and on
the network only the hosts you allowed and the servers you logged in to. It never sees the keys
you log in with, but it can do there what the key allows. It can't see what is on the web
pages it shows. The exact limits are in
[`ABI.md`](../../crates/hubba-plugin/ABI.md#limits); the attacks they are tested against
are in `crates/hubba-wasm/tests/attacks.rs`.

## Other languages

Any language that compiles to WebAssembly can make a hubba plugin by following
[`crates/hubba-plugin/ABI.md`](../../crates/hubba-plugin/ABI.md). Rust with
`hubba-plugin` is the easy, supported way.
