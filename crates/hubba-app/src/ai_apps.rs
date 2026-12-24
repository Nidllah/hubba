//! The AI apps (besides Claude, see `claude.rs`) that hubba can add itself to, and where
//! each keeps its list of MCP servers. The writing itself is in `ai_config.rs`.
//!
//! To add an app: a row in [`APPS`] and its folder in [`Folders::of`]. Check both in the
//! app's own documentation (linked per row); these places do move.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::ai_config::{self, Change, Format, State};
use crate::ai_text::{self, Instructions};
use crate::claude::{self, Launch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Codex,
    Cursor,
    VsCode,
    Antigravity,
    Zed,
    Hermes,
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
    // https://hermesagent.com/docs/user-guide/features/mcp: the desktop app and the
    // `hermes` command share one file. Where it is: `hermes_constants.py` and
    // `apps/desktop` in github.com/NousResearch/hermes-agent.
    AiApp {
        which: Id::Hermes,
        id: "hermes",
        name: "Hermes",
        format: Format::Yaml("mcp_servers"),
    },
];

/// The folders everything is found from (made up in tests).
#[derive(Clone, Debug)]
pub struct Folders {
    home: PathBuf,
    /// `%APPDATA%`, `~/Library/Application Support` or `~/.config`.
    config: PathBuf,
    /// `%LOCALAPPDATA%` (only used on Windows).
    local: PathBuf,
    /// `CODEX_HOME`, `COPILOT_HOME` and `HERMES_HOME` move those apps' folders.
    codex: Option<PathBuf>,
    copilot: Option<PathBuf>,
    hermes: Option<PathBuf>,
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
            local: dirs.data_local_dir().to_owned(),
            codex: env("CODEX_HOME"),
            copilot: env("COPILOT_HOME"),
            hermes: env("HERMES_HOME"),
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
            Id::Hermes => {
                let dir = self.hermes.clone().unwrap_or_else(|| {
                    if cfg!(windows) {
                        self.local.join("hermes")
                    } else {
                        home(".hermes")
                    }
                });
                (hermes_profile(&dir).join("config.yaml"), vec![dir])
            }
        }
    }
}

