//! hubba's icon outside the window: the taskbar, the tray and the app menu wear the icon of
//! the chosen theme ([`theme::AppIcon`], T-193).
//!
//! The window's own icon isn't enough everywhere: an app that is pinned to the taskbar (or
//! has a menu entry) is shown there with the icon of that shortcut, also while it runs. So
//! hubba changes the icon of its own shortcuts too, and only of those:
//!
//! - **Windows:** `hubba.lnk` in the Start menu and the one Windows made when hubba was
//!   pinned. The `.exe` file itself keeps hubba's own icon: it can't change while it runs.
//! - **Linux:** `hubba.desktop`, which `install.sh` made. The panel needs a nudge after that
//!   ([`NUDGES`]).
//! - **macOS:** nothing; the Dock takes the theme's icon when hubba starts.
//!
//! A shortcut whose icon the person picked is left alone, and a test copy (another data
//! folder, or a program that isn't the installed one) touches no shortcuts.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use eframe::egui::IconData;
use hubba_core::theme::Theme;

/// Up to this many pixels the icon with fewer details is used.
const SMALL: u32 = 24;

/// hubba's own icon, for a theme that brings none.
const LARGE_PNG: &[u8] = include_bytes!("../assets/icon-256.png");
const SMALL_PNG: &[u8] = include_bytes!("../assets/icon-64.png");

/// The theme's icon, `px` pixels wide and high.
pub fn picture(theme: &Theme, px: u32) -> Option<IconData> {
    scaled(theme, px, px <= SMALL)
}

/// The icon for the tray, where it is shown small whatever size the desktop asks for:
/// Windows draws it at 16 to 32 pixels, other desktops scale the bigger one.
pub fn tray_picture(theme: &Theme) -> Option<IconData> {
    scaled(theme, if cfg!(windows) { 32 } else { 64 }, true)
}

fn scaled(theme: &Theme, px: u32, small: bool) -> Option<IconData> {
    let (large_png, small_png) = theme
        .pictures
        .icon
        .map_or((LARGE_PNG, SMALL_PNG), |i| (i.large, i.small));
    let png = if small { small_png } else { large_png };
    let icon = eframe::icon_data::from_png_bytes(png).ok()?;
    Some(if icon.width == px {
        icon
    } else {
        shrink(&icon, px)
    })
}

/// Scale a square picture down: each new pixel is the average of the area it covers.
/// Colours count by how opaque they are, or the soft edges would get a dark rim.
fn shrink(from: &IconData, px: u32) -> IconData {
    let k = from.width as f32 / px as f32;
    // Which old pixels a new one covers in one direction, and how much of each.
    let covered = |i: u32| {
        let (start, end) = (i as f32 * k, (i + 1) as f32 * k);
        (start as u32..(end.ceil() as u32).min(from.width))
            .map(move |j| (j, end.min((j + 1) as f32) - start.max(j as f32)))
    };
    let mut rgba = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let (mut colour, mut alpha) = ([0.0_f32; 3], 0.0_f32);
            for (sy, wy) in covered(y) {
                for (sx, wx) in covered(x) {
                    let i = ((sy * from.width + sx) * 4) as usize;
                    let a = f32::from(from.rgba[i + 3]) * wx * wy;
                    alpha += a;
                    for (sum, c) in colour.iter_mut().zip(&from.rgba[i..]) {
                        *sum += f32::from(*c) * a;
                    }
                }
            }
            rgba.extend(colour.map(|c| (c / alpha.max(f32::MIN_POSITIVE)).round() as u8));
            rgba.push((alpha / (k * k)).round() as u8);
        }
    }
    IconData {
        rgba,
        width: px,
        height: px,
    }
}

/// The icon to make the window with.
pub fn for_new_window(theme: &Theme) -> IconData {
    if cfg!(windows) {
        // None: eframe sets the one it is given again the first time the window is active,
        // which may be long after `WindowIcon` has set the right one.
        IconData::default()
    } else {
        picture(theme, 256).unwrap_or_default()
    }
}

