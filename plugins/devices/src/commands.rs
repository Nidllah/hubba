//! Remote commands: what another paired device can ask this computer to do (lock, sleep,
//! restart, shut down, or one of the user's own scripts), and how each is done on
//! Windows, Linux and macOS. No networking here; `service.rs` decides who may ask.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::model::Script;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    /// One of the receiving computer's own scripts, by id.
    Script(String),
}

impl Action {
    pub const BUILT_IN: [Action; 4] = [
        Action::Lock,
        Action::Sleep,
        Action::Restart,
        Action::Shutdown,
    ];

    /// The form sent over the network and used by agents.
    pub fn to_wire(&self) -> String {
        match self {
            Action::Lock => "lock".into(),
            Action::Sleep => "sleep".into(),
            Action::Restart => "restart".into(),
            Action::Shutdown => "shutdown".into(),
            Action::Script(id) => format!("script:{id}"),
        }
    }

    /// Accepts the wire form and the words people and agents tend to use.
    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Some(id) = t.strip_prefix("script:") {
            let ok = !id.is_empty()
                && id.len() <= 40
                && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            return ok.then(|| Action::Script(id.to_owned()));
        }
        match t.to_lowercase().replace(['-', '_', ' '], "").as_str() {
            "lock" | "lås" | "låsskärmen" | "lockscreen" => Some(Action::Lock),
            "sleep" | "suspend" | "vila" | "viloläge" => Some(Action::Sleep),
            "restart" | "reboot" | "startaom" | "omstart" => Some(Action::Restart),
            "shutdown" | "poweroff" | "turnoff" | "stängav" | "avstängning" => {
                Some(Action::Shutdown)
            }
            _ => None,
        }
    }

    /// Button text (without the icon).
    pub fn label(&self) -> &str {
        match self {
            Action::Lock => "Lock",
            Action::Sleep => "Sleep",
            Action::Restart => "Restart",
            Action::Shutdown => "Shut down",
            Action::Script(_) => "Script",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Action::Lock => "🔒",
            Action::Sleep => "🌙",
            Action::Restart => "↻",
            Action::Shutdown => "⏻",
            Action::Script(_) => "▶",
        }
    }
}

/// Programs to try for a built-in action, best first. The first one that runs and
/// exits successfully wins.
fn candidates(action: &Action) -> Vec<(&'static str, Vec<&'static str>)> {
    if cfg!(windows) {
        match action {
            Action::Lock => vec![("rundll32.exe", vec!["user32.dll,LockWorkStation"])],
            // Real sleep (rundll32 SetSuspendState hibernates when hibernation is on).
            Action::Sleep => vec![(
                "powershell.exe",
                vec![
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; \
                     [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)",
                ],
            )],
            Action::Restart => vec![("shutdown.exe", vec!["/r", "/t", "0"])],
            Action::Shutdown => vec![("shutdown.exe", vec!["/s", "/t", "0"])],
            Action::Script(_) => vec![],
        }
    } else if cfg!(target_os = "macos") {
        match action {
            // Locks when "require password after screen saver/display off" is set
            // (the default on current macOS).
            Action::Lock => vec![("pmset", vec!["displaysleepnow"])],
            Action::Sleep => vec![("pmset", vec!["sleepnow"])],
            Action::Restart => vec![(
                "osascript",
                vec!["-e", "tell application \"System Events\" to restart"],
            )],
            Action::Shutdown => vec![(
                "osascript",
                vec!["-e", "tell application \"System Events\" to shut down"],
            )],
            Action::Script(_) => vec![],
        }
    } else {
        // Linux: desktop screen lockers first (Cinnamon on Linux Mint), then generic.
        match action {
            Action::Lock => vec![
                ("cinnamon-screensaver-command", vec!["--lock"]),
                ("mate-screensaver-command", vec!["--lock"]),
                ("xflock4", vec![]),
                ("gnome-screensaver-command", vec!["--lock"]),
                ("loginctl", vec!["lock-session"]),
                ("xdg-screensaver", vec!["lock"]),
            ],
            Action::Sleep => vec![("systemctl", vec!["suspend"])],
            Action::Restart => vec![("systemctl", vec!["reboot"])],
            Action::Shutdown => vec![("systemctl", vec!["poweroff"])],
            Action::Script(_) => vec![],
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

/// Do it. Blocks for up to ~10 seconds, so call it on its own thread.
/// Returns a short message for the device that asked.
pub fn run(action: &Action, scripts: &[Script]) -> Result<String, String> {
    if let Action::Script(id) = action {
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
            None => Ok(format!("\"{}\" started and is still running.", script.name)),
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
            // Still going after a while (sleep can block until wake-up): it worked.
            Ok(Some(true)) | Ok(None) => return Ok(format!("{} done.", action.label())),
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
        for a in Action::BUILT_IN {
            assert_eq!(Action::parse(&a.to_wire()), Some(a.clone()));
        }
        assert_eq!(Action::parse("Shut down"), Some(Action::Shutdown));
        assert_eq!(Action::parse("stäng av"), Some(Action::Shutdown));
        assert_eq!(Action::parse("lås"), Some(Action::Lock));
        assert_eq!(Action::parse("reboot"), Some(Action::Restart));
        assert_eq!(
            Action::parse("script:s18ab"),
            Some(Action::Script("s18ab".into()))
        );
        assert_eq!(Action::parse("script:"), None);
        assert_eq!(Action::parse("script:../../x"), None);
        assert_eq!(Action::parse("format c:"), None);
    }

    #[test]
    fn every_built_in_action_has_a_way_to_run() {
        for a in Action::BUILT_IN {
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
        assert!(run(&Action::Script("c".into()), &scripts).is_ok());
        assert!(
            marker.exists(),
            "quotes in a command must reach the shell intact"
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(run(&Action::Script("a".into()), &scripts).is_ok());
        assert!(run(&Action::Script("b".into()), &scripts).is_err());
        assert!(run(&Action::Script("nope".into()), &scripts).is_err());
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
