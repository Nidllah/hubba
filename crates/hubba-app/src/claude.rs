//! "Connect to Claude": register hubba's MCP server with Claude Desktop and Claude Code.
//!
//! - **Claude Desktop** reads `claude_desktop_config.json`. We add (or update) only our
//!   own entry under `mcpServers.hubba` and keep everything else exactly as it was. A copy
//!   of the old file is saved next to it first. A file we can't read as JSON is never
//!   touched. On Windows the Microsoft Store version of Claude keeps its config in a
//!   different folder, so every config folder that exists gets the entry.
//! - **Claude Code** is registered with its own CLI: `claude mcp add --scope user …`.
//!
//! The command always uses hubba's full path, because hubba is usually not on `PATH`.
//! Used by the Settings page and by `hubba connect-claude`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Map, Value};

/// The name agents see the server under.
pub const SERVER_NAME: &str = "hubba";

/// How Claude should start hubba's MCP server.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

impl Launch {
    /// The running hubba, serving `data_dir`. The folder is only passed on when it isn't
    /// the default one, so the entry stays short for normal installs.
    pub fn current(data_dir: &Path, default_dir: &Path) -> Result<Self, String> {
        let exe =
            std::env::current_exe().map_err(|e| format!("can't find hubba's own path: {e}"))?;
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        let exe = strip_verbatim(exe);
        let mut args = vec!["mcp".to_owned()];
        if data_dir != default_dir {
            args.push("--data-dir".into());
            args.push(data_dir.to_string_lossy().into_owned());
        }
        Ok(Self { exe, args })
    }

    fn entry(&self) -> Value {
        json!({"command": self.exe.to_string_lossy(), "args": self.args})
    }

    /// The command that starts hubba's MCP server, for any AI app that speaks MCP over
    /// stdio (Cursor, VS Code, Codex, …): `"C:\…\hubba.exe" mcp`.
    pub fn command_line(&self) -> String {
        let mut parts = vec![quote(&self.exe.to_string_lossy())];
        parts.extend(self.args.iter().map(|a| quote(a)));
        parts.join(" ")
    }

    /// `claude mcp add` command line for copying by hand.
    pub fn claude_code_command(&self) -> String {
        format!(
            "claude mcp add --scope user {SERVER_NAME} -- {}",
            self.command_line()
        )
    }

    /// The `mcpServers` block for pasting into Claude Desktop's config by hand.
    pub fn desktop_snippet(&self) -> String {
        let v = json!({"mcpServers": {SERVER_NAME: self.entry()}});
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }
}

/// `canonicalize` on Windows gives `\\?\C:\…`, which some programs can't start.
fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p,
    }
}

fn quote(s: &str) -> String {
    if s.is_empty() || s.contains([' ', '"', '\'', '&', '(', ')', ';']) {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_owned()
    }
}

// ---------------------------------------------------------------------------------------
// Claude Desktop

/// Where Claude Desktop keeps its config on this computer, the usual place first.
pub fn desktop_config_candidates() -> Vec<PathBuf> {
    let Some(dirs) = directories::BaseDirs::new() else {
        return Vec::new();
    };
    let file = "claude_desktop_config.json";
    let mut out = Vec::new();
    if cfg!(windows) {
        // %APPDATA%\Claude, and the Microsoft Store (MSIX) version's own copy.
        out.push(dirs.config_dir().join("Claude").join(file));
        out.push(
            dirs.data_local_dir()
                .join("Packages")
                .join("Claude_pzs8sxrjxfjjc")
                .join("LocalCache")
                .join("Roaming")
                .join("Claude")
                .join(file),
        );
    } else if cfg!(target_os = "macos") {
        out.push(
            dirs.home_dir()
                .join("Library")
                .join("Application Support")
                .join("Claude")
                .join(file),
        );
    } else {
        out.push(dirs.config_dir().join("Claude").join(file));
    }
    out
}

/// The config files to write: every candidate whose folder exists (Claude is installed
/// there). If none exists, the usual place, so it's ready when Claude gets installed.
pub fn desktop_config_targets(candidates: &[PathBuf]) -> Vec<PathBuf> {
    let existing: Vec<PathBuf> = candidates
        .iter()
        .filter(|p| p.parent().is_some_and(Path::is_dir))
        .cloned()
        .collect();
    if existing.is_empty() {
        candidates.iter().take(1).cloned().collect()
    } else {
        existing
    }
}

