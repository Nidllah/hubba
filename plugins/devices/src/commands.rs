//! Remote commands: what another paired device can ask this computer to do (lock, sleep,
//! restart, shut down, or one of the user's own scripts), and how each is done on
//! Windows, Linux and macOS. No networking here; `service.rs` decides who may ask.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::model::Script;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    /// One of the receiving computer's own scripts, by id.
    Script(String),
}

impl Run {
    pub const BUILT_IN: [Run; 4] = [Run::Lock, Run::Sleep, Run::Restart, Run::Shutdown];

    /// The form sent over the network and used by agents.
    pub fn to_wire(&self) -> String {
        match self {
            Run::Lock => "lock".into(),
            Run::Sleep => "sleep".into(),
            Run::Restart => "restart".into(),
            Run::Shutdown => "shutdown".into(),
            Run::Script(id) => format!("script:{id}"),
        }
    }

    /// Accepts the wire form and the words people and agents tend to use.
    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Some(id) = t.strip_prefix("script:") {
            let ok = !id.is_empty()
                && id.len() <= 40
                && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            return ok.then(|| Run::Script(id.to_owned()));
        }
        match t.to_lowercase().replace(['-', '_', ' '], "").as_str() {
            "lock" | "lås" | "låsskärmen" | "lockscreen" => Some(Run::Lock),
            "sleep" | "suspend" | "vila" | "viloläge" => Some(Run::Sleep),
            "restart" | "reboot" | "startaom" | "omstart" => Some(Run::Restart),
            "shutdown" | "poweroff" | "turnoff" | "stängav" | "avstängning" => {
                Some(Run::Shutdown)
            }
            _ => None,
        }
    }

    /// Button text (without the icon).
    pub fn label(&self) -> &str {
        match self {
            Run::Lock => "Lock",
            Run::Sleep => "Sleep",
            Run::Restart => "Restart",
            Run::Shutdown => "Shut down",
            Run::Script(_) => "Script",
        }
    }

    /// Can what is open there be lost? Then the person is asked first (T-172).
    pub fn asks_first(&self) -> bool {
        matches!(self, Run::Restart | Run::Shutdown)
    }

    /// For buttons and menus: "Lock", "Restart…" (… = asks first).
    pub fn button_text(&self) -> String {
        let dots = if self.asks_first() { "…" } else { "" };
        format!("{}{dots}", self.label())
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Run::Lock => hubba_core::signs::LOCK,
            Run::Sleep => hubba_core::signs::MOON,
            Run::Restart => "↻",
            Run::Shutdown => "⏻",
            Run::Script(_) => "▶",
        }
    }
}

/// Programs to try for a built-in action, best first. The first one that runs and
/// exits successfully wins.
fn candidates(action: &Run) -> Vec<(&'static str, Vec<&'static str>)> {
    if cfg!(windows) {
        match action {
            Run::Lock => vec![("rundll32.exe", vec!["user32.dll,LockWorkStation"])],
            // Real sleep (rundll32 SetSuspendState hibernates when hibernation is on).
            Run::Sleep => vec![(
                "powershell.exe",
                vec![
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; \
                     [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)",
                ],
            )],
            Run::Restart => vec![("shutdown.exe", vec!["/r", "/t", "0"])],
            Run::Shutdown => vec![("shutdown.exe", vec!["/s", "/t", "0"])],
            Run::Script(_) => vec![],
        }
    } else if cfg!(target_os = "macos") {
        match action {
            // Locks when "require password after screen saver/display off" is set
            // (the default on current macOS).
            Run::Lock => vec![("pmset", vec!["displaysleepnow"])],
            Run::Sleep => vec![("pmset", vec!["sleepnow"])],
            Run::Restart => vec![(
                "osascript",
                vec!["-e", "tell application \"System Events\" to restart"],
            )],
            Run::Shutdown => vec![(
                "osascript",
                vec!["-e", "tell application \"System Events\" to shut down"],
            )],
            Run::Script(_) => vec![],
        }
    } else {
        // Linux: desktop screen lockers first (Cinnamon on Linux Mint), then generic.
        match action {
            Run::Lock => vec![
                ("cinnamon-screensaver-command", vec!["--lock"]),
                ("mate-screensaver-command", vec!["--lock"]),
                ("xflock4", vec![]),
                ("gnome-screensaver-command", vec!["--lock"]),
                ("loginctl", vec!["lock-session"]),
                ("xdg-screensaver", vec!["lock"]),
            ],
            Run::Sleep => vec![("systemctl", vec!["suspend"])],
            Run::Restart => vec![("systemctl", vec!["reboot"])],
            Run::Shutdown => vec![("systemctl", vec!["poweroff"])],
            Run::Script(_) => vec![],
        }
    }
}

