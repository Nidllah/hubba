//! Replaying input on X11 (Linux Mint) with the XTEST extension, and the screen size
//! (also under Wayland, through Xwayland).

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use super::Wheel;

/// Size of the X screen (all monitors together), in pixels.
pub fn screen() -> Option<(u32, u32)> {
    let (conn, n) = x11rb::connect(None).ok()?;
    let s = conn.setup().roots.get(n)?;
    Some((s.width_in_pixels.into(), s.height_in_pixels.into()))
}

/// The monitors (RandR), in X screen pixels.
pub fn monitors() -> Vec<crate::input::layout::Rect> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let Ok((conn, n)) = x11rb::connect(None) else {
        return Vec::new();
    };
    let Some(root) = conn.setup().roots.get(n).map(|s| s.root) else {
        return Vec::new();
    };
    let Some(reply) = conn
        .randr_get_monitors(root, true)
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return Vec::new();
    };
    reply
        .monitors
        .iter()
        .map(|m| crate::input::layout::Rect {
            x: m.x.into(),
            y: m.y.into(),
            w: m.width.into(),
            h: m.height.into(),
        })
        .collect()
}

pub struct Injector {
    conn: RustConnection,
    root: u32,
    wheel: Wheel,
}

impl Injector {
    pub fn new() -> Result<Self, String> {
        let (conn, n) = x11rb::connect(None).map_err(|e| format!("no X display ({e})"))?;
        let root = conn.setup().roots.get(n).ok_or("no X screen")?.root;
        conn.extension_information(xtest::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .ok_or("the X server has no XTEST extension")?;
        Ok(Self {
            conn,
            root,
            wheel: Wheel::default(),
        })
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        let _ = self
            .conn
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0);
    }

    fn click(&self, button: u8, times: i32) {
        for _ in 0..times {
            self.fake(BUTTON_PRESS_EVENT, button, 0, 0);
            self.fake(BUTTON_RELEASE_EVENT, button, 0, 0);
        }
    }
}

/// Our button numbers (1 left, 2 right, 3 middle, 4 back, 5 forward) as X's.
fn x_button(b: u8) -> u8 {
    match b {
        2 => 3,
        3 => 2,
        4 => 8,
        5 => 9,
        _ => 1,
    }
}

impl super::Injector for Injector {
    fn move_to(&mut self, x: i32, y: i32) {
        let c = |v: i32| v.clamp(0, i32::from(i16::MAX)) as i16;
        self.fake(MOTION_NOTIFY_EVENT, 0, c(x), c(y));
    }

    fn button(&mut self, b: u8, down: bool) {
        let kind = if down {
            BUTTON_PRESS_EVENT
        } else {
            BUTTON_RELEASE_EVENT
        };
        self.fake(kind, x_button(b), 0, 0);
    }

    fn wheel(&mut self, dx: i32, dy: i32) {
        let (nx, ny) = self.wheel.notches(dx, dy);
        // X: 4 up, 5 down, 6 left, 7 right.
        self.click(if ny > 0 { 4 } else { 5 }, ny.abs());
        self.click(if nx > 0 { 7 } else { 6 }, nx.abs());
    }

    fn key(&mut self, code: u16, down: bool, repeat: bool) {
        // X repeats held keys by itself.
        if repeat {
            return;
        }
        let kind = if down {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        // X key codes are evdev codes + 8.
        if let Ok(k) = u8::try_from(code + 8) {
            self.fake(kind, k, 0, 0);
        }
    }

    fn flush(&mut self) {
        let _ = self.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Injector as _;
    use x11rb::protocol::xproto::ConnectionExt as _;

    /// Needs an X display (e.g. `xvfb-run cargo test`); skipped without one.
    #[test]
    fn moves_the_pointer() {
        if std::env::var_os("DISPLAY").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return;
        }
        let _x = crate::input::X_DISPLAY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut inj = Injector::new().unwrap();
        inj.move_to(123, 45);
        inj.flush();
        let r = inj.conn.query_pointer(inj.root).unwrap().reply().unwrap();
        assert_eq!((r.root_x, r.root_y), (123, 45));
        assert!(screen().is_some_and(|(w, h)| w > 0 && h > 0));
    }
}