/// What happened to one config file.
#[derive(Clone, Debug, PartialEq)]
pub enum DesktopResult {
    Added,
    Updated,
    AlreadySet,
}

/// Add or update `mcpServers.hubba` in one Claude Desktop config file. Everything else in
/// the file stays as it was. Before changing an existing file a copy is saved as
/// `claude_desktop_config.json.hubba-backup`.
pub fn connect_desktop_file(path: &Path, launch: &Launch) -> Result<DesktopResult, String> {
    let old_text = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("can't read {}: {e}", path.display())),
    };
    let mut root = match old_text.as_deref().map(str::trim) {
        None | Some("") => Value::Object(Map::new()),
        Some(t) => serde_json::from_str::<Value>(t).map_err(|e| {
            format!(
                "{} isn't valid JSON ({e}); left it untouched. Fix it or add hubba by hand.",
                path.display()
            )
        })?,
    };
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| format!("{} isn't a JSON object; left it untouched", path.display()))?;
    let servers = root_obj
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()));
    let servers = servers.as_object_mut().ok_or_else(|| {
        format!(
            "`mcpServers` in {} isn't an object; left it untouched",
            path.display()
        )
    })?;
    let new_entry = launch.entry();
    let result = match servers.get(SERVER_NAME) {
        None => DesktopResult::Added,
        Some(old) if same_launch(old, &new_entry) => return Ok(DesktopResult::AlreadySet),
        Some(_) => DesktopResult::Updated,
    };
    // Keep anything extra the user put on our entry (e.g. "env").
    let mut entry = servers
        .get(SERVER_NAME)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Value::Object(n) = new_entry {
        entry.extend(n);
    }
    servers.insert(SERVER_NAME.into(), Value::Object(entry));

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    if let Some(old) = &old_text {
        let backup = backup_path(path);
        std::fs::write(&backup, old)
            .map_err(|e| format!("can't save a backup at {}: {e}", backup.display()))?;
    }
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.hubba-tmp");
    std::fs::write(&tmp, text + "\n")
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("can't write {}: {e}", path.display())
        })?;
    Ok(result)
}

fn same_launch(old: &Value, new: &Value) -> bool {
    old.get("command") == new.get("command") && old.get("args") == new.get("args")
}

pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".hubba-backup");
    path.with_file_name(name)
}

/// Is hubba already set up (with this exact launch) in this config file?
pub fn desktop_file_has(path: &Path, launch: &Launch) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("mcpServers")?.get(SERVER_NAME).cloned())
        .is_some_and(|e| same_launch(&e, &launch.entry()))
}

/// Take `mcpServers.hubba` out of one Claude Desktop config file (when uninstalling).
/// Everything else stays as it was, and the old file is saved as a backup first.
/// `Ok(false)`: hubba wasn't there, nothing changed.
pub fn disconnect_desktop_file(path: &Path) -> Result<bool, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("can't read {}: {e}", path.display())),
    };
    let Ok(mut root) = serde_json::from_str::<Value>(&text) else {
        // Not ours to fix; hubba can't be in a file Claude can't read either.
        return Ok(false);
    };
    let removed = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|s| s.remove(SERVER_NAME))
        .is_some();
    if !removed {
        return Ok(false);
    }
    let backup = backup_path(path);
    std::fs::write(&backup, &text)
        .map_err(|e| format!("can't save a backup at {}: {e}", backup.display()))?;
    let new_text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.hubba-tmp");
    std::fs::write(&tmp, new_text + "\n")
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("can't write {}: {e}", path.display())
        })?;
    Ok(true)
}

// ---------------------------------------------------------------------------------------
// Claude Code

/// Find the `claude` command: on `PATH`, or where its installers put it.
fn claude_cli() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map_or_default(|p| std::env::split_paths(&p).collect());
    if let Some(b) = directories::BaseDirs::new() {
        let home = b.home_dir();
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
        dirs.push(home.join(".npm-global").join("bin"));
        if cfg!(windows) {
            dirs.push(b.config_dir().join("npm"));
        }
    }
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

fn run_quiet(cmd: &mut Command) -> std::io::Result<std::process::Output> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(std::process::Stdio::null()).output()
}

