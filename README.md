# hubba

**A blank slate for your desktop.** hubba is a small, fast app for Linux, Windows and
macOS, written in Rust. On its own it is just a window with a sidebar, a search bar and
a place to keep your data. Everything you see in it is a **plugin**, and you decide what
goes in there: turn plugins on or off, or write your own.

It ships with two plugins to start with:

- **Tasks**: a simple board (*To do*, *In progress*, *Done*) with priorities,
  tags, pictures and a log of notes. Drag cards between columns. Boards sync between
  your own computers, and nothing is ever lost: if a task was changed on two computers
  at once, hubba shows both versions side by side and lets you choose.
- **Devices**: pair your own computers over wifi, then share the clipboard, send files,
  open a link on the other computer or lock/sleep it. Encrypted end to end; only
  computers you paired yourself are trusted.

Don't need one of them? Switch it off under **Settings**. Want something else (weather,
a notes page, a Home Assistant panel, …)? Make a plugin for it.

## Make your own plugin

There are two kinds of plugins:

- **Your own plugins** (and those others share) are one `.wasm` file each, in the `my-plugins` folder of your
  data folder. hubba updates never touch them, so they keep working after every update.
  Write one in Rust with the small `hubba-plugin` crate: it can save data, offer tools
  to your AI and items to the search bar, and draw its own page with hubba's widgets. It runs in a sandbox, so a broken plugin can't
  harm your computer or hubba. Start with
  [examples/plugins/README.md](examples/plugins/README.md), or tell your AI:

  > Read examples/plugins/README.md in the hubba repo and make me a plugin that keeps my
  > reading list.

  Somebody gave you a plugin as a `.wasm` file? Drop it on hubba's window (or **Settings →
  Plugins → Advanced → Choose file…**). hubba shows what it wants to reach before you press
  Install. A newer file updates it the same way.

  To install a plugin somebody shares on GitHub: **Settings → Plugins → + Add from GitHub**
  and paste the link. hubba shows what it wants to reach before anything is installed, and
  your AI can't use it until you say so. Each plugin has its own **Update** button; nothing
  updates by itself, and hubba asks again when an update wants more. Your AI can suggest a
  plugin too: it shows as a strip at the top of the window, and you say yes or no. To share yours, see
  [Share it on GitHub](examples/plugins/README.md#6-share-it-on-github).

- **Built-in plugins** (Tasks, Devices) are compiled into hubba itself. Use this way to
  add something to hubba for everyone, as a pull request. [AGENTS.md](AGENTS.md) walks
  through it step by step:

  1. Create `plugins/<name>/` with a `Cargo.toml` and a `src/lib.rs` that implements
     `hubba_core::Plugin` (name, icon, page, search items, agent tools, and a short guide
     that tells an AI how to use them).
  2. Add it to the root `Cargo.toml`, to `crates/hubba-app/Cargo.toml`, and one line to
     `crates/hubba-app/src/plugins.rs`.
  3. `cargo run`. Your plugin is in the sidebar.

A plugin that crashes can't take the app down: hubba shows "<plugin> stopped working"
and keeps running. See [Building](#building) for what you need installed.

## Work together with your AI

hubba is made for a person and an AI working side by side. You keep the overview on your
task boards; your AI does the work and keeps the board up to date while it works. We
recommend one board per project (you decide).

When an AI connects, hubba explains itself and this way of working, so you don't have to.
A connected AI will:

- put the work on the board as a task, so you can see it,
- move it to *In progress* when it starts,
- write a short note at each real step: what it did, what it found, what's left (not for
  every small change),
- ask you on the task's card when it can't go on without you (*Answer* takes you to where
  you write, and the finished card shows what you chose),
- move it to *Done* when it's finished.

Write in a task's notes and the AI reads it before it starts. And hubba is "agents
first": anything you can do in the app, an AI can do too, from tags and boards to sending
a file to your other computer. Every tool is described in plain words, so even small
models manage.

### Connect your AI

- **Claude:** **Settings → AI → Connect** next to Claude (or run `hubba connect-claude`).
  hubba adds itself to Claude Desktop and Claude Code. Restart Claude Desktop afterwards.
- **Codex and ChatGPT, Cursor (Grok Build), VS Code, Antigravity, Zed, Hermes:**
  **Settings → AI → Connect** next to the app (or run `hubba connect-ai codex`, `cursor`,
  `vscode`, `antigravity`, `zed` or `hermes`). Restart the app afterwards. Only hubba's own
  entry in the app's settings changes, and the old file is saved as a backup.
- **Any other app** that supports [MCP](https://modelcontextprotocol.io): add an MCP
  server named `hubba` that runs `hubba mcp`, with the full path to hubba. **Settings →
  AI → Show how to do it by hand** shows the
  exact command for your computer. With Claude Code by hand:

  ```
  claude mcp add --scope user hubba -- /full/path/to/hubba mcp
  ```

Right after connecting, hubba asks whether the AI should keep your board up to date by
itself. **Add it** puts a short text in the AI's own instructions, which it reads in every
project. You see the text first, nothing else in the file changes, and you can take it out
again with the checkbox at the app. Some apps keep their instructions where hubba can't
reach them; there you get the text to copy.

Then talk to your AI as usual. To check that it works, ask it: *"What's on my hubba
board?"*

### Or use hubba's own assistant

A small AI model on your own computer can answer questions about your tasks and change them
for you, in a chat in hubba's corner. It is off from the start. To use it:

1. Install [Ollama](https://ollama.com/download), the free program that runs the model.
2. Run `ollama pull qwen3.5:9b` in a terminal. It downloads about 7 GB, and the model needs
   about 8 GB of free graphics memory.
3. Tick **Settings → AI → Show the assistant's button in the corner**. If something is
   missing, hubba says so there.

Opening the chat starts Ollama if it isn't running, and the model is only loaded while the
chat is open. To use it from your phone or laptop too,
open **Devices** on the computer that runs it and tick *Assistant* for that device.

### What your AI is told

Curious what your AI is told? `hubba guide` prints it (the AI gets the same text from
the `hubba_guide` tool). `hubba tools` lists every tool. Plugins you write explain
themselves the same way.

## Install

**Windows** (PowerShell):

```
irm https://raw.githubusercontent.com/Nidllah/hubba/main/install.ps1 | iex
```

It installs to `%LOCALAPPDATA%\Programs\hubba` and adds hubba to the Start menu.

**Linux (x64) and macOS (Apple Silicon)**:

```
curl -fsSL https://raw.githubusercontent.com/Nidllah/hubba/main/install.sh | sh
```

Then open hubba from your app menu, or run `hubba` in a terminal. No ready-made build
for your computer (for example Linux on ARM or an Intel Mac)? See [Building](#building).

### Updates

Install once. hubba checks for new versions when it starts and every few hours, and
shows **Update to …** at the bottom of the sidebar. Click it, then **Restart to finish
update**. You can also check by hand, or turn automatic checks off, under
**Settings → General**. Your data is never touched by an update. Before hubba installs a
new version it checks that the download is exactly the file GitHub has; if not, you keep
the version you have and hubba tells you. On a Mac a new version can arrive a day later
than on Windows and Linux.

What changed in each version: [CHANGELOG.md](CHANGELOG.md), the
[Releases page](https://github.com/Nidllah/hubba/releases), or **Settings → What's new**
in the app.

Versions look like `0.2.13`. The last number goes up with every release. **1.0** is the
goal: full KDE Connect-style features between your own computers.

### Uninstall

- **Windows:** *Settings → Apps → Installed apps → hubba → Uninstall*.
- **In hubba:** *Settings → Uninstall → Uninstall hubba…* (all systems).
- **Terminal:** `hubba uninstall` (asks first), or `hubba uninstall --yes`
  (add `--delete-data` to remove your data too).

Your data is kept unless you choose to delete it, so a new install finds everything
again.

## What the core gives every plugin

- **Fuzzy search everywhere** (`Ctrl+K`, `⌘K` on Mac) across all plugins. Word order
  doesn't matter, accents are optional and small typos are forgiven: `katt låda` and
  `lada katt` both find "Kattlåda". The pages of Settings are found too.
  Opened empty, it lists the questions that wait for you and what changed in the last day.
- **Do things from the same place**: `Ctrl+K` and "move done", "new", "archive" or "theme
  relay". Plugins can add their own.
- **Eight themes**, dark and light: hubba's own two (with a choice of accent colour), Fjord,
  Relay, Cabaret, Folio, Sorbet and Offset.
- **Your data stays on your computer**, as plain JSON files (`hubba where` shows the
  folder). Old versions are kept in a `.history` folder, so nothing is lost by mistake:
  hourly for the last day, daily for two weeks and weekly for eight, compressed. A task
  board, or a single task on it, goes back to one with a right-click on the board's name →
  Older versions. Any other file by hand: quit hubba, unpack the `.json.gz` (7-Zip,
  `gunzip`) and replace the file with it.
- **Sync between your own computers** over wifi, for any plugin that wants it.
- **Tray icon**: closing the window keeps hubba running in the background.

## Networks you trust

The Devices plugin only works on networks you say you trust. On any other one (a café, a
hotel, a friend's wifi) hubba is silent: it shows itself to nobody, opens no port, and
pauses contact with your other computers until you are back.

The first time hubba sees a network it asks, also at home: click **Is it yours?** in the
strip at the top. The sign at the bottom of the sidebar always shows where you are;
click it to change your mind, or to see every network you've been on.

Each computer asks for itself. A network is recognised by its router, not by its name, so
a wifi with the same name as yours is still a new one. A new router at home is too.

## Devices and your firewall

The Devices plugin uses these ports on your local network:

| Port | What for |
|---|---|
| UDP 41820 | finding other computers ("here I am" broadcasts) |
| TCP 41821 (up to 41828 if taken) | the encrypted connection between paired computers |

- **Windows:** the first time hubba runs, Windows asks whether to allow it on networks.
  Tick **Private networks** and click **Allow**. If you clicked Cancel by mistake: Windows
  Security → Firewall → *Allow an app through firewall* → tick hubba for Private.
  Also make sure your home wifi is set to *Private*, not *Public*.
- **Linux:** most desktops have no firewall on by default. With ufw:
  `sudo ufw allow 41820/udp && sudo ufw allow 41821:41828/tcp`.
  With firewalld: `sudo firewall-cmd --permanent --add-port=41820/udp --add-port=41821-41828/tcp && sudo firewall-cmd --reload`.
- **macOS:** click **Allow** when asked about incoming connections.

If two computers don't find each other, first check that both show a green wifi sign (see
[Networks you trust](#networks-you-trust)). If they do (some routers and guest networks block
broadcasts), type the other computer's address under *Connect by address*. Once paired,
they remember each other's address and reconnect by themselves.

## Building

You need Rust: install rustup from <https://rustup.rs>. The exact Rust version hubba
uses is pinned in `rust-toolchain.toml` and rustup fetches it by itself.

```
git clone https://github.com/Nidllah/hubba
cd hubba
cargo run --release
```

The finished program ends up in `target/release/hubba` (`hubba.exe` on Windows).
You can copy it anywhere.

### Linux

Install a C compiler and the libraries the window needs, then build:

```
# Debian / Ubuntu
sudo apt install build-essential libxkbcommon-dev libwayland-dev libgl1-mesa-dev
# Fedora
sudo dnf install gcc libxkbcommon-devel wayland-devel mesa-libGL-devel
# Arch
sudo pacman -S base-devel libxkbcommon wayland mesa

cargo build --release
```

Works on both X11 and Wayland.

### Windows

1. Install the "Desktop development with C++" workload from
   [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).
2. Install Rust from <https://rustup.rs>.
3. In a terminal: `cargo build --release`. The app is `target\release\hubba.exe`.

### macOS

```
xcode-select --install
cargo build --release
```

## Command line

```
hubba                   open the app
hubba mcp               run the MCP server for agents
hubba tools             list all agent tools
hubba guide             print the guide an AI reads when it uses hubba
hubba connect-claude    add hubba to Claude Desktop and Claude Code
hubba connect-ai [APP]  add hubba to another AI app (without APP: list them)
hubba disconnect-ai APP take hubba out of that app again
hubba where             show where data is stored
hubba uninstall         remove hubba (asks first; --yes [--delete-data] skips the window)
hubba --data-dir DIR    use another data folder (or set HUBBA_DATA_DIR)
```

## How it's built (short version)

- **GUI: [egui](https://github.com/emilk/egui)/eframe.** Pure Rust, one small binary,
  same look everywhere, and the UI is plain Rust code (no HTML/CSS), which makes it easy
  for agents to write.
- **Built-in plugins are Rust crates compiled into the app**, behind the `Plugin` trait
  in `crates/hubba-core`. Plugins depend only on `hubba-core`, never on each other.
- **Your own plugins are WebAssembly files** run by [wasmi](https://github.com/wasmi-labs/wasmi),
  a small interpreter (+2 MB to the app, ~0.1 MB of memory per plugin). Each runs in a
  sandbox with a work and memory limit. The contract is
  [crates/hubba-plugin/ABI.md](crates/hubba-plugin/ABI.md); every version of it keeps
  working, so plugin files survive updates.
- **Storage:** JSON files written atomically. The window notices changes made by other
  processes (like the MCP server) within a second.
- **Sync:** plugins hand a JSON copy of their data to the `SyncHub`
  (`crates/hubba-core/src/sync.rs`); the Devices plugin carries it to paired computers.
  Every task field carries a clock, so a real conflict can be told apart from a normal
  change. Rules and tests: `plugins/tasks/src/sync.rs`.
- **Devices:** a small protocol of our own (`plugins/devices/src/wire.rs`): UDP
  broadcast to find each other, then TLS 1.3 with a certificate per computer. Pairing
  shows a code made from both computers' ids, so a stranger can't pass as one of yours.

The full map of the code is in [AGENTS.md](AGENTS.md).

## License

Apache-2.0
