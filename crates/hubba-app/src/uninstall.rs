//! Uninstalling hubba: `hubba uninstall`, the button in Settings and (on Windows) the
//! entry in "Installed apps".
//!
//! What goes:
//! - the program itself (on Windows the whole `%LOCALAPPDATA%\Programs\hubba` folder),
//! - the Start menu shortcut and the "Installed apps" entry (Windows), or the app-menu
//!   entry and its icons (Linux),
//! - hubba's entry in Claude Desktop, Claude Code and other AI apps (nothing else there is touched),
//! - the data folder, only when asked to, and only if it is clearly hubba's own folder.
//!
//! A running hubba window is asked to quit first, so it can't write the data back.

use std::path::{Path, PathBuf};

use crate::ai_apps::{Folders, APPS};
use crate::claude;

/// One line per thing that was (or couldn't be) done: `(ok, text)`.
pub type Report = Vec<(bool, String)>;

/// The usual install folder on Windows (`install.ps1` puts hubba there).
fn windows_install_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.data_local_dir().join("Programs").join("hubba"))
}

/// Is this hubba the one installed by `install.ps1` (Windows)?
pub fn is_installed_on_windows(exe: &Path) -> bool {
    cfg!(windows)
        && windows_install_dir()
            .zip(exe.parent())
            .is_some_and(|(dir, parent)| same_path(&dir, parent))
}

fn same_path(a: &Path, b: &Path) -> bool {
    let a = a.to_string_lossy().to_lowercase();
    let b = b.to_string_lossy().to_lowercase();
    a.trim_end_matches(['/', '\\']) == b.trim_end_matches(['/', '\\'])
}

/// Which folder to delete for "delete my data", if any. Only a folder that is clearly
/// hubba's: its own name says hubba, or it is the standard data folder inside a folder
/// named hubba (Windows keeps the data in `%APPDATA%\hubba\data`; then the whole
/// `hubba` folder goes). A data folder set by hand (`--data-dir`, `HUBBA_DATA_DIR`) could
/// be anything, for example the home folder, and must never be wiped by accident.
pub fn data_folder_to_delete(dir: &Path, standard: &Path) -> Option<PathBuf> {
    let says_hubba = |p: &Path| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().to_lowercase().contains("hubba"))
            && p.parent().is_some()
    };
    if says_hubba(dir) {
        return Some(dir.to_path_buf());
    }
    let parent = dir.parent()?;
    (same_path(dir, standard) && says_hubba(parent)).then(|| parent.to_path_buf())
}

/// Menu entries and icons the installers made, besides the program itself.
fn shortcut_files() -> Vec<PathBuf> {
    let Some(b) = directories::BaseDirs::new() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if cfg!(windows) {
        out.push(
            b.config_dir()
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("hubba.lnk"),
        );
    } else if cfg!(target_os = "linux") {
        let share = b.home_dir().join(".local").join("share");
        out.push(share.join("applications").join("hubba.desktop"));
        for size in [32, 48, 64, 128, 256, 512] {
            out.push(
                share
                    .join("icons")
                    .join("hicolor")
                    .join(format!("{size}x{size}"))
                    .join("apps")
                    .join("hubba.png"),
            );
        }
    }
    out
}