/// Hermes can have several profiles, each with its own settings. The file `active_profile`
/// names the one in use; without it, it is the main folder itself.
fn hermes_profile(dir: &Path) -> PathBuf {
    let name = std::fs::read_to_string(dir.join("active_profile")).unwrap_or_default();
    let name = name.trim();
    let valid = !name.is_empty()
        && name != "default"
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    let profile = dir.join("profiles").join(name);
    if valid && profile.is_dir() {
        profile
    } else {
        dir.to_owned()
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

    /// Take out hubba's entry and its text in the app's instructions. `Ok(false)`: hubba
    /// wasn't there.
    pub fn disconnect(&self, folders: &Folders) -> Result<bool, String> {
        let entry = ai_config::disconnect(&self.file(folders), self.format);
        let text = self.remove_instructions(folders);
        Ok(entry? | text?)
    }

    /// The files with instructions the app reads in every project, the one it goes by last.
    /// None: it has no such file, or not one to add things to.
    fn instruction_files(&self, folders: &Folders) -> Vec<PathBuf> {
        let settings = self.file(folders);
        let beside = |name: &str| settings.with_file_name(name);
        match self.which {
            // https://learn.chatgpt.com/docs/agent-configuration/agents-md: the override,
            // if it says anything, is read instead of the other one.
            Id::Codex => {
                let mut files = vec![beside("AGENTS.md")];
                let instead = beside("AGENTS.override.md");
                if std::fs::read(&instead).is_ok_and(|t| !t.trim_ascii().is_empty()) {
                    files.push(instead);
                }
                files
            }
            // https://code.visualstudio.com/docs/copilot/customization/custom-instructions
            Id::VsCode => vec![beside("copilot-instructions.md")],
            // https://antigravity.google/docs/rules
            Id::Antigravity => vec![folders.home.join(".gemini").join("GEMINI.md")],
            // https://zed.dev/docs/ai/instructions
            Id::Zed => vec![beside("AGENTS.md")],
            // Cursor keeps these in its own settings window. Hermes only has `SOUL.md`: who
            // it is, and it makes a standard one only while there is none.
            Id::Cursor | Id::Hermes => Vec::new(),
        }
    }

    pub fn instructions(&self, folders: &Folders) -> Instructions {
        self.instruction_files(folders)
            .last()
            .map_or(Instructions::ByHand, |f| ai_text::state(f))
    }

    /// Ask the app to keep the board up to date. Returns the file that now says so.
    pub fn add_instructions(&self, folders: &Folders) -> Result<PathBuf, String> {
        let file = self
            .instruction_files(folders)
            .pop()
            .ok_or_else(|| format!("hubba can't add this to {}", self.name))?;
        ai_text::add(&file)?;
        Ok(file)
    }

    /// `Ok(false)`: hubba's text wasn't there.
    pub fn remove_instructions(&self, folders: &Folders) -> Result<bool, String> {
        let mut removed = false;
        for file in self.instruction_files(folders) {
            removed |= ai_text::remove(&file)?;
        }
        Ok(removed)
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
    /// Is it asked to keep the board up to date by itself?
    pub instructions: Instructions,
}

/// Every app hubba knows and whether it has hubba. Reads a handful of small files.
pub fn overview(launch: &Launch) -> Vec<Status> {
    let (state, detail) = claude::overview(launch);
    let mut out = vec![Status {
        target: Target::Claude,
        installed: claude::installed(),
        state,
        detail,
        instructions: claude::instructions(launch),
    }];
    if let Some(folders) = Folders::of_this_computer() {
        out.extend(APPS.iter().map(|a| Status {
            target: Target::App(a),
            installed: a.installed(&folders),
            state: a.state(&folders, launch),
            detail: "Connected".into(),
            instructions: a.instructions(&folders),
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

/// Ask the app to keep the board up to date by itself, and say how it went.
pub fn add_instructions(target: Target, _: &Launch) -> Vec<(bool, String)> {
    let added = match target {
        Target::Claude => claude::instructions_file()
            .ok_or_else(no_home)
            .and_then(|f| ai_text::add(&f).map(|_| f)),
        Target::App(a) => Folders::of_this_computer()
            .ok_or_else(no_home)
            .and_then(|f| a.add_instructions(&f)),
    };
    vec![one_line(added.map(|file| {
        format!(
            "Added to {}. It counts from the next new chat.",
            file.display()
        )
    }))]
}

/// Take that back. Says nothing when it went well: the switch shows it.
pub fn remove_instructions(target: Target, _: &Launch) -> Vec<(bool, String)> {
    let removed = match target {
        Target::Claude => claude::instructions_file()
            .ok_or_else(no_home)
            .and_then(|f| ai_text::remove(&f)),
        Target::App(a) => Folders::of_this_computer()
            .ok_or_else(no_home)
            .and_then(|f| a.remove_instructions(&f)),
    };
    removed.err().map(|e| (false, e)).into_iter().collect()
}

fn no_home() -> String {
    "can't find your home folder".into()
}

fn one_line(r: Result<String, String>) -> (bool, String) {
    match r {
        Ok(line) => (true, line),
        Err(e) => (false, e),
    }
}

/// `hubba connect-ai [APP]` and `hubba disconnect-ai APP`: what to print.
pub fn command(connect: bool, app: Option<String>, launch: &Launch) -> Result<String, String> {
    let folders = Folders::of_this_computer().ok_or_else(no_home)?;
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

    fn folders(root: &Path) -> Folders {
        Folders {
            home: root.join("home"),
            config: root.join("config"),
            local: root.join("local"),
            codex: None,
            copilot: None,
            hermes: None,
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
        assert_eq!(
            text("hermes"),
            "mcp_servers:\n  hubba:\n    command: 'C:\\Program Files\\hubba.exe'\n    args: ['mcp']\n"
        );
        for app in APPS {
            assert_eq!(app.disconnect(&f), Ok(true));
            assert_eq!(app.disconnect(&f), Ok(false));
            assert_eq!(app.state(&f, &launch), State::NotConnected);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn instructions_go_where_each_app_reads_them() {
        let d = std::env::temp_dir().join(format!("hubba-aiinstr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = folders(&d);
        let home = d.join("home");
        let app = |id: &str| AiApp::find(id).unwrap();
        for (id, file) in [
            ("codex", home.join(".codex/AGENTS.md")),
            ("vscode", home.join(".copilot/copilot-instructions.md")),
            ("antigravity", home.join(".gemini/GEMINI.md")),
            ("zed", app("zed").file(&f).with_file_name("AGENTS.md")),
        ] {
            assert_eq!(app(id).instructions(&f), Instructions::NotAdded);
            assert_eq!(app(id).add_instructions(&f), Ok(file.clone()));
            assert!(file.is_file());
            assert!(matches!(app(id).instructions(&f), Instructions::Added(_)));
            // Disconnecting takes it out too, also when only the text was left.
            assert_eq!(app(id).disconnect(&f), Ok(true));
            assert!(!file.exists());
        }
        for id in ["cursor", "hermes"] {
            assert_eq!(app(id).instructions(&f), Instructions::ByHand);
            assert!(app(id).add_instructions(&f).is_err());
            assert_eq!(app(id).disconnect(&f), Ok(false));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn codex_goes_by_its_override() {
        let d = std::env::temp_dir().join(format!("hubba-override-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = folders(&d);
        let codex = AiApp::find("codex").unwrap();
        let normal = codex.add_instructions(&f).unwrap();
        let instead = normal.with_file_name("AGENTS.override.md");
        std::fs::write(&instead, "\n").unwrap();
        assert!(matches!(codex.instructions(&f), Instructions::Added(_)));
        std::fs::write(&instead, "Only this.\n").unwrap();
        assert_eq!(codex.instructions(&f), Instructions::NotAdded);
        assert_eq!(codex.add_instructions(&f), Ok(instead.clone()));
        assert_eq!(codex.remove_instructions(&f), Ok(true));
        assert!(!normal.exists());
        assert_eq!(std::fs::read_to_string(&instead).unwrap(), "Only this.\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn hermes_uses_the_profile_that_is_on() {
        let d = std::env::temp_dir().join(format!("hubba-hermes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = folders(&d);
        let hermes = AiApp::find("hermes").unwrap();
        let main = if cfg!(windows) {
            d.join("local").join("hermes")
        } else {
            d.join("home").join(".hermes")
        };
        let work = main.join("profiles").join("work");
        std::fs::create_dir_all(&work).unwrap();
        for (active, dir) in [
            (None, &main),
            (Some("work\n"), &work),
            (Some("default"), &main),
            (Some("gone"), &main),
            (Some("../profiles/work"), &main),
        ] {
            if let Some(name) = active {
                std::fs::write(main.join("active_profile"), name).unwrap();
            }
            assert_eq!(hermes.file(&f), dir.join("config.yaml"), "{active:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn moved_folders_are_followed() {
        let mut f = folders(Path::new("/r"));
        f.codex = Some("/elsewhere/codex".into());
        f.copilot = Some("/elsewhere/copilot".into());
        f.hermes = Some("/elsewhere/hermes".into());
        let file = |id: &str| AiApp::find(id).unwrap().file(&f);
        assert_eq!(file("codex"), Path::new("/elsewhere/codex/config.toml"));
        assert_eq!(
            file("VSCode"),
            Path::new("/elsewhere/copilot/mcp-config.json")
        );
        assert_eq!(file("hermes"), Path::new("/elsewhere/hermes/config.yaml"));
        assert!(AiApp::find("nope").is_none());
    }
}
