//! Start hubba when you log in (T-78), quietly in the tray.
//!
//! The switch lives in the operating system itself, not in `settings.json`, so it is per
//! computer and always tells the truth (also when it was changed by hand):
//!
//! - **Windows:** a value `hubba` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! - **Linux:** `~/.config/autostart/hubba.desktop` (XDG autostart: Cinnamon, KDE, GNOME,
//!   XFCE …). On a Steam Deck this only runs in Desktop Mode, never in Gaming Mode.
//! - **macOS:** `~/Library/LaunchAgents/se.hubba.app.plist`.
//!
//! The entry starts `hubba --tray`, which opens hubba hidden in the tray.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The argument that starts hubba hidden in the tray.
pub const TRAY_ARG: &str = "--tray";

/// What the entry starts: this program, `--tray`, and the data folder when it isn't the
/// standard one (so a test copy started at login uses its own data).
fn launch_args(data_dir: &Path, standard: &Path) -> Vec<String> {
    let mut args = vec![TRAY_ARG.to_owned()];
    if data_dir != standard {
        args.push("--data-dir".into());
        args.push(data_dir.to_string_lossy().into_owned());
    }
    args
}

/// Is this the first start in the tray since the person logged in? Only that one is the
/// login's own. Someone who quits hubba and opens it again wants to see it, whatever
/// started it (T-223: a Linux panel may repeat the login's command). True where hubba
/// can't tell.
#[cfg(target_os = "linux")]
pub fn first_since_login(data_dir: &Path) -> bool {
    // Emptied by the system when the person logs out.
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) else {
        return true;
    };
    let session = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    first_in(Path::new(&dir), &session, data_dir)
}

#[cfg(not(target_os = "linux"))]
pub fn first_since_login(_data_dir: &Path) -> bool {
    true
}

#[cfg(target_os = "linux")]
fn first_in(dir: &Path, session: &str, data_dir: &Path) -> bool {
    let file = dir.join("hubba-login");
    let now = format!("{session}\n{}", data_dir.display());
    if std::fs::read_to_string(&file).is_ok_and(|old| old == now) {
        return false;
    }
    let _ = std::fs::write(&file, now);
    true
}

/// Is hubba set to start at login on this computer?
pub fn is_on() -> bool {
    imp::is_on()
}

/// Turn starting at login on or off for the running program.
pub fn set(on: bool, data_dir: &Path) -> Result<(), String> {
    if !on {
        return imp::remove().map(|_| ());
    }
    let exe = hubba_core::exe::path().map_err(|e| format!("Can't find hubba's own path: {e}"))?;
    imp::add(&exe, &launch_args(data_dir, &crate::standard_data_dir()))
}

/// Remove the entry (uninstall). `true` if there was one.
pub fn remove() -> Result<bool, String> {
    imp::remove()
}