/// Linux: how long after a change of `hubba.desktop` the window's icon is set again.
///
/// Cinnamon's panel shows the icon from that file, but draws its button again only when the
/// window's icon changes, and reads the file a while after it was written. So a button drawn
/// at the switch still gets the theme before (T-221). Nothing tells when the file has been
/// read; a slow or busy computer gets a few more chances. Without a change to see, setting
/// the icon again shows nothing.
const NUDGES: &[std::time::Duration] = if cfg!(target_os = "linux") {
    &[
        std::time::Duration::from_millis(500),
        std::time::Duration::from_secs(1),
        std::time::Duration::from_secs(2),
        std::time::Duration::from_secs(4),
        std::time::Duration::from_secs(10),
    ]
} else {
    &[]
};

/// Set by the thread that waits for [`NUDGES`], taken by [`WindowIcon::follow`].
static SET_AGAIN: AtomicBool = AtomicBool::new(false);

/// The running window's icon in the taskbar.
#[derive(Default)]
pub struct WindowIcon {
    /// The theme it is from, and how much the screen enlarges things.
    shown: Option<(&'static str, f64)>,
}

impl WindowIcon {
    /// Show the theme's icon. Does nothing while neither the theme nor the screen changed
    /// (and the panel needs no nudge), so it can be called on every wake.
    pub fn follow(&mut self, theme: &Theme, ctx: &eframe::egui::Context, frame: &eframe::Frame) {
        let Some(window) = frame.winit_window() else {
            return;
        };
        let now = Some((theme.id, window.scale_factor()));
        let again = SET_AGAIN.swap(false, Ordering::Relaxed);
        if self.shown == now && !again {
            return;
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowExtWindows as _;
            let _ = ctx;
            let icon = |points: f64| {
                let i = picture(theme, (points * window.scale_factor()).round() as u32)?;
                winit::window::Icon::from_rgba(i.rgba, i.width, i.height).ok()
            };
            // The sizes Windows wants: 32 for the taskbar and Alt+Tab, 16 for the title bar.
            window.set_taskbar_icon(icon(32.0));
            window.set_window_icon(icon(16.0));
        }
        // The window was made with the right one.
        #[cfg(not(windows))]
        if again || self.shown.is_some_and(|(id, _)| id != theme.id) {
            let icon = picture(theme, 256).map(std::sync::Arc::new);
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Icon(icon));
        }
        self.shown = now;
    }
}

/// Give hubba's own shortcuts the theme's icon, in the background. Only what differs is
/// written, so it is also called at every start (an update may bring a new picture).
pub fn update_shortcuts(theme: &'static Theme, data_dir: &Path, ctx: &eframe::egui::Context) {
    static NEWEST: AtomicU64 = AtomicU64::new(0);
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    if cfg!(target_os = "macos") || data_dir != crate::standard_data_dir() {
        return;
    }
    let Ok(exe) = hubba_core::exe::path() else {
        return;
    };
    let number = NEWEST.fetch_add(1, Ordering::Relaxed) + 1;
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("hubba-icon".into())
        .spawn(move || {
            // False when the theme was changed again after this one.
            let newest = || NEWEST.load(Ordering::Relaxed) == number;
            let turn = TURN.lock();
            if !newest() {
                return;
            }
            let changed = shortcuts::update(theme, &exe);
            drop(turn);
            if changed {
                let written = std::time::Instant::now();
                for after in NUDGES {
                    std::thread::sleep(after.saturating_sub(written.elapsed()));
                    if !newest() {
                        return;
                    }
                    SET_AGAIN.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                }
            }
        });
}

