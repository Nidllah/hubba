//! Is a game, a film or a presentation in full screen? Then a quiet notification stays away
//! ([`crate::notify::quietly`]). `false` where it can't be told: macOS and most Wayland
//! desktops keep notifications away from full screen themselves.

#[cfg(windows)]
pub fn now() -> bool {
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    let mut state = 0;
    // SAFETY: writes one number to `state`, which outlives the call.
    let ok = unsafe { SHQueryUserNotificationState(&raw mut state) } >= 0;
    ok && [
        QUNS_BUSY,
        QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    ]
    .contains(&state)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn now() -> bool {
    on_x11().unwrap_or(false)
}

/// Is the active window in full screen? `None` without X11 or an active window.
#[cfg(all(unix, not(target_os = "macos")))]
fn on_x11() -> Option<bool> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let (c, screen) = x11rb::connect(None).ok()?;
    let root = c.setup().roots.get(screen)?.root;
    let atom = |name: &[u8]| Some(c.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let read = |window, name, kind: AtomEnum| -> Option<Vec<u32>> {
        let r = c.get_property(false, window, atom(name)?, kind, 0, 64);
        Some(r.ok()?.reply().ok()?.value32()?.collect())
    };
    let active = *read(root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?.first()?;
    let state = read(active, b"_NET_WM_STATE", AtomEnum::ATOM)?;
    Some(state.contains(&atom(b"_NET_WM_STATE_FULLSCREEN")?))
}

#[cfg(target_os = "macos")]
pub fn now() -> bool {
    false
}