/// Quote one argument for a `.desktop` file's `Exec=` line (freedesktop rules: double
/// quotes around anything with a space or a reserved character, `\` before `"` `` ` `` `$`
/// `\`, and `%` doubled since it starts a field code).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn desktop_quote(arg: &str) -> String {
    let arg = arg.replace('%', "%%");
    let plain = !arg.is_empty()
        && !arg.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\''
                        | '\\'
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '$'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                        | '`'
                )
        });
    if plain {
        return arg;
    }
    let mut out = String::from('"');
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn desktop_file(exe: &Path, args: &[String]) -> String {
    let exec = std::iter::once(exe.to_string_lossy().into_owned())
        .chain(args.iter().cloned())
        .map(|a| desktop_quote(&a))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=hubba\n\
         Comment=Start hubba in the tray when you log in\n\
         Exec={exec}\n\
         Icon=hubba\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

/// The command line Windows runs at login: each part in double quotes.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_command(exe: &Path, args: &[String]) -> String {
    std::iter::once(exe.to_string_lossy().into_owned())
        .chain(args.iter().cloned())
        .map(|a| format!("\"{}\"", a.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn launch_agent(exe: &Path, args: &[String]) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut program = String::new();
    for a in std::iter::once(exe.to_string_lossy().into_owned()).chain(args.iter().cloned()) {
        let _ = writeln!(program, "        <string>{}</string>", esc(&a));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20   <key>Label</key>\n\
         \x20   <string>se.hubba.app</string>\n\
         \x20   <key>ProgramArguments</key>\n\
         \x20   <array>\n\
         {program}\
         \x20   </array>\n\
         \x20   <key>RunAtLoad</key>\n\
         \x20   <true/>\n\
         </dict>\n\
         </plist>\n"
    )
}

/// Write `text` to `path` (creating its folder), via a temporary file so a half-written
/// entry is never left behind.
#[cfg_attr(windows, allow(dead_code))]
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("bad path")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg_attr(windows, allow(dead_code))]
fn remove_file(path: Option<PathBuf>) -> Result<bool, String> {
    let Some(path) = path else { return Ok(false) };
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::{desktop_file, remove_file, write_file, Path, PathBuf};

    fn path() -> Option<PathBuf> {
        directories::BaseDirs::new().map(|d| d.config_dir().join("autostart/hubba.desktop"))
    }

    pub fn is_on() -> bool {
        path().is_some_and(|p| p.is_file())
    }

    pub fn add(exe: &Path, args: &[String]) -> Result<(), String> {
        let p = path().ok_or("No home folder")?;
        write_file(&p, &desktop_file(exe, args))
    }

    pub fn remove() -> Result<bool, String> {
        remove_file(path())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{launch_agent, remove_file, write_file, Path, PathBuf};

    fn path() -> Option<PathBuf> {
        directories::BaseDirs::new()
            .map(|d| d.home_dir().join("Library/LaunchAgents/se.hubba.app.plist"))
    }

    pub fn is_on() -> bool {
        path().is_some_and(|p| p.is_file())
    }

    pub fn add(exe: &Path, args: &[String]) -> Result<(), String> {
        let p = path().ok_or("No home folder")?;
        write_file(&p, &launch_agent(exe, args))
    }

    pub fn remove() -> Result<bool, String> {
        remove_file(path())
    }
}

#[cfg(windows)]
mod imp {
    //! Straight Win32 registry calls: cheap enough to ask every time Settings is opened,
    //! and no console window flashing by as with `reg.exe`.
    use super::{windows_command, Path};

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32 as i32 as isize;
    const REG_SZ: u32 = 1;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_FILE_NOT_FOUND: i32 = 2;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: Hkey,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut core::ffi::c_void,
            data_len: *mut u32,
        ) -> i32;
        fn RegSetKeyValueW(
            key: Hkey,
            sub_key: *const u16,
            value: *const u16,
            kind: u32,
            data: *const core::ffi::c_void,
            data_len: u32,
        ) -> i32;
        fn RegDeleteKeyValueW(key: Hkey, sub_key: *const u16, value: *const u16) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "hubba";

    pub fn is_on() -> bool {
        let (key, name) = (wide(RUN_KEY), wide(NAME));
        let mut len = 0u32;
        // SAFETY: valid null-terminated strings; a null data pointer only asks for the size.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut len,
            )
        };
        status == ERROR_SUCCESS
    }

    pub fn add(exe: &Path, args: &[String]) -> Result<(), String> {
        let (key, name) = (wide(RUN_KEY), wide(NAME));
        let data = wide(&windows_command(exe, args));
        let bytes = u32::try_from(data.len() * 2).map_err(|_| "path too long")?;
        // SAFETY: valid null-terminated strings; `data` is `bytes` long and outlives the call.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                bytes,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("Windows refused (error {status})"))
        }
    }

    pub fn remove() -> Result<bool, String> {
        let (key, name) = (wide(RUN_KEY), wide(NAME));
        // SAFETY: valid null-terminated strings.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        match status {
            ERROR_SUCCESS => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            e => Err(format!("Windows refused (error {e})")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_first_start_after_login_hides() {
        let dir = std::env::temp_dir().join(format!("hubba-login-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data = Path::new("/home/f/data");
        assert!(first_in(&dir, "2", data), "the login");
        assert!(!first_in(&dir, "2", data), "opened again later");
        assert!(first_in(&dir, "3", data), "the next login");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn standard_data_folder_is_left_out() {
        let std = Path::new("/home/f/.local/share/hubba");
        assert_eq!(launch_args(std, std), vec!["--tray"]);
        assert_eq!(
            launch_args(Path::new("/tmp/hubba test"), std),
            vec!["--tray", "--data-dir", "/tmp/hubba test"]
        );
    }

    #[test]
    fn desktop_entry_quotes_what_it_must() {
        let text = desktop_file(
            Path::new("/home/f/.local/bin/hubba"),
            &[
                "--tray".into(),
                "--data-dir".into(),
                "/tmp/my $data 100%".into(),
            ],
        );
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains(
            "\nExec=/home/f/.local/bin/hubba --tray --data-dir \"/tmp/my \\$data 100%%\"\n"
        ));
        assert!(text.contains("\nType=Application\n"));
    }

    #[test]
    fn windows_command_quotes_every_part() {
        let cmd = windows_command(
            Path::new(r"C:\Users\filip\AppData\Local\Programs\hubba\hubba.exe"),
            &["--tray".into()],
        );
        assert_eq!(
            cmd,
            r#""C:\Users\filip\AppData\Local\Programs\hubba\hubba.exe" "--tray""#
        );
    }

    #[test]
    fn launch_agent_lists_the_arguments() {
        let text = launch_agent(Path::new("/Applications/hubba"), &["--tray".into()]);
        assert!(text.contains("<string>/Applications/hubba</string>"));
        assert!(text.contains("<string>--tray</string>"));
        assert!(text.contains("<key>RunAtLoad</key>"));
    }

    /// Writing an entry and removing it again, in a temporary folder.
    #[test]
    fn write_and_remove() {
        let dir = std::env::temp_dir().join(format!("hubba-autostart-{}", std::process::id()));
        let file = dir.join("autostart/hubba.desktop");
        write_file(
            &file,
            &desktop_file(Path::new("/x/hubba"), &["--tray".into()]),
        )
        .unwrap();
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Exec=/x/hubba --tray\n"));
        assert!(!file.with_extension("tmp").exists());
        assert!(remove_file(Some(file.clone())).unwrap());
        assert!(!remove_file(Some(file)).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
