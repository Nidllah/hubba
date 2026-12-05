# hubba

A personal hub app for Linux, Windows and macOS, written in Rust.
Everything in it is a **plugin**: the core is a blank slate with a sidebar, a global
search bar, local storage and an MCP server, so you (or an AI agent) can keep adding
features.

**Plugins so far**

- **Tasks**: a Jira-style board for coding work. Tasks move between *To do*,
  *In progress* and *Done* (drag the cards), with priority, tags, a description and a log
  of notes. Agents can read and update tasks over MCP. Tasks **sync between your paired
  computers** by themselves: a change on one shows up on the others within seconds, or
  as soon as they are back on the same wifi. If the same thing was changed on two
  computers before they could sync, the newest change is used and the task gets a ⚠:
  open it to compare both versions side by side (what differs is highlighted, with the
  computer and time of each) and keep one, or both. A task deleted on one computer but
  changed on another is kept until you choose. Nothing is ever lost.
- **Devices**: pair your own computers over wifi, then share the clipboard and send
  files between them (drag them onto the window). Encrypted end to end; only computers
  you paired by comparing a code on both screens are trusted. Broken transfers continue
  where they stopped. See [Devices and your firewall](#devices-and-your-firewall).

**Planned**: weather, Home Assistant, notes.

## Install

New versions are published as [releases](https://github.com/Nidllah/hubba/releases),
each bundling several improvements. Install once; after that hubba
checks for new versions itself and shows **Update to 0.1.N** at the bottom of the
sidebar. One click downloads it, then **Restart** to finish.

**Windows** (PowerShell):

```
irm https://raw.githubusercontent.com/Nidllah/hubba/main/install.ps1 | iex
```

It installs to `%LOCALAPPDATA%\Programs\hubba` and adds hubba to the Start menu.

**Linux (x64) and macOS (Apple Silicon)**:

```
curl -fsSL https://raw.githubusercontent.com/Nidllah/hubba/main/install.sh | sh
```

Then open hubba from your app menu, or run `hubba` in a terminal.

### Updates

You don't need to run the install command again. hubba checks for a new version when
it starts and every few hours. When there is one:

1. **Update to 0.1.N** appears at the bottom of the sidebar. Click it.
2. When the download is done, click **Restart to finish update**.

You can also check by hand under **Settings → About**, or turn automatic checks off
there. Your data is never touched by an update.

### What's new

Every version's changes are listed on the [Releases page](https://github.com/Nidllah/hubba/releases).
A short summary of every version is in [CHANGELOG.md](CHANGELOG.md).

### Versions

Versions look like `0.1.7`. The last number goes up with every release. The middle
number goes up when a bigger milestone lands. **1.0** is the goal: full KDE Connect-style
features between your own computers.

### Uninstall

Any of these opens a small window that asks first:

- **Windows:** *Settings → Apps → Installed apps → hubba → Uninstall*, like any other program.
- **In hubba:** *Settings → Uninstall → Uninstall hubba…* (all systems).
- **Terminal:** `hubba uninstall`. Without a window: `hubba uninstall --yes` (keeps your
  data) or `hubba uninstall --yes --delete-data`.

It removes the program, its Start menu / app-menu entry and hubba's entry in Claude
Desktop and Claude Code. Your data (the folder shown by `hubba where`) is kept unless you
tick *Also delete my data*, so a new install finds everything again.

### Other computers

No ready-made build for your computer (for example Linux on ARM or an Intel Mac)?
Build it yourself; see [Building](#building).

## Features

- **Fuzzy search everywhere** (`Ctrl+K`, `⌘K` on Mac). Word order doesn't matter, words
  are found inside other words, accents are optional and small typos are forgiven:
  `katt låda`, `låda katt` and `lada och katt` all find "Kattlåda".
- **Dark and light theme** with a choice of accent colour (bottom of the sidebar).
- **Local data**, stored as plain JSON files (run `hubba where` to see the folder).
  Before a file is changed, the old version is kept in a `.history` folder next to it
  (at most one copy per 10 minutes, the last 300), so nothing is lost by mistake.
- **Agent-friendly**: `hubba mcp` exposes every plugin's tools to AI agents.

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

If two computers don't find each other (some routers and guest networks block
broadcasts), type the other computer's address under *Connect by address*. Once paired,
they remember each other's address and reconnect by themselves.

## Building

You need Rust (stable, 1.88 or newer). Install it from <https://rustup.rs>.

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

## Using it with AI agents (MCP)

[MCP](https://modelcontextprotocol.io) lets AI agents use tools. hubba includes an MCP
server, so an agent can, for example, list your tasks, create new ones, move them to
*In progress* and write notes about what it did, while the app is open.

The easy way: open **Settings → Claude → Connect to Claude**. hubba adds itself to
Claude Desktop and Claude Code (only its own entry; a copy of the old Claude Desktop
settings is kept). Restart Claude Desktop afterwards. From a terminal:
`hubba connect-claude`.

By hand, with Claude Code:

```
claude mcp add --scope user hubba -- /full/path/to/hubba mcp
```

Other MCP clients: run the command `hubba mcp` (stdio transport).
See all tools with `hubba tools`.

## Command line

```
hubba                   open the app
hubba mcp               run the MCP server for agents
hubba tools             list all agent tools
hubba connect-claude    add hubba to Claude Desktop and Claude Code
hubba where             show where data is stored
hubba uninstall         remove hubba (asks first; --yes [--delete-data] skips the window)
hubba --data-dir DIR    use another data folder (or set HUBBA_DATA_DIR)
```

## Adding plugins

See [AGENTS.md](AGENTS.md). It is written so you can hand it to an AI agent and say
"add a weather plugin".

## How it's built (short version)

- **GUI: [egui](https://github.com/emilk/egui)/eframe.** Pure Rust, one small binary,
  same look on Linux, Windows and macOS, and very easy for agents to write UI for
  (the UI is plain Rust code, no separate HTML/CSS or markup files).
- **Plugins are Rust crates compiled into the app**, behind the `Plugin` trait in
  `crates/hubba-core`. The trait is kept data-in/data-out so plugins can later be loaded
  at runtime as WebAssembly without rewriting them.
- **Storage:** JSON files written atomically. The window notices changes made by other
  processes (like the MCP server) within a second.
- **Sync:** a plugin hands a JSON copy of its data to the `SyncHub`
  (`crates/hubba-core/src/sync.rs`); the devices plugin sends it to paired computers and
  delivers theirs. Each task field carries a clock (version vector + time + device), so
  "changed in one place" and "changed in two places at once" (a conflict) can be told
  apart. Rules and tests: `plugins/tasks/src/sync.rs`.
- **Devices:** our own small protocol (`plugins/devices/src/wire.rs`): UDP broadcast to
  find each other, then TLS 1.3 with a self-signed certificate per computer. A device's
  id is its certificate's SHA-256, and pairing shows a code made from both ids, so a
  stranger in the middle can't pass as one of your computers. Plain threads, no async
  runtime. The network service runs only in the window, never in `hubba mcp`.

## License

Apache-2.0
