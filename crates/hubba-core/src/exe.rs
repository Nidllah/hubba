//! Where the running hubba is.

use std::path::PathBuf;

/// The path of the running program, as one that names the file on disk now. Use this and
/// not `current_exe`.
///
/// On Linux, `current_exe` reads `/proc/self/exe`. Once an update has put a new file in
/// place, that link points at the old, removed file and reads `…/hubba (deleted)`: a path
/// that can't be started, and that must not be written into anyone's settings. The new
/// program is at the path without that suffix.
pub fn path() -> std::io::Result<PathBuf> {
    std::env::current_exe().map(strip_deleted)
}

fn strip_deleted(exe: PathBuf) -> PathBuf {
    if exe.exists() {
        return exe;
    }
    match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => PathBuf::from(s),
        None => exe,
    }
}

#[cfg(test)]
mod tests {
    /// After the update replaced the file, Linux names the running binary
    /// "…/hubba (deleted)": restart must start the new file at the real path.
    #[test]
    #[cfg(target_os = "linux")]
    #[cfg_attr(miri, ignore)] // starts a real program and looks it up in /proc
    fn restart_finds_the_new_binary_after_replace() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hubba-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("hubba");
        // A plain shell (not a multi-call binary that cares about its own name).
        std::fs::copy("/bin/sh", &exe).unwrap();
        let mut child = std::process::Command::new(&exe)
            .args(["-c", "sleep 5"])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        // Replace it the way the update does (new file renamed over the old one).
        let tmp = dir.join("hubba.update.tmp");
        std::fs::copy("/bin/sh", &tmp).unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&tmp, &exe).unwrap();
        let seen = std::fs::read_link(format!("/proc/{}/exe", child.id())).unwrap();
        let _ = child.kill();
        let _ = child.wait();
        assert!(seen.to_string_lossy().ends_with(" (deleted)"), "{seen:?}");
        assert_eq!(super::strip_deleted(seen), exe);
        // A path that exists is left alone.
        assert_eq!(super::strip_deleted(exe.clone()), exe);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
