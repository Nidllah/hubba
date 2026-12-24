//! The computer's own "less movement" setting: Windows' *Animation effects*, macOS'
//! *Reduce motion*, and the same in Linux desktops. hubba follows it (`theme::still`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use hubba_core::{egui, theme};

/// Asks when hubba starts and each time its window is chosen again, so a change in the
/// computer's settings shows right after. Asking can take a while on Linux, so never here.
#[derive(Default)]
pub struct Motion {
    less: Arc<AtomicBool>,
    asking: Arc<AtomicBool>,
    focused: bool,
}

impl Motion {
    /// Once per frame.
    pub fn follow(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused && !self.asking.swap(true, Ordering::Relaxed) {
            let (less, asking, ctx) = (self.less.clone(), self.asking.clone(), ctx.clone());
            std::thread::spawn(move || {
                let now = less_motion();
                if less.swap(now, Ordering::Relaxed) != now {
                    ctx.request_repaint();
                }
                asking.store(false, Ordering::Relaxed);
            });
        }
        self.focused = focused;
        let less = self.less.load(Ordering::Relaxed);
        if theme::still(ctx) != less {
            theme::set_still(ctx, less);
        }
    }
}

#[cfg(windows)]
fn less_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    };
    let mut animations: i32 = 1;
    // SAFETY: this question writes one BOOL (an i32) to the address given, which lives
    // until the call returns.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animations).cast(),
            0,
        )
    };
    ok != 0 && animations == 0
}

/// The desktop answers through the portal (GNOME, KDE, Cinnamon…). No answer: no.
#[cfg(target_os = "linux")]
fn less_motion() -> bool {
    use zbus::zvariant::{OwnedValue, Value};
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    let ask = |space: &str, key: &str| -> Option<OwnedValue> {
        let answer = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "Read",
                &(space, key),
            )
            .ok()?;
        answer.body().deserialize().ok()
    };
    let new = ask("org.freedesktop.appearance", "reduced-motion");
    if let Some(Value::U32(less)) = new.as_ref().map(|v| inside(v)) {
        if *less == 1 {
            return true;
        }
    }
    // Desktops from before that one.
    let old = ask("org.gnome.desktop.interface", "enable-animations");
    matches!(old.as_ref().map(|v| inside(v)), Some(Value::Bool(false)))
}

/// `Read` wraps its answer once more than it says.
#[cfg(target_os = "linux")]
fn inside<'a>(v: &'a zbus::zvariant::Value<'a>) -> &'a zbus::zvariant::Value<'a> {
    use zbus::zvariant::Value;
    match v {
        Value::Value(v) => inside(v),
        v => v,
    }
}

#[cfg(target_os = "macos")]
fn less_motion() -> bool {
    std::process::Command::new("/usr/bin/defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .is_ok_and(|o| o.stdout.trim_ascii() == b"1")
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn less_motion() -> bool {
    false
}
