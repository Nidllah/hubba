//! Starting in the tray without the window showing for a moment (T-223, Linux).
//!
//! eframe shows its window right after the first painted frame, whatever it is told, so
//! hiding it then is one blink too late. But it doesn't paint a window that is minimized,
//! only runs `App::logic`. So the window, before it is shown the first time, says that it
//! is minimized; [`undo`] takes that back when it shall be seen.

use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::wrapper::ConnectionExt as _;

/// Call before the first frame. False if it can't be done (not an X11 window).
pub fn prepare(window: &impl HasWindowHandle) -> bool {
    set(window, true).is_some()
}

/// Call before the window is shown.
pub fn undo(window: &impl HasWindowHandle) {
    let _ = set(window, false);
}

fn set(window: &impl HasWindowHandle, minimized: bool) -> Option<()> {
    let id = match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok()?,
        RawWindowHandle::Xcb(h) => h.window.get(),
        _ => return None,
    };
    let (x, _) = x11rb::connect(None).ok()?;
    let atom = |name: &[u8]| Some(x.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let state = atom(b"_NET_WM_STATE")?;
    if minimized {
        let hidden = atom(b"_NET_WM_STATE_HIDDEN")?;
        x.change_property32(PropMode::REPLACE, id, state, AtomEnum::ATOM, &[hidden])
            .ok()?
            .check()
            .ok()?;
    } else {
        // Waits for the answer, so that it is gone before the window is shown.
        x.delete_property(id, state).ok()?.check().ok()?;
    }
    x.flush().ok()
}
