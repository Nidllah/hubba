//! The clipboard thread: watches this computer's clipboard while a connected device
//! wants to know about it, and sets it when another device copies. Everyone else asks it
//! through [`ClipReq`]. While nobody shares the clipboard it just waits for a request.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use hubba_core::sync::hash64;

use crate::service::{Event, Shared};

/// Requests to the clipboard thread.
pub enum ClipReq {
    /// Start or stop telling about new texts ([`Event::Clipboard`]).
    Watch(bool),
    /// Put text on the local clipboard (it came from another device).
    Set(String),
    /// Read the local clipboard and send it along with the mouse (see
    /// [`Event::MouseCrossed`]).
    Follow(String),
    /// Read the local clipboard now and send it to this device.
    SendTo(String),
}

/// How often the clipboard is looked at while it is watched.
const LOOK_EVERY: Duration = Duration::from_millis(400);

/// Runs until the service drops its side of `requests`.
pub fn run(shared: &Arc<Shared>, requests: &Receiver<ClipReq>) {
    let tell = |ev: Event| {
        let _ = shared.events.send(ev);
    };
    let mut cb = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(e) => {
            tell(Event::Problem(format!(
                "The clipboard is not available: {e}"
            )));
            return;
        }
    };
    // Don't send whatever happens to be on the clipboard at startup. Only the hash is
    // kept: what was copied can be big.
    let hash = |text: &str| hash64(text.as_bytes());
    let mut last = hash(&cb.get_text().unwrap_or_default());
    let mut watching: Option<Changes> = None;
    let mut seen = None;
    loop {
        let next = if watching.is_some() {
            requests.recv_timeout(LOOK_EVERY)
        } else {
            requests.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match next {
            Ok(ClipReq::Watch(on)) => {
                if on != watching.is_some() {
                    watching = on.then(Changes::new);
                    seen = None;
                }
                continue;
            }
            Ok(ClipReq::Set(text)) => {
                let new = hash(&text);
                if cb.set_text(text).is_ok() {
                    last = new;
                }
                continue;
            }
            Ok(ClipReq::SendTo(peer)) => {
                tell(Event::ClipboardFor(peer, cb.get_text().unwrap_or_default()));
                continue;
            }
            Ok(ClipReq::Follow(peer)) => {
                let text = cb.get_text().unwrap_or_default();
                tell(Event::ClipboardFollows(peer, text));
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Where the system counts clipboard changes, only read it when it changed.
        let count = watching.as_mut().and_then(Changes::count);
        if count.is_some() && count == seen {
            continue;
        }
        match cb.get_text() {
            Ok(text) => {
                seen = count;
                let new = hash(&text);
                if new != last {
                    last = new;
                    tell(Event::Clipboard(text));
                }
            }
            // A picture, or nothing.
            Err(arboard::Error::ContentNotAvailable) => seen = count,
            // Another program is busy with it: try again next time.
            Err(_) => {}
        }
    }
}

/// Counts the changes of the clipboard. Asking costs next to nothing, while reading the
/// text copies it all (T-74): on Windows other programs can't use the clipboard for that
/// moment, and on Linux the program it was copied in has to hand it over again.
struct Changes {
    #[cfg(all(unix, not(target_os = "macos")))]
    x11: Option<x11::Watch>,
}

impl Changes {
    fn new() -> Self {
        Self {
            #[cfg(all(unix, not(target_os = "macos")))]
            x11: x11::Watch::open(),
        }
    }

    /// A number that is another one after every change. `None`: can't tell.
    #[cfg(windows)]
    #[expect(
        clippy::unnecessary_wraps,
        clippy::unused_self,
        reason = "the other systems need them"
    )]
    fn count(&mut self) -> Option<u64> {
        // SAFETY: plain query without arguments.
        let n = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        Some(n.into())
    }

    #[cfg(target_os = "macos")]
    #[expect(
        clippy::unnecessary_wraps,
        clippy::unused_self,
        reason = "the other systems need them"
    )]
    fn count(&mut self) -> Option<u64> {
        let n = objc2_app_kit::NSPasteboard::generalPasteboard().changeCount();
        Some(n.cast_unsigned() as u64)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn count(&mut self) -> Option<u64> {
        let n = self.x11.as_mut()?.count();
        if n.is_none() {
            self.x11 = None;
        }
        n
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod x11 {
    //! X tells who asks (the XFixes extension) every time a program copies something.

    use x11rb::connection::Connection;
    use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::protocol::Event;
    use x11rb::rust_connection::RustConnection;

    pub struct Watch {
        conn: RustConnection,
        changes: u64,
    }

    impl Watch {
        /// `None` without X. Under Wayland the clipboard isn't X's.
        pub fn open() -> Option<Self> {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                return None;
            }
            let (conn, n) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(n)?.root;
            conn.xfixes_query_version(5, 0).ok()?.reply().ok()?;
            let clipboard = conn.intern_atom(false, b"CLIPBOARD").ok()?;
            let clipboard = clipboard.reply().ok()?.atom;
            let all = SelectionEventMask::SET_SELECTION_OWNER
                | SelectionEventMask::SELECTION_WINDOW_DESTROY
                | SelectionEventMask::SELECTION_CLIENT_CLOSE;
            conn.xfixes_select_selection_input(root, clipboard, all)
                .ok()?
                .check()
                .ok()?;
            Some(Self { conn, changes: 0 })
        }

        /// `None` once X is gone.
        pub fn count(&mut self) -> Option<u64> {
            while let Some(ev) = self.conn.poll_for_event().ok()? {
                if matches!(ev, Event::XfixesSelectionNotify(_)) {
                    self.changes += 1;
                }
            }
            Some(self.changes)
        }
    }

    #[cfg(test)]
    mod tests {
        /// Needs an X display (e.g. `xvfb-run cargo test`); skipped without one.
        #[test]
        fn counts_every_copy() {
            if std::env::var_os("DISPLAY").is_none()
                || std::env::var_os("WAYLAND_DISPLAY").is_some()
            {
                return;
            }
            let mut w = super::Watch::open().unwrap();
            let start = w.count().unwrap();
            assert_eq!(w.count(), Some(start));
            let mut cb = arboard::Clipboard::new().unwrap();
            for n in 1..=2 {
                cb.set_text(format!("copy {n}")).unwrap();
                let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while w.count() < Some(start + n) {
                    assert!(std::time::Instant::now() < until, "copy {n} not counted");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
    }
}