/// Write `bytes` unless the file already has them. True if it was written.
#[cfg(not(target_os = "macos"))]
fn write_if_new(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

/// Where the icon files for `hubba.desktop` are. `hubba uninstall` removes the folder.
pub fn linux_icon_dir(home: &Path) -> std::path::PathBuf {
    home.join(".local/share/icons/hubba")
}

#[cfg(all(unix, not(target_os = "macos")))]
mod shortcuts {
    use super::{linux_icon_dir, picture, write_if_new, Path, Theme};

    /// True if the menu entry was changed.
    pub fn update(theme: &Theme, exe: &Path) -> bool {
        directories::BaseDirs::new().is_some_and(|dirs| {
            update_in(dirs.home_dir(), theme, exe).unwrap_or_else(|e| {
                eprintln!("hubba: the icon in the app menu: {e}");
                false
            })
        })
    }

    fn update_in(home: &Path, theme: &Theme, exe: &Path) -> std::io::Result<bool> {
        let file = home.join(".local/share/applications/hubba.desktop");
        let Ok(old) = std::fs::read_to_string(&file) else {
            return Ok(false); // not installed with install.sh
        };
        let dir = linux_icon_dir(home);
        // A file per theme: panels remember the picture they read from a path.
        let icon = theme
            .pictures
            .icon
            .map(|_| dir.join(format!("{}.png", theme.id)));
        let name = icon
            .as_ref()
            .map_or("hubba".into(), |i| i.to_string_lossy().into_owned());
        let Some(new) = with_icon(&old, &name, &dir, exe) else {
            return Ok(false);
        };
        if let Some(icon) = &icon {
            use eframe::icon_data::IconDataExt as _;
            let png = picture(theme, 256)
                .ok_or("not a picture".to_owned())
                .and_then(|i| i.to_png_bytes())
                .map_err(std::io::Error::other)?;
            write_if_new(icon, &png)?;
        }
        write_if_new(&file, new.as_bytes())
    }

    /// The menu entry with another icon. `None` if it starts another program than `exe`, or
    /// its icon is one the person picked.
    fn with_icon(entry: &str, icon: &str, ours: &Path, exe: &Path) -> Option<String> {
        let value = |key: &str| entry.lines().find_map(|l| l.strip_prefix(key));
        if Path::new(value("Exec=")?.trim().trim_matches('"')) != exe {
            return None;
        }
        let old = value("Icon=")?;
        if old != "hubba" && !Path::new(old).starts_with(ours) {
            return None;
        }
        Some(entry.replacen(&format!("Icon={old}\n"), &format!("Icon={icon}\n"), 1))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use hubba_core::theme;

        #[test]
        fn the_menu_entry_follows_the_theme() {
            let home = std::env::temp_dir().join(format!("hubba-icon-{}", std::process::id()));
            let file = home.join(".local/share/applications/hubba.desktop");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let exe = home.join(".local/bin/hubba");
            let entry = |icon: &str| {
                format!(
                    "[Desktop Entry]\nName=hubba\nExec={}\nIcon={icon}\nTerminal=false\n",
                    exe.display()
                )
            };
            let read = || std::fs::read_to_string(&file).unwrap();
            let fjord = theme::find("fjord").unwrap();
            let png = linux_icon_dir(&home).join("fjord.png");

            std::fs::write(&file, entry("hubba")).unwrap();
            assert!(!update_in(&home, fjord, Path::new("/elsewhere/hubba")).unwrap());
            assert_eq!(read(), entry("hubba"), "another program's entry");
            assert!(!png.exists());

            assert!(update_in(&home, fjord, &exe).unwrap());
            assert_eq!(read(), entry(&png.to_string_lossy()));
            assert!(!update_in(&home, fjord, &exe).unwrap(), "nothing new");
            assert!(png.exists());

            update_in(&home, &theme::HUBBA_DARK, &exe).unwrap();
            assert_eq!(read(), entry("hubba"));

            std::fs::write(&file, entry("my-own-icon")).unwrap();
            update_in(&home, fjord, &exe).unwrap();
            assert_eq!(read(), entry("my-own-icon"), "picked by the person");
            let _ = std::fs::remove_dir_all(&home);
        }
    }
}

/// An `.ico` file with the theme's icon in the sizes Windows asks for.
#[cfg(any(windows, test))]
fn ico(theme: &Theme) -> Option<Vec<u8>> {
    use eframe::icon_data::IconDataExt as _;
    let pictures: Vec<(u32, Vec<u8>)> = [16, 20, 24, 32, 40, 48, 64, 256]
        .into_iter()
        .map(|px| Some((px, picture(theme, px)?.to_png_bytes().ok()?)))
        .collect::<Option<_>>()?;
    let mut head = vec![0, 0, 1, 0]; // reserved, "this is an icon"
    head.extend(u16::try_from(pictures.len()).ok()?.to_le_bytes());
    let mut at = u32::try_from(head.len() + 16 * pictures.len()).ok()?;
    for (px, png) in &pictures {
        let side = u8::try_from(*px).unwrap_or(0); // 0 means 256
        let len = u32::try_from(png.len()).ok()?;
        // Width, height, no colour table, reserved, one plane, 32 bits per pixel.
        head.extend([side, side, 0, 0, 1, 0, 32, 0]);
        head.extend(len.to_le_bytes());
        head.extend(at.to_le_bytes());
        at += len;
    }
    for (_, png) in pictures {
        head.extend(png);
    }
    Some(head)
}

#[cfg(windows)]
mod shortcuts {
    use super::{ico, write_if_new, Path, Theme};
    use std::path::PathBuf;
    use windows::core::{Interface as _, Result, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, STGM_READWRITE,
    };
    use windows::Win32::UI::Shell::{
        IShellLinkW, SHChangeNotify, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_FLUSH,
    };

    /// True if a shortcut was changed.
    pub fn update(theme: &Theme, exe: &Path) -> bool {
        if !crate::uninstall::is_installed_on_windows(exe) {
            return false;
        }
        // In the install folder, so uninstalling removes it.
        let Some(icons) = exe.parent().map(|d| d.join("icons")) else {
            return false;
        };
        let icon = if theme.pictures.icon.is_some() {
            let file = icons.join(format!("{}.ico", theme.id));
            let written = ico(theme).is_some_and(|bytes| match write_if_new(&file, &bytes) {
                Ok(_) => true,
                Err(e) => {
                    eprintln!("hubba: {}: {e}", file.display());
                    false
                }
            });
            if !written {
                return false;
            }
            file
        } else {
            exe.to_path_buf()
        };
        // SAFETY: this thread is hubba's own and uses COM only between these two calls.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return false;
        }
        let mut changed = false;
        for shortcut in own_shortcuts() {
            match set_icon(&shortcut, exe, &icon, &icons) {
                Ok(c) => changed |= c,
                Err(e) => eprintln!("hubba: {}: {e}", shortcut.display()),
            }
        }
        if changed {
            // Or the taskbar shows the old icon until the next login. Tried on Windows 11's
            // taskbar: this, sent at once, always works. SHCNE_UPDATEITEM for the shortcut,
            // or this one a second later, doesn't.
            // SAFETY: this event takes no pointers.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_FLUSH, None, None) };
        }
        // SAFETY: as above; every COM object is gone by now.
        unsafe { CoUninitialize() };
        changed
    }

    /// The Start menu's hubba and everything pinned to the taskbar ([`set_icon`] finds the
    /// one that is hubba).
    fn own_shortcuts() -> Vec<PathBuf> {
        let Some(dirs) = directories::BaseDirs::new() else {
            return Vec::new();
        };
        let microsoft = dirs.config_dir().join("Microsoft");
        let pinned = microsoft.join(r"Internet Explorer\Quick Launch\User Pinned");
        let entries = |dir: PathBuf| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
        };
        let mut found = vec![microsoft.join(r"Windows\Start Menu\Programs\hubba.lnk")];
        found.extend(entries(pinned.join("TaskBar")));
        // Pinned from the running window: Windows makes a folder for each.
        found.extend(entries(pinned.join("ImplicitAppShortcuts")).flat_map(entries));
        found.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")));
        found.retain(|p| p.is_file());
        found
    }

    /// Give one shortcut `icon`, if it starts `exe` and doesn't have an icon the person
    /// picked. True: it was changed.
    fn set_icon(shortcut: &Path, exe: &Path, icon: &Path, icons: &Path) -> Result<bool> {
        let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        let path = HSTRING::from(shortcut);
        let mut text = [0_u16; 1024];
        let read = |text: &[u16]| {
            let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            PathBuf::from(String::from_utf16_lossy(&text[..end]))
        };
        // SAFETY: plain COM calls on objects made here; every pointer outlives its call.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            file.Load(&path, STGM_READWRITE)?;
            link.GetPath(&mut text, std::ptr::null_mut(), 0)?;
            // The same file can be written in two ways (C:\Users\FILIPH~1\...).
            let resolved = |p: &Path| p.canonicalize().unwrap_or_else(|_| lower(p));
            if resolved(&read(&text)) != resolved(exe) {
                return Ok(false);
            }
            text.fill(0);
            let mut index = 0;
            link.GetIconLocation(&mut text, &raw mut index)?;
            let old = lower(&read(&text));
            let same = |p: &Path| old == lower(p);
            let nothing = old.as_os_str().is_empty();
            if same(icon) || (nothing && icon == exe) {
                return Ok(false);
            }
            if !(nothing || same(exe) || old.starts_with(lower(icons))) {
                return Ok(false);
            }
            link.SetIconLocation(&HSTRING::from(icon), 0)?;
            file.Save(&path, true)?;
        }
        Ok(true)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_shortcut_follows_the_theme() {
            let dir = std::env::temp_dir().join(format!("hubba-lnk-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (exe, other) = (dir.join("hubba.exe"), dir.join("other.exe"));
            for f in [&exe, &other] {
                std::fs::write(f, "").unwrap();
            }
            let icons = dir.join("icons");
            let (fjord, folio) = (icons.join("fjord.ico"), icons.join("folio.ico"));
            let shortcut = dir.join("hubba.lnk");
            // SAFETY: plain COM calls, as in `set_icon`.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(&HSTRING::from(exe.as_path())).unwrap();
                let file: IPersistFile = link.cast().unwrap();
                file.Save(&HSTRING::from(shortcut.as_path()), true).unwrap();
            }
            let set = |exe: &Path, icon: &Path| set_icon(&shortcut, exe, icon, &icons).unwrap();
            assert!(!set(&other, &fjord), "another program's shortcut");
            assert!(!set(&exe, &exe), "it has the program's icon already");
            assert!(set(&exe, &fjord));
            assert!(!set(&exe, &fjord), "nothing to change");
            assert!(set(&exe, &folio));
            assert!(set(&exe, &exe), "back to hubba's own");
            assert!(set(&exe, &dir.join("mine.ico")));
            assert!(!set(&exe, &fjord), "picked by the person");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(target_os = "macos")]
mod shortcuts {
    pub fn update(_: &super::Theme, _: &super::Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubba_core::theme;

    #[test]
    fn every_theme_has_an_icon_that_shows_on_any_taskbar() {
        for theme in theme::THEMES {
            assert_eq!(
                theme.pictures.icon.is_none(),
                theme.id == "hubba-dark",
                "{}: only hubba dark wears the program's own",
                theme.id
            );
            for px in [16, 24, 32, 48, 64, 256] {
                let i = picture(theme, px).unwrap();
                assert_eq!((i.width, i.height), (px, px), "{}", theme.id);
                assert_eq!(i.rgba.len(), (px * px * 4) as usize);
                // On a tile of its own: solid just below the letter.
                let below = ((px * 9 / 10 * px + px / 2) * 4 + 3) as usize;
                assert_eq!(i.rgba[below], 255, "{} at {px}", theme.id);
            }
            let tray = tray_picture(theme).unwrap();
            assert_eq!(tray.width, if cfg!(windows) { 32 } else { 64 });
        }
    }

    #[test]
    fn soft_edges_keep_their_colour() {
        // Half of it red, half of it nothing (saved as see-through black).
        let from = IconData {
            rgba: [[255, 0, 0, 255], [0; 4], [255, 0, 0, 255], [0; 4]].concat(),
            width: 2,
            height: 2,
        };
        assert_eq!(shrink(&from, 1).rgba, [255, 0, 0, 128]);
    }

    #[test]
    fn an_ico_file_has_every_size() {
        let bytes = ico(&theme::HUBBA_LIGHT).unwrap();
        assert_eq!(bytes[..6], [0, 0, 1, 0, 8, 0]);
        let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        for i in 0..8 {
            let entry = 6 + 16 * i;
            let (len, at) = (number(entry + 8), number(entry + 12));
            let icon = eframe::icon_data::from_png_bytes(&bytes[at..at + len]).unwrap();
            assert_eq!(icon.width % 256, u32::from(bytes[entry]));
        }
    }
}
