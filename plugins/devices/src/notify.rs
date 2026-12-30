//! System notifications on this computer: "Received photo.jpg from Laptop".
//!
//! One background thread shows them, so the network service never waits on the
//! desktop. Files that arrive close together (a folder's worth) are grouped into one
//! notification. Clicking a file notification shows the file in its folder (on Windows
//! and Linux; macOS shows the notification only).
//!
//! - Windows: a toast from the app id `hubba` (registered under
//!   `HKCU\Software\Classes\AppUserModelId` so it shows "hubba" as the sender).
//! - Linux: the freedesktop notification service over D-Bus (Cinnamon, KDE, GNOME…).
//! - macOS: Notification Center.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Files that arrive within this time of each other share one notification.
const GROUP_WAIT: Duration = Duration::from_millis(1500);

enum Note {
    File {
        from: String,
        name: String,
        path: PathBuf,
    },
    Clipboard {
        from: String,
    },
    Network {
        name: String,
    },
    Quiet(Shown),
}

/// What a click on [`quietly`]'s notification does.
#[derive(Clone)]
pub struct Then(Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for Then {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Then")
    }
}

impl PartialEq for Then {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What a click on a notification does.
#[derive(Clone, Debug, PartialEq)]
enum Click {
    Nothing,
    /// Show this file in its folder.
    File(PathBuf),
    /// Bring up the hubba window.
    Hubba,
    Do(Then),
}

impl Click {
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn go(&self) {
        match self {
            Click::Nothing => {}
            Click::File(path) => show_in_folder(path),
            Click::Do(then) => then.0(),
            // A second start asks the running window to show itself.
            Click::Hubba => {
                if let Ok(child) =
                    hubba_core::exe::path().and_then(|exe| std::process::Command::new(exe).spawn())
                {
                    crate::commands::reap(child);
                }
            }
        }
    }
}

/// What to show: a title, a line of text, and what a click does.
#[derive(Debug, PartialEq)]
struct Shown {
    title: String,
    body: String,
    click: Click,
    /// Without a sound.
    quiet: bool,
}

/// Something that can wait, for the app itself (T-246): no sound, and nothing at all over a
/// game or a film in full screen. A notification never takes the keyboard.
pub fn quietly(title: String, body: String, click: impl Fn() + Send + Sync + 'static) {
    send(Note::Quiet(Shown {
        title,
        body,
        click: Click::Do(Then(Arc::new(click))),
        quiet: true,
    }));
}

/// A file from another device was saved here.
pub fn file_received(from: &str, name: &str, path: PathBuf) {
    send(Note::File {
        from: from.to_owned(),
        name: name.to_owned(),
        path,
    });
}

/// Another device sent its clipboard here on purpose ("Send clipboard").
pub fn clipboard_received(from: &str) {
    send(Note::Clipboard {
        from: from.to_owned(),
    });
}

/// This computer is on a network the person hasn't said anything about (T-152).
pub fn new_network(name: &str) {
    send(Note::Network {
        name: name.to_owned(),
    });
}

fn send(note: Note) {
    static TX: OnceLock<Mutex<Sender<Note>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel::<Note>();
        let _ = std::thread::Builder::new()
            .name("hubba-notify".into())
            .spawn(move || {
                let mut files: Vec<(String, String, PathBuf)> = Vec::new();
                loop {
                    let wait = if files.is_empty() {
                        Duration::from_secs(3600)
                    } else {
                        GROUP_WAIT
                    };
                    match rx.recv_timeout(wait) {
                        Ok(Note::File { from, name, path }) => files.push((from, name, path)),
                        Ok(Note::Clipboard { from }) => show(&clipboard_text(&from)),
                        Ok(Note::Network { name }) => show(&network_text(&name)),
                        Ok(Note::Quiet(s)) => {
                            if !crate::fullscreen::now() {
                                show(&s);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if let Some(s) = files_text(&files) {
                                show(&s);
                            }
                            files.clear();
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Mutex::new(tx)
    });
    if let Ok(tx) = tx.lock() {
        let _ = tx.send(note);
    }
}

fn clipboard_text(from: &str) -> Shown {
    Shown {
        title: "Clipboard received".into(),
        body: format!("From {from}. Paste it anywhere."),
        click: Click::Nothing,
        quiet: false,
    }
}

fn network_text(name: &str) -> Shown {
    Shown {
        title: format!("New network: {name}"),
        body: "hubba is hiding until you say if you trust it. Open hubba to answer.".into(),
        click: Click::Hubba,
        quiet: false,
    }
}

/// One notification for a group of received files.
fn files_text(files: &[(String, String, PathBuf)]) -> Option<Shown> {
    let (first_from, first_name, last_path) =
        (&files.first()?.0, &files.first()?.1, &files.last()?.2);
    let from = if files.iter().all(|f| &f.0 == first_from) {
        first_from.clone()
    } else {
        "your devices".into()
    };
    let (title, click) = if files.len() == 1 {
        (
            format!("Received {first_name}"),
            "Click to show it in its folder.",
        )
    } else {
        (
            format!("Received {} files", files.len()),
            "Click to open the folder.",
        )
    };
    Some(Shown {
        title,
        body: format!("From {from}. {click}"),
        click: Click::File(last_path.clone()),
        quiet: false,
    })
}

/// Open a file or folder with the system's default program.
pub fn open_path(path: &Path) {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(path).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(path).spawn();
    match r {
        Ok(child) => crate::commands::reap(child),
        Err(e) => eprintln!("hubba devices: could not open {}: {e}", path.display()),
    }
}

/// Open the folder a file is in, with the file selected where the system can do that.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn show_in_folder(file: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let r = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", file.display()))
            .spawn();
        if let Ok(child) = r {
            crate::commands::reap(child);
            return;
        }
    }
    if let Some(dir) = file.parent() {
        open_path(dir);
    }
}

#[cfg(target_os = "windows")]
fn show(s: &Shown) {
    use tauri_winrt_notification::Toast;
    let app_id = if register_app_id() {
        "hubba"
    } else {
        Toast::POWERSHELL_APP_ID
    };
    let mut toast = Toast::new(app_id).title(&s.title).text1(&s.body);
    if s.quiet {
        toast = toast.sound(None);
    }
    if s.click != Click::Nothing {
        let click = s.click.clone();
        toast = toast.on_activated(move |_| {
            click.go();
            Ok(())
        });
    }
    if let Err(e) = toast.show() {
        eprintln!("hubba devices: could not show a notification: {e}");
    }
}

/// Windows shows toasts only for app ids it knows. An app that isn't installed from the
/// Store registers its id (and the name to show) under HKCU once.
#[cfg(target_os = "windows")]
fn register_app_id() -> bool {
    use std::os::windows::process::CommandExt;
    static DONE: OnceLock<bool> = OnceLock::new();
    *DONE.get_or_init(|| {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Classes\AppUserModelId\hubba",
                "/v",
                "DisplayName",
                "/t",
                "REG_SZ",
                "/d",
                "hubba",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(not(target_os = "windows"))]
fn show(s: &Shown) {
    let mut n = notify_rust::Notification::new();
    n.appname("hubba").summary(&s.title).body(&s.body);
    #[cfg(not(target_os = "macos"))]
    {
        // Most desktops read <b> and links in it, but this is only text.
        if notify_rust::get_capabilities().is_ok_and(|c| c.iter().any(|c| c == "body-markup")) {
            n.body(&plain(&s.body));
        }
        if s.quiet {
            n.hint(notify_rust::Hint::SuppressSound(true));
        }
        let (icon, action) = match s.click {
            Click::File(_) => ("document-save", "Show in folder"),
            Click::Hubba => ("network-wireless", "Open hubba"),
            Click::Do(_) => ("dialog-question", "Open hubba"),
            Click::Nothing => ("edit-paste", ""),
        };
        n.icon(icon);
        if !action.is_empty() {
            // "default" is what a click on the notification itself does.
            n.action("default", action);
        }
    }
    match n.show() {
        #[cfg(not(target_os = "macos"))]
        Ok(handle) => {
            if s.click != Click::Nothing {
                let click = s.click.clone();
                // Waiting for the click blocks, so it gets its own short-lived thread.
                let _ = std::thread::Builder::new()
                    .name("hubba-notify-click".into())
                    .spawn(move || {
                        handle.wait_for_action(|action| {
                            if action == "default" {
                                click.go();
                            }
                        });
                    });
            }
        }
        #[cfg(target_os = "macos")]
        Ok(_) => {}
        Err(e) => eprintln!("hubba devices: could not show a notification: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(from: &str, name: &str) -> (String, String, PathBuf) {
        (from.into(), name.into(), PathBuf::from("/dl").join(name))
    }

    #[test]
    fn one_file() {
        let s = files_text(&[f("Laptop", "photo.jpg")]).unwrap();
        assert_eq!(s.title, "Received photo.jpg");
        assert!(s.body.starts_with("From Laptop."));
        assert_eq!(s.click, Click::File("/dl/photo.jpg".into()));
    }

    #[test]
    fn many_files_become_one_notification() {
        let s = files_text(&[f("Laptop", "a.txt"), f("Laptop", "b.txt")]).unwrap();
        assert_eq!(s.title, "Received 2 files");
        assert!(s.body.starts_with("From Laptop."));
        assert_eq!(s.click, Click::File("/dl/b.txt".into()));
        let s = files_text(&[f("Laptop", "a"), f("Desktop", "b")]).unwrap();
        assert!(s.body.starts_with("From your devices."));
        assert!(files_text(&[]).is_none());
    }

    #[test]
    fn clipboard() {
        let s = clipboard_text("Desktop");
        assert_eq!(s.title, "Clipboard received");
        assert_eq!(s.click, Click::Nothing);
    }
}