/// Uninstall hubba. `data_dir` is deleted too when `delete_data` is set (and it is
/// hubba's own folder). Ask a running window to quit before calling this.
pub fn uninstall(data_dir: &Path, delete_data: bool) -> Report {
    let mut r = Report::new();

    // Claude first: it needs nothing from the program.
    for path in claude::desktop_config_candidates() {
        match claude::disconnect_desktop_file(&path) {
            Ok(true) => r.push((
                true,
                format!("Removed hubba from Claude Desktop ({}).", path.display()),
            )),
            Ok(false) => {}
            Err(e) => r.push((false, format!("Claude Desktop: {e}"))),
        }
    }
    match claude::disconnect_claude_code() {
        Ok(true) => r.push((true, "Removed hubba from Claude Code.".into())),
        Ok(false) => {}
        Err(e) => r.push((false, format!("Claude Code: {e}"))),
    }

    if let Some(folders) = Folders::of_this_computer() {
        for app in APPS {
            match app.disconnect(&folders) {
                Ok(true) => r.push((true, format!("Removed hubba from {}.", app.name))),
                Ok(false) => {}
                Err(e) => r.push((false, format!("{}: {e}", app.name))),
            }
        }
    }

    let mut menu_removed = false;
    for f in shortcut_files() {
        if f.exists() {
            match std::fs::remove_file(&f) {
                Ok(()) => menu_removed = true,
                Err(e) => r.push((false, format!("Couldn't remove {}: {e}", f.display()))),
            }
        }
    }
    if menu_removed {
        let what = if cfg!(windows) {
            "Removed hubba from the Start menu."
        } else {
            "Removed hubba from the app menu."
        };
        r.push((true, what.into()));
    }
    match crate::autostart::remove() {
        Ok(true) => r.push((true, "hubba no longer starts when you log in.".into())),
        Ok(false) => {}
        Err(e) => r.push((false, format!("Couldn't stop hubba starting at login: {e}"))),
    }
    #[cfg(windows)]
    if unregister_windows() {
        r.push((true, "Removed hubba from Windows' installed apps.".into()));
    }

    r.push(remove_program());

    if delete_data {
        r.push(remove_data(data_dir, &crate::standard_data_dir()));
    } else {
        r.push((
            true,
            format!(
                "Kept your data in {}. A new install finds it again.",
                data_dir.display()
            ),
        ));
    }
    r
}

fn remove_data(data_dir: &Path, standard: &Path) -> (bool, String) {
    let Some(dir) = data_folder_to_delete(data_dir, standard) else {
        return (
            false,
            format!(
                "Didn't delete {}: it isn't hubba's own folder. Delete it by hand if you want.",
                data_dir.display()
            ),
        );
    };
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => (true, format!("Deleted your data ({}).", dir.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (true, "There was no data to delete.".into())
        }
        Err(e) => (
            false,
            format!("Couldn't delete all of {}: {e}", dir.display()),
        ),
    }
}

/// Delete the running program. On Windows a running .exe can't be deleted, so it is moved
/// away and deleted as soon as this process exits (`self_replace` does that), and the
/// install folder is removed with it.
fn remove_program() -> (bool, String) {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return (false, format!("Can't find hubba's own path: {e}")),
    };
    let folder = is_installed_on_windows(&exe)
        .then(|| exe.parent().map(Path::to_path_buf))
        .flatten();
    let result = match &folder {
        Some(dir) => {
            self_replace::self_delete_outside_path(dir).and_then(|()| std::fs::remove_dir_all(dir))
        }
        None => self_replace::self_delete(),
    };
    let shown = folder.as_deref().unwrap_or(&exe).display().to_string();
    match result {
        Ok(()) => (true, format!("Removed the hubba program ({shown}).")),
        Err(e) => (
            false,
            format!("Couldn't remove {shown}: {e}. Delete it by hand."),
        ),
    }
}

// ---------------------------------------------------------------------------------------
// Windows "Installed apps"

#[cfg_attr(not(windows), allow(dead_code))]
const UNINSTALL_KEY: &str =
    r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall\hubba";

/// The `.reg` file that lists hubba in "Installed apps" (Settings > Apps), so it can be
/// uninstalled from there like any other program. Per user, no admin rights needed.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn registry_file(exe: &Path, version: &str, size_kb: u64) -> String {
    let esc = |s: &str| s.replace('\\', r"\\").replace('"', "\\\"");
    let exe_s = exe.to_string_lossy();
    // By hand rather than `Path::parent`, so the Windows path also works in tests on Linux.
    let dir = exe_s.rsplit_once(['\\', '/']).map_or("", |(d, _)| d);
    let key = UNINSTALL_KEY;
    [
        "Windows Registry Editor Version 5.00".to_owned(),
        String::new(),
        format!("[{key}]"),
        "\"DisplayName\"=\"hubba\"".into(),
        format!("\"DisplayVersion\"=\"{}\"", esc(version)),
        "\"Publisher\"=\"hubba\"".into(),
        format!("\"DisplayIcon\"=\"{}\"", esc(&exe_s)),
        format!("\"InstallLocation\"=\"{}\"", esc(dir)),
        format!(
            "\"UninstallString\"=\"{}\"",
            esc(&format!("\"{exe_s}\" uninstall"))
        ),
        format!(
            "\"QuietUninstallString\"=\"{}\"",
            esc(&format!("\"{exe_s}\" uninstall --yes"))
        ),
        "\"NoModify\"=dword:00000001".into(),
        "\"NoRepair\"=dword:00000001".into(),
        format!("\"EstimatedSize\"=dword:{size_kb:08x}"),
        String::new(),
    ]
    .join("\r\n")
}

