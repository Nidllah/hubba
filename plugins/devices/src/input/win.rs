//! Replaying input on Windows with `SendInput`.
//!
//! Windows doesn't let replayed input reach programs running as administrator (or the
//! sign-in and UAC screens) unless hubba runs as administrator too; that's a Windows
//! rule, the same for every tool like this.

use std::mem::size_of;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, VK_PAUSE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
};

use super::keys;

/// Marks input we replayed, so our own keyboard/mouse hook can tell it from the real
/// mouse and keyboard ("hubb").
pub const REPLAYED: usize = 0x6875_6262;

/// The whole desktop (every monitor), in pixels.
pub fn screen() -> Option<(u32, u32)> {
    // SAFETY: plain query, no pointers.
    let (w, h) = unsafe {
        (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?))
}

pub struct Injector {
    /// Desktop size when we started; refreshed now and then (monitors come and go).
    w: i32,
    h: i32,
    moves: u32,
}

impl Injector {
    pub fn new() -> Result<Self, String> {
        let (w, h) = screen().ok_or("can't tell how big the screen is")?;
        Ok(Self {
            w: w as i32,
            h: h as i32,
            moves: 0,
        })
    }

    fn mouse(flags: u32, data: i32, dx: i32, dy: i32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data as _,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: REPLAYED,
                },
            },
        };
        send(&input);
    }

    fn keyboard(vk: u16, scan: u16, flags: u32) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: REPLAYED,
                },
            },
        };
        send(&input);
    }
}

fn send(input: &INPUT) {
    // SAFETY: one fully initialised INPUT.
    unsafe { SendInput(1, input, size_of::<INPUT>() as i32) };
}

/// A position on the desktop as Windows' absolute mouse units (0..=65535 across it).
fn normalized(v: i32, size: i32) -> i32 {
    if size <= 1 {
        return 0;
    }
    ((i64::from(v.clamp(0, size - 1)) * 65535 + (i64::from(size) - 1) / 2) / (i64::from(size) - 1))
        as i32
}

impl super::Injector for Injector {
    fn move_to(&mut self, x: i32, y: i32) {
        self.moves = self.moves.wrapping_add(1);
        if self.moves.is_multiple_of(500) {
            if let Some((w, h)) = screen() {
                self.w = w as i32;
                self.h = h as i32;
            }
        }
        Self::mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            0,
            normalized(x, self.w),
            normalized(y, self.h),
        );
    }

    fn button(&mut self, b: u8, down: bool) {
        let (flags, data) = match (b, down) {
            (1, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (1, false) => (MOUSEEVENTF_LEFTUP, 0),
            (2, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (2, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (3, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (3, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            // XBUTTON1 = back, XBUTTON2 = forward.
            (4, true) => (MOUSEEVENTF_XDOWN, 1),
            (4, false) => (MOUSEEVENTF_XUP, 1),
            (5, true) => (MOUSEEVENTF_XDOWN, 2),
            (5, false) => (MOUSEEVENTF_XUP, 2),
            _ => return,
        };
        Self::mouse(flags, data, 0, 0);
    }

    fn wheel(&mut self, dx: i32, dy: i32) {
        if dy != 0 {
            Self::mouse(MOUSEEVENTF_WHEEL, dy, 0, 0);
        }
        if dx != 0 {
            Self::mouse(MOUSEEVENTF_HWHEEL, dx, 0, 0);
        }
    }

    fn key(&mut self, code: u16, down: bool, _repeat: bool) {
        // Windows doesn't repeat replayed keys by itself, so repeats are passed on.
        let up = if down { 0 } else { KEYEVENTF_KEYUP };
        match keys::to_windows(code) {
            Some((scan, extended)) => {
                let ext = if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
                Self::keyboard(0, scan, KEYEVENTF_SCANCODE | ext | up);
            }
            None if code == keys::KEY_PAUSE => Self::keyboard(VK_PAUSE, 0, up),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalized;

    #[test]
    fn absolute_units() {
        assert_eq!(normalized(0, 1920), 0);
        assert_eq!(normalized(1919, 1920), 65535);
        assert_eq!(normalized(5000, 1920), 65535);
        assert_eq!(normalized(-3, 1920), 0);
        assert_eq!(normalized(960, 1920), 32785);
    }
}
