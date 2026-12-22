//! The AI apps (besides Claude, see `claude.rs`) that hubba can add itself to, and where
//! each keeps its list of MCP servers. The writing itself is in `ai_config.rs`.
//!
//! To add an app: a row in [`APPS`] and its folder in [`Folders::of`]. Check both in the
//! app's own documentation (linked per row); these places do move.

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::ai_config::{self, Change, Format, State};
use crate::claude::{self, Launch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Codex,
    Cursor,
    VsCode,
    Antigravity,
    Zed,
}

#[derive(Debug)]
pub struct AiApp {
    which: Id,
    /// What people type: `hubba connect-ai cursor`.
    pub id: &'static str,
    pub name: &'static str,
    format: Format,
}

pub const APPS: &[AiApp] = &[
    // https://learn.chatgpt.com/docs/extend/mcp: the ChatGPT desktop app, the Codex CLI
    // and its editor extension share one file.
    AiApp {
        which: Id::Codex,
        id: "codex",
        name: "Codex and ChatGPT",
        format: Format::Toml("mcp_servers"),
    },
    // https://docs.grok.com/build/agents-window/mcp: Cursor is called Grok Build since
    // November 2026, but kept its folder.
    AiApp {
        which: Id::Cursor,
        id: "cursor",
        name: "Cursor (Grok Build)",
        format: Format::Json("mcpServers"),
    },
    // https://code.visualstudio.com/docs/agents/reference/mcp-configuration: Copilot's own
    // file, shared with the Copilot CLI. The older `mcp.json` in the VS Code profile is on
    // its way out.
    AiApp {
        which: Id::VsCode,
        id: "vscode",
        name: "VS Code (Copilot)",
        format: Format::Json("mcpServers"),
    },
    // https://www.antigravity.google/docs/cli/mcp: one file for the app, IDE and CLI.
    AiApp {
        which: Id::Antigravity,
        id: "antigravity",
        name: "Antigravity",
        format: Format::Json("mcpServers"),
    },
    // https://zed.dev/docs/ai/mcp: part of Zed's normal settings file (has comments).
    AiApp {
        which: Id::Zed,
        id: "zed",
        name: "Zed",
        format: Format::Json("context_servers"),
    },
];

/// The folders everything is found from (made up in tests).
#[derive(Clone, Debug)]
pub struct Folders {
    home: PathBuf,
    /// `%APPDATA%`, `~/Library/Application Support` or `~/.config`.
    config: PathBuf,
    /// `CODEX_HOME` and `COPILOT_HOME` move those apps' folders.
    codex: Option<PathBuf>,
    copilot: Option<PathBuf>,
}

impl Folders {
    pub fn of_this_computer() -> Option<Self> {
        let dirs = directories::BaseDirs::new()?;
        let env = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Some(Self {
            home: dirs.home_dir().to_owned(),
            config: dirs.config_dir().to_owned(),
            codex: env("CODEX_HOME"),
            copilot: env("COPILOT_HOME"),
        })
    }

    /// The app's settings file, and folders that show the app is on this computer.
    fn of(&self, app: Id) -> (PathBuf, Vec<PathBuf>) {
        let home = |p: &str| self.home.join(p);
        match app {
            Id::Codex => {
                let dir = self.codex.clone().unwrap_or_else(|| home(".codex"));
                (dir.join("config.toml"), vec![dir])
            }
            Id::Cursor => (home(".cursor").join("mcp.json"), vec![home(".cursor")]),
            Id::VsCode => {
                let dir = self.copilot.clone().unwrap_or_else(|| home(".copilot"));
                let file = dir.join("mcp-config.json");
                (file, vec![dir, home(".vscode"), self.config.join("Code")])
            }
            Id::Antigravity => {
                let dir = home(".gemini");
                let file = dir.join("config").join("mcp_config.json");
                let seen = [
                    "config",
                    "antigravity",
                    "antigravity-ide",
                    "antigravity-cli",
                ];
                (file, seen.iter().map(|s| dir.join(s)).collect())
            }
            Id::Zed => {
                // Zed uses ~/.config on macOS too.
                let dir = if cfg!(target_os = "macos") {
                    home(".config").join("zed")
                } else if cfg!(windows) {
                    self.config.join("Zed")
                } else {
                    self.config.join("zed")
                };
                (dir.join("settings.json"), vec![dir])
            }
        }
    }
}

impl AiApp {
    pub fn find(name: &str) -> Option<&'static Self> {
        APPS.iter().find(|a| a.id.eq_ignore_ascii_case(name.trim()))
    }

    pub fn file(&self, folders: &Folders) -> PathBuf {
        folders.of(self.which).0
    }

    /// Does the app seem to be on this computer?
    pub fn installed(&self, folders: &Folders) -> bool {
        folders.of(self.which).1.iter().any(|d| d.is_dir())
    }

    pub fn state(&self, folders: &Folders, launch: &Launch) -> State {
        ai_config::state(&self.file(folders), self.format, launch)
    }

    pub fn connect(&self, folders: &Folders, launch: &Launch) -> Result<Change, String> {
        // Copilot's documentation lists these on every server it starts.
        let extra: &[(&str, Value)] = if self.which == Id::VsCode {
            &[("type", json!("stdio")), ("tools", json!(["*"]))]
        } else {
            &[]
        };
        ai_config::connect(&self.file(folders), self.format, launch, extra)
    }

    /// `Ok(false)`: hubba wasn't there.
    pub fn disconnect(&self, folders: &Folders) -> Result<bool, String> {
        ai_config::disconnect(&self.file(folders), self.format)
    }
}