fn claude_command(cli: &Path) -> Command {
    // A `.cmd` (npm install) has to go through cmd.exe.
    if cli
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"))
    {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cli);
        c
    } else {
        Command::new(cli)
    }
}

/// Register hubba with Claude Code (user scope, so every project sees it). Replaces an
/// older hubba entry, touches nothing else.
pub fn connect_claude_code(launch: &Launch) -> Result<String, String> {
    let cli = claude_cli().ok_or(
        "Claude Code isn't installed (the `claude` command wasn't found). \
         Install it, or copy the command below into a terminal.",
    )?;
    // Ignore the answer: it fails when hubba wasn't added before, which is fine.
    let _ = run_quiet(claude_command(&cli).args(["mcp", "remove", "--scope", "user", SERVER_NAME]));
    let out = run_quiet(
        claude_command(&cli)
            .args(["mcp", "add", "--scope", "user", SERVER_NAME, "--"])
            .arg(&launch.exe)
            .args(&launch.args),
    )
    .map_err(|e| format!("couldn't run {}: {e}", cli.display()))?;
    if out.status.success() {
        Ok(format!("Added to Claude Code (using {}).", cli.display()))
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = String::from_utf8_lossy(&out.stdout);
        let why = if err.trim().is_empty() { msg } else { err };
        Err(format!("Claude Code said: {}", why.trim()))
    }
}

/// Take hubba out of Claude Code (when uninstalling). `Ok(false)`: Claude Code isn't
/// installed or didn't have hubba.
pub fn disconnect_claude_code() -> Result<bool, String> {
    let Some(cli) = claude_cli() else {
        return Ok(false);
    };
    let out =
        run_quiet(claude_command(&cli).args(["mcp", "remove", "--scope", "user", SERVER_NAME]))
            .map_err(|e| format!("couldn't run {}: {e}", cli.display()))?;
    // It fails when hubba wasn't added, which is just as good.
    Ok(out.status.success())
}

// ---------------------------------------------------------------------------------------
// Both

/// One line per thing we did, for the Settings page and `hubba connect-claude`.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub lines: Vec<(bool, String)>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.lines.iter().any(|(ok, _)| *ok)
    }
}