/// List hubba in Windows' "Installed apps". Done at every start of the installed window
/// (cheap, in the background), so the version shown there stays current after updates.
pub fn register_windows() {
    #[cfg(windows)]
    {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if !is_installed_on_windows(&exe) {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("hubba-register".into())
            .spawn(move || {
                let size_kb = std::fs::metadata(&exe).map_or(0, |m| m.len() / 1024);
                let text = registry_file(&exe, &crate::updater::version_label(), size_kb);
                // reg.exe wants UTF-16 with a byte order mark.
                let mut bytes = vec![0xFF, 0xFE];
                bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                let file = std::env::temp_dir().join("hubba-register.reg");
                if std::fs::write(&file, bytes).is_ok() {
                    let _ = run_quiet(std::process::Command::new("reg").arg("import").arg(&file));
                    let _ = std::fs::remove_file(&file);
                }
            });
    }
}

#[cfg(windows)]
fn unregister_windows() -> bool {
    run_quiet(std::process::Command::new("reg").args(["delete", UNINSTALL_KEY, "/f"]))
        .is_ok_and(|o| o.status.success())
}

#[cfg(windows)]
fn run_quiet(cmd: &mut std::process::Command) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .output()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hubbas_own_data_folder_can_be_deleted() {
        let std_linux = Path::new("/home/filip/.local/share/hubba");
        let f = |d: &str| data_folder_to_delete(Path::new(d), std_linux);
        assert_eq!(f("/home/filip/.local/share/hubba"), Some(std_linux.into()));
        assert_eq!(f("/tmp/hubba-test"), Some("/tmp/hubba-test".into()));
        assert_eq!(f("/tmp/Hubba"), Some("/tmp/Hubba".into()));
        assert_eq!(f("/home/filip"), None);
        assert_eq!(f("/"), None);
        assert_eq!(f(""), None);
        // A folder called "data" somewhere else is never taken for hubba's.
        assert_eq!(f("/srv/hubba/data"), None);
        // Windows style: <AppData>/hubba/data is the standard one; the hubba folder goes.
        let std_win = Path::new("/c/Users/filip/AppData/Roaming/hubba/data");
        assert_eq!(
            data_folder_to_delete(std_win, std_win),
            Some("/c/Users/filip/AppData/Roaming/hubba".into())
        );
    }

    #[test]
    fn deletes_a_hubba_data_folder() {
        let dir = std::env::temp_dir().join(format!("hubba-uninstall-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tasks")).unwrap();
        std::fs::write(dir.join("tasks").join("board.json"), "{}").unwrap();
        let std = Path::new("/nowhere/hubba");
        assert!(remove_data(&dir, std).0);
        assert!(!dir.exists());
        // Already gone is fine.
        assert!(remove_data(&dir, std).0);

        let other = std::env::temp_dir().join(format!("my-stuff-{}", std::process::id()));
        std::fs::create_dir_all(&other).unwrap();
        assert!(!remove_data(&other, std).0);
        assert!(
            other.exists(),
            "a folder that isn't hubba's is never deleted"
        );
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn installed_apps_entry() {
        let exe = Path::new(r"C:\Users\filip\AppData\Local\Programs\hubba\hubba.exe");
        let reg = registry_file(exe, "0.2.30", 9000);
        assert!(reg.starts_with("Windows Registry Editor Version 5.00\r\n"));
        assert!(reg.contains("\"DisplayName\"=\"hubba\""));
        assert!(reg.contains("\"DisplayVersion\"=\"0.2.30\""));
        assert!(reg.contains(
            r#""UninstallString"="\"C:\\Users\\filip\\AppData\\Local\\Programs\\hubba\\hubba.exe\" uninstall""#
        ));
        assert!(reg
            .contains(r#""InstallLocation"="C:\\Users\\filip\\AppData\\Local\\Programs\\hubba""#));
        assert!(reg.contains("\"EstimatedSize\"=dword:00002328"));
    }
}