// ---------------------------------------------------------------------------------------
// Claude and the others together (the Settings page and agents)

#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// Claude Desktop and Claude Code (`claude.rs`).
    Claude,
    App(&'static AiApp),
}

impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Target {
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::App(a) => a.id,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::App(a) => a.name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Status {
    pub target: Target,
    pub installed: bool,
    pub state: State,
    /// Behind the ✔ of a connected app.
    pub detail: String,
}

/// Every app hubba knows and whether it has hubba. Reads a handful of small files.
pub fn overview(launch: &Launch) -> Vec<Status> {
    let (state, detail) = claude::overview(launch);
    let mut out = vec![Status {
        target: Target::Claude,
        installed: claude::installed(),
        state,
        detail,
    }];
    if let Some(folders) = Folders::of_this_computer() {
        out.extend(APPS.iter().map(|a| Status {
            target: Target::App(a),
            installed: a.installed(&folders),
            state: a.state(&folders, launch),
            detail: "Connected".into(),
        }));
    }
    out
}

/// Connect one app and say how it went, a line per thing done.
pub fn connect_lines(target: Target, launch: &Launch) -> Vec<(bool, String)> {
    match target {
        Target::Claude => claude::connect_all(launch).lines,
        Target::App(a) => vec![one_line(command(true, Some(a.id.into()), launch))],
    }
}

/// Take hubba out of one app and say how it went.
pub fn disconnect_lines(target: Target, launch: &Launch) -> Vec<(bool, String)> {
    match target {
        Target::Claude => claude::disconnect_all(),
        Target::App(a) => vec![one_line(command(false, Some(a.id.into()), launch))],
    }
}

fn one_line(r: Result<String, String>) -> (bool, String) {
    match r {
        Ok(line) => (true, line),
        Err(e) => (false, e),
    }
}

/// `hubba connect-ai [APP]` and `hubba disconnect-ai APP`: what to print.
pub fn command(connect: bool, app: Option<String>, launch: &Launch) -> Result<String, String> {
    let folders = Folders::of_this_computer().ok_or("can't find your home folder")?;
    let Some(name) = app else {
        let lines = APPS.iter().map(|a| {
            let state = if a.installed(&folders) {
                a.state(&folders, launch).label()
            } else {
                "not on this computer"
            };
            format!("{:<12} {:<20} {state}", a.id, a.name)
        });
        return Ok(lines.collect::<Vec<_>>().join("\n"));
    };
    let app = AiApp::find(&name).ok_or_else(|| {
        let ids: Vec<&str> = APPS.iter().map(|a| a.id).collect();
        format!("no AI app `{name}`. Apps: {}", ids.join(", "))
    })?;
    let file = app.file(&folders);
    let (name, file) = (app.name, file.display());
    Ok(if connect {
        match app.connect(&folders, launch)? {
            Change::Added => format!("Added to {name} ({file}). Restart it to use hubba."),
            Change::Updated => format!("Updated in {name} ({file}). Restart it to use hubba."),
            Change::AlreadySet => format!("{name} already has hubba ({file})."),
        }
    } else if app.disconnect(&folders)? {
        format!("Removed from {name} ({file}). If it is open, it has hubba until you restart it.")
    } else {
        format!("{name} didn't have hubba.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn folders(root: &Path) -> Folders {
        Folders {
            home: root.join("home"),
            config: root.join("config"),
            codex: None,
            copilot: None,
        }
    }

    #[test]
    fn every_app_connects_and_disconnects() {
        let d = std::env::temp_dir().join(format!("hubba-aiapps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = folders(&d);
        let launch = Launch {
            exe: PathBuf::from(r"C:\Program Files\hubba.exe"),
            args: vec!["mcp".into()],
        };
        for app in APPS {
            assert!(!app.installed(&f), "{}", app.name);
            assert_eq!(app.state(&f, &launch), State::NotConnected);
            assert_eq!(app.connect(&f, &launch), Ok(Change::Added));
            assert!(app.installed(&f), "{}", app.name);
            assert_eq!(app.state(&f, &launch), State::Connected);
        }
        let text = |app: &str| std::fs::read_to_string(AiApp::find(app).unwrap().file(&f)).unwrap();
        assert_eq!(
            text("codex"),
            "[mcp_servers.hubba]\ncommand = 'C:\\Program Files\\hubba.exe'\nargs = [\"mcp\"]\n"
        );
        let v: Value = serde_json::from_str(&text("vscode")).unwrap();
        assert_eq!(
            v,
            json!({"mcpServers": {"hubba": {"command": r"C:\Program Files\hubba.exe",
                "args": ["mcp"], "type": "stdio", "tools": ["*"]}}})
        );
        assert!(text("zed").contains("context_servers"));
        for app in APPS {
            assert_eq!(app.disconnect(&f), Ok(true));
            assert_eq!(app.disconnect(&f), Ok(false));
            assert_eq!(app.state(&f, &launch), State::NotConnected);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn moved_folders_are_followed() {
        let mut f = folders(Path::new("/r"));
        f.codex = Some("/elsewhere/codex".into());
        f.copilot = Some("/elsewhere/copilot".into());
        let file = |id: &str| AiApp::find(id).unwrap().file(&f);
        assert_eq!(file("codex"), Path::new("/elsewhere/codex/config.toml"));
        assert_eq!(
            file("VSCode"),
            Path::new("/elsewhere/copilot/mcp-config.json")
        );
        assert!(AiApp::find("nope").is_none());
    }
}