fn quiet(cmd: &mut Command) -> &mut Command {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Wait for a started program, at most `limit`. `Ok(None)`: still running.
fn wait(child: &mut std::process::Child, limit: Duration) -> Result<Option<bool>, String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status.success())),
            Ok(None) if start.elapsed() >= limit => return Ok(None),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Let a program we started finish in the background. On Linux a program that ended is
/// kept as a "zombie" until someone asks how it went; this asks.
pub fn reap(mut child: std::process::Child) {
    let _ = std::thread::Builder::new()
        .name("hubba-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

/// Do it. Blocks for up to ~10 seconds, so call it on its own thread.
/// Returns a short message for the device that asked.
pub fn run(action: &Run, scripts: &[Script]) -> Result<String, String> {
    if let Run::Script(id) = action {
        let script = scripts
            .iter()
            .find(|s| &s.id == id)
            .ok_or("that script doesn't exist on this computer anymore")?;
        #[cfg(windows)]
        let mut cmd = {
            // cmd.exe has its own quoting rules: pass the line exactly as typed, or
            // quotes in it (paths with spaces) would arrive as \" and break.
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("cmd");
            c.arg("/C").raw_arg(&script.command);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&script.command);
            c
        };
        let mut child = quiet(&mut cmd)
            .spawn()
            .map_err(|e| format!("could not start \"{}\": {e}", script.name))?;
        return match wait(&mut child, Duration::from_secs(10))? {
            Some(true) => Ok(format!("\"{}\" ran.", script.name)),
            Some(false) => Err(format!("\"{}\" failed.", script.name)),
            None => {
                reap(child);
                Ok(format!("\"{}\" started and is still running.", script.name))
            }
        };
    }
    let mut last_err = String::from("not supported on this computer");
    for (program, args) in candidates(action) {
        let mut cmd = Command::new(program);
        cmd.args(&args);
        let mut child = match quiet(&mut cmd).spawn() {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("{program}: {e}");
                continue;
            }
        };
        match wait(&mut child, Duration::from_secs(8)) {
            Ok(Some(true)) => return Ok(format!("{} done.", action.label())),
            // Still going after a while (sleep can block until wake-up): it worked.
            Ok(None) => {
                reap(child);
                return Ok(format!("{} done.", action.label()));
            }
            Ok(Some(false)) => last_err = format!("{program} failed"),
            Err(e) => last_err = format!("{program}: {e}"),
        }
    }
    Err(last_err)
}

/// A new id for a script ("s" + time), unique among `existing`.
pub fn new_script_id(existing: &[Script]) -> String {
    let mut n = crate::model::now_ms().unsigned_abs();
    loop {
        let id = format!("s{n:x}");
        if !existing.iter().any(|s| s.id == id) {
            return id;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_actions() {
        for a in Run::BUILT_IN {
            assert_eq!(Run::parse(&a.to_wire()), Some(a.clone()));
        }
        assert_eq!(Run::parse("Shut down"), Some(Run::Shutdown));
        assert_eq!(Run::parse("stäng av"), Some(Run::Shutdown));
        assert_eq!(Run::parse("lås"), Some(Run::Lock));
        assert_eq!(Run::parse("reboot"), Some(Run::Restart));
        assert_eq!(
            Run::parse("script:s18ab"),
            Some(Run::Script("s18ab".into()))
        );
        assert_eq!(Run::parse("script:"), None);
        assert_eq!(Run::parse("script:../../x"), None);
        assert_eq!(Run::parse("format c:"), None);
    }

    #[test]
    fn every_built_in_action_has_a_way_to_run() {
        for a in Run::BUILT_IN {
            assert!(!candidates(&a).is_empty(), "{a:?}");
        }
    }

    #[test]
    fn scripts_run_and_report() {
        let ok = Script {
            id: "a".into(),
            name: "Hello".into(),
            command: "echo hej".into(),
        };
        let bad = Script {
            id: "b".into(),
            name: "Broken".into(),
            command: "exit 3".into(),
        };
        let dir = std::env::temp_dir().join(format!("hubba cmd {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("ran.txt");
        let quoted = Script {
            id: "c".into(),
            name: "Quoted".into(),
            command: format!("echo hej > \"{}\"", marker.display()),
        };
        let scripts = vec![ok, bad, quoted];
        assert!(run(&Run::Script("c".into()), &scripts).is_ok());
        assert!(
            marker.exists(),
            "quotes in a command must reach the shell intact"
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(run(&Run::Script("a".into()), &scripts).is_ok());
        assert!(run(&Run::Script("b".into()), &scripts).is_err());
        assert!(run(&Run::Script("nope".into()), &scripts).is_err());
    }

    #[test]
    fn script_ids_are_unique() {
        let mut list = Vec::new();
        for _ in 0..3 {
            let id = new_script_id(&list);
            list.push(Script {
                id,
                name: String::new(),
                command: String::new(),
            });
        }
        assert_ne!(list[0].id, list[1].id);
        assert_ne!(list[1].id, list[2].id);
    }
}
