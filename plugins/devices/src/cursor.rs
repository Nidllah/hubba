//! Where the mouse is while files are dragged over the window.
//!
//! During a file drag the window gets no mouse moves (winit only says "a file is
//! hovering"), so egui doesn't know which device card is under the pointer. We ask the
//! system instead. Where that isn't possible (Wayland, macOS) this returns `None` and
//! the page falls back to asking which device to send to.

use hubba_core::egui;

/// The pointer in window coordinates (egui points), if the system can tell us.
pub fn pointer_in_window(ctx: &egui::Context) -> Option<egui::Pos2> {
    let (x, y) = screen_px()?;
    let inner = ctx.input(|i| i.viewport().inner_rect)?;
    let ppp = ctx.pixels_per_point();
    Some(egui::pos2(x as f32 / ppp, y as f32 / ppp) - inner.min.to_vec2())
}

#[cfg(windows)]
fn screen_px() -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: GetCursorPos only writes to the POINT we pass.
    (unsafe { GetCursorPos(&raw mut pt) } != 0).then_some((pt.x, pt.y))
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn screen_px() -> Option<(i32, i32)> {
    use std::sync::{Mutex, OnceLock};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;
    use x11rb::rust_connection::RustConnection;
    static X: OnceLock<Option<Mutex<(RustConnection, u32)>>> = OnceLock::new();

    // A native Wayland window: X can't see the pointer there.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return None;
    }
    let x = X.get_or_init(|| {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        Some(Mutex::new((conn, root)))
    });
    let guard = x.as_ref()?.lock().ok()?;
    let (conn, root) = &*guard;
    let r = conn.query_pointer(*root).ok()?.reply().ok()?;
    Some((r.root_x.into(), r.root_y.into()))
}

#[cfg(any(target_os = "macos", target_os = "android"))]
fn screen_px() -> Option<(i32, i32)> {
    None
}