/// Connect hubba to Claude Desktop and Claude Code. Blocks for a few seconds at most
/// (the `claude` CLI); call it from a background thread in the window.
pub fn connect_all(launch: &Launch) -> Report {
    let mut r = Report::default();
    for path in desktop_config_targets(&desktop_config_candidates()) {
        let line = match connect_desktop_file(&path, launch) {
            Ok(DesktopResult::Added) => (
                true,
                format!(
                    "Added to Claude Desktop ({}). Restart Claude Desktop to use it.",
                    path.display()
                ),
            ),
            Ok(DesktopResult::Updated) => (
                true,
                format!(
                    "Updated in Claude Desktop ({}). Restart Claude Desktop to use it. \
                     Old file saved as {}.",
                    path.display(),
                    backup_path(&path).display()
                ),
            ),
            Ok(DesktopResult::AlreadySet) => (
                true,
                format!("Claude Desktop already has hubba ({}).", path.display()),
            ),
            Err(e) => (false, format!("Claude Desktop: {e}")),
        };
        r.lines.push(line);
    }
    r.lines.push(match connect_claude_code(launch) {
        Ok(m) => (true, m),
        Err(e) => (false, e),
    });
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch {
            exe: PathBuf::from("/opt/hubba/hubba"),
            args: vec!["mcp".into()],
        }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hubba-claude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn adds_to_a_missing_file() {
        let d = temp("missing");
        let f = d.join("Claude").join("claude_desktop_config.json");
        assert_eq!(
            connect_desktop_file(&f, &launch()),
            Ok(DesktopResult::Added)
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["hubba"]["command"], "/opt/hubba/hubba");
        assert_eq!(v["mcpServers"]["hubba"]["args"], json!(["mcp"]));
        assert!(!backup_path(&f).exists(), "nothing to back up");
        assert!(desktop_file_has(&f, &launch()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keeps_everything_else_and_backs_up() {
        let d = temp("merge");
        let f = d.join("claude_desktop_config.json");
        let old = r#"{
  "zzz": 1,
  "mcpServers": {
    "other": {"command": "node", "args": ["x.js"]},
    "hubba": {"command": "C:\\old\\hubba.exe", "args": ["mcp"], "env": {"A": "b"}}
  },
  "aaa": [1, 2]
}"#;
        std::fs::write(&f, old).unwrap();
        assert_eq!(
            connect_desktop_file(&f, &launch()),
            Ok(DesktopResult::Updated)
        );
        assert_eq!(std::fs::read_to_string(backup_path(&f)).unwrap(), old);
        let text = std::fs::read_to_string(&f).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["zzz"], 1);
        assert_eq!(v["aaa"], json!([1, 2]));
        assert_eq!(v["mcpServers"]["other"]["command"], "node");
        assert_eq!(v["mcpServers"]["hubba"]["command"], "/opt/hubba/hubba");
        assert_eq!(v["mcpServers"]["hubba"]["env"]["A"], "b");
        // The user's key order is kept.
        assert!(text.find("zzz").unwrap() < text.find("aaa").unwrap());
        // Second time: nothing to do.
        assert_eq!(
            connect_desktop_file(&f, &launch()),
            Ok(DesktopResult::AlreadySet)
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn disconnect_removes_only_hubba() {
        let d = temp("disconnect");
        let f = d.join("claude_desktop_config.json");
        let old =
            r#"{"zzz": 1, "mcpServers": {"other": {"command": "x"}, "hubba": {"command": "h"}}}"#;
        std::fs::write(&f, old).unwrap();
        assert_eq!(disconnect_desktop_file(&f), Ok(true));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert!(v["mcpServers"].get("hubba").is_none());
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["zzz"], 1);
        assert_eq!(std::fs::read_to_string(backup_path(&f)).unwrap(), old);
        // Second time: nothing to do, nothing written.
        std::fs::remove_file(backup_path(&f)).unwrap();
        assert_eq!(disconnect_desktop_file(&f), Ok(false));
        assert!(!backup_path(&f).exists());
        // Missing or broken files are left alone.
        assert_eq!(disconnect_desktop_file(&d.join("nope.json")), Ok(false));
        std::fs::write(&f, "{ broken").unwrap();
        assert_eq!(disconnect_desktop_file(&f), Ok(false));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ broken");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn never_touches_a_broken_file() {
        let d = temp("broken");
        let f = d.join("claude_desktop_config.json");
        std::fs::write(&f, "{ not json").unwrap();
        assert!(connect_desktop_file(&f, &launch()).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ not json");
        assert!(!backup_path(&f).exists());
        std::fs::write(&f, r#"{"mcpServers": []}"#).unwrap();
        assert!(connect_desktop_file(&f, &launch()).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn targets_existing_folders_or_the_usual_place() {
        let d = temp("targets");
        let a = d.join("A").join("c.json");
        let b = d.join("B").join("c.json");
        let both = [a.clone(), b.clone()];
        assert_eq!(desktop_config_targets(&both), vec![a.clone()]);
        std::fs::create_dir_all(d.join("B")).unwrap();
        assert_eq!(desktop_config_targets(&both), vec![b.clone()]);
        std::fs::create_dir_all(d.join("A")).unwrap();
        assert_eq!(desktop_config_targets(&both), vec![a, b]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copyable_commands() {
        let l = Launch {
            exe: PathBuf::from(r"C:\Users\Filip Test\hubba.exe"),
            args: vec!["mcp".into()],
        };
        assert_eq!(
            l.claude_code_command(),
            r#"claude mcp add --scope user hubba -- "C:\Users\Filip Test\hubba.exe" mcp"#
        );
        assert_eq!(l.command_line(), r#""C:\Users\Filip Test\hubba.exe" mcp"#);
        let v: Value = serde_json::from_str(&l.desktop_snippet()).unwrap();
        assert_eq!(
            v["mcpServers"]["hubba"]["command"],
            r"C:\Users\Filip Test\hubba.exe"
        );
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\C:\x\hubba.exe")),
            PathBuf::from(r"C:\x\hubba.exe")
        );
    }

    #[test]
    fn data_dir_only_when_not_default() {
        let a = Launch::current(Path::new("/d"), Path::new("/d")).unwrap();
        assert_eq!(a.args, vec!["mcp"]);
        let b = Launch::current(Path::new("/x"), Path::new("/d")).unwrap();
        assert_eq!(b.args, vec!["mcp", "--data-dir", "/x"]);
    }
}
