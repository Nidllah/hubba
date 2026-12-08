//! Sharing one mouse and keyboard between computers (move the mouse over the screen
//! edge and it goes on on the device next to it).
//!
//! This part is the receiving side: a paired device sends [`InputEv`]s
//! ([`Msg::Input`](crate::wire::Msg::Input)) and we replay them here, as if they came
//! from a mouse and keyboard plugged into this computer.
//!
//! - Windows: `SendInput`.
//! - Linux on X11 (Linux Mint): the XTEST extension.
//! - Linux on Wayland (Steam Deck desktop mode, KDE Plasma): a virtual mouse and keyboard
//!   made with `/dev/uinput`. Wayland lets no program move the pointer, but the system
//!   treats a uinput device like a real one. `/dev/uinput` is usable without root where
//!   Steam is installed (its udev rule); otherwise it needs a udev rule (see
//!   [`uinput`]).
//!
//! Events skip the service thread: the link hands them straight to the thread here, so
//! nothing slower (saving, redrawing) sits between the network and the pointer.
//! Whatever is still held down is let go when the sender says [`InputEv::Leave`], when
//! the link drops, or after [`STUCK_AFTER`] without events.

#[cfg(windows)]
mod capture_win;
pub mod keys;
pub mod layout;
#[cfg(target_os = "linux")]
mod uinput;
#[cfg(windows)]
mod win;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::link::LinkTx;
use crate::wire::{InputEv, Screen};
use layout::{Rect, Target};

/// Let go of held keys and buttons after this long without events from the sender
/// (it may have crashed or lost its network without saying goodbye).
pub const STUCK_AFTER: Duration = Duration::from_secs(10);
/// Most events taken from one message (a mouse move every millisecond for a while is
/// far fewer).
pub const MAX_EVENTS: usize = 512;

/// Replays events on this computer.
pub trait Injector: Send {
    fn move_to(&mut self, x: i32, y: i32);
    fn button(&mut self, b: u8, down: bool);
    fn wheel(&mut self, dx: i32, dy: i32);
    /// `repeat`: the key is already down and this is the sender's auto-repeat.
    fn key(&mut self, code: u16, down: bool, repeat: bool);
    /// Called after each batch of events.
    fn flush(&mut self) {}
}

/// Turns scroll amounts (120 per notch, maybe in smaller steps from a touchpad) into
/// whole notches, for systems that only scroll in notches.
#[derive(Default)]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
pub struct Wheel {
    x: i32,
    y: i32,
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
impl Wheel {
    pub fn notches(&mut self, dx: i32, dy: i32) -> (i32, i32) {
        self.x += dx;
        self.y += dy;
        let (nx, ny) = (self.x / 120, self.y / 120);
        self.x -= nx * 120;
        self.y -= ny * 120;
        (nx, ny)
    }
}

/// What the sending side needs to know, kept up to date by the service: this
/// computer's monitors, the devices the mouse can go to, and their links.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Routes {
    pub monitors: Vec<Rect>,
    pub targets: Vec<Target>,
    /// One per target, same order.
    pub links: Vec<LinkTx>,
}

/// Called with a device's id when the mouse goes over to it.
pub type Crossed = Box<dyn Fn(&str) + Send>;

/// Watches this computer's mouse and keyboard while devices are placed next to its
/// screen, and sends them over when the mouse crosses the edge. Stops when dropped.
pub struct Capture {
    #[cfg(windows)]
    _inner: capture_win::Capture,
}

impl Capture {
    /// `None` where we can't (yet) capture input. `crossed` is told the device the
    /// mouse just went over to (its clipboard goes along).
    pub fn start(
        routes: std::sync::Arc<std::sync::RwLock<Routes>>,
        crossed: Crossed,
    ) -> Option<Self> {
        #[cfg(windows)]
        {
            Some(Self {
                _inner: capture_win::Capture::start(routes, crossed)?,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (routes, crossed);
            None
        }
    }
}

/// This computer's monitors, in desktop pixels, left to right.
pub fn monitors() -> Vec<Rect> {
    #[cfg(windows)]
    {
        let mut m = capture_win::monitors();
        m.sort_by_key(|r| (r.x, r.y));
        m
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut m = x11::monitors();
        m.sort_by_key(|r| (r.x, r.y));
        m
    }
    #[cfg(target_os = "macos")]
    {
        Vec::new()
    }
}

/// Whether moving the mouse over to other devices works from this computer yet.
pub const CAN_SEND: bool = cfg!(windows);

/// What the link threads hand to the input thread.
pub enum InputIn {
    Events(String, Vec<InputEv>),
    /// The link to this device went down.
    Gone(String),
}

/// This computer's desktop (all monitors together), if paired devices could control it.
pub fn screen() -> Option<Screen> {
    let (w, h) = platform_screen()?;
    (w > 0 && h > 0).then_some(Screen { w, h })
}

#[cfg(windows)]
fn platform_screen() -> Option<(u32, u32)> {
    win::screen()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_screen() -> Option<(u32, u32)> {
    // Under Wayland this is Xwayland's screen, which covers every monitor too.
    x11::screen()
}

#[cfg(target_os = "macos")]
fn platform_screen() -> Option<(u32, u32)> {
    None
}

fn open_injector() -> Result<Box<dyn Injector>, String> {
    #[cfg(windows)]
    {
        Ok(Box::new(win::Injector::new()?))
    }
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let screen = screen().ok_or("can't tell how big the screen is")?;
        if !wayland {
            if let Ok(x) = x11::Injector::new() {
                return Ok(Box::new(x));
            }
        }
        match uinput::Injector::new(screen) {
            Ok(u) => Ok(Box::new(u)),
            Err(e) if wayland => Err(e),
            Err(_) => Ok(Box::new(x11::Injector::new()?)),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err("controlling this computer from another one isn't supported here yet".into())
    }
}

/// Run the input thread until `stopped`. `problem` is told (once) when events can't be
/// replayed here.
pub fn run(rx: Receiver<InputIn>, stopped: impl Fn() -> bool, problem: impl Fn(String)) {
    let mut r = Replayer::default();
    let mut injector: Option<Box<dyn Injector>> = None;
    let mut failed = false;
    loop {
        if stopped() {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(InputIn::Events(peer, evs)) => {
                if injector.is_none() && !failed {
                    match open_injector() {
                        Ok(i) => injector = Some(i),
                        Err(e) => {
                            failed = true;
                            problem(format!("Other devices can't control this one: {e}"));
                        }
                    }
                }
                if let Some(inj) = injector.as_deref_mut() {
                    r.apply(inj, &peer, &evs);
                }
            }
            Ok(InputIn::Gone(peer)) => {
                if let Some(inj) = injector.as_deref_mut() {
                    r.gone(inj, &peer);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if let Some(inj) = injector.as_deref_mut() {
            r.check_stuck(inj);
        }
    }
    if let Some(inj) = injector.as_deref_mut() {
        r.release_all(inj);
    }
}

/// Keeps track of what is held down, so it can always be let go.
#[derive(Default)]
pub struct Replayer {
    keys: BTreeSet<u16>,
    buttons: BTreeSet<u8>,
    /// The device that sent the last events.
    from: Option<String>,
    last: Option<Instant>,
}

impl Replayer {
    pub fn apply(&mut self, inj: &mut dyn Injector, peer: &str, evs: &[InputEv]) {
        if self.from.as_deref() != Some(peer) {
            // Someone else took over: don't leave their keys stuck.
            self.release_all(inj);
            self.from = Some(peer.to_owned());
        }
        self.last = Some(Instant::now());
        for ev in evs.iter().take(MAX_EVENTS) {
            match *ev {
                InputEv::Move { x, y } => inj.move_to(x, y),
                InputEv::Button { b, down } if (1..=5).contains(&b) => {
                    let changed = if down {
                        self.buttons.insert(b)
                    } else {
                        self.buttons.remove(&b)
                    };
                    if changed {
                        inj.button(b, down);
                    }
                }
                InputEv::Wheel { dx, dy } => {
                    inj.wheel(dx.clamp(-12_000, 12_000), dy.clamp(-12_000, 12_000));
                }
                InputEv::Key { code, down } if keys::valid(code) => {
                    if down {
                        let repeat = !self.keys.insert(code);
                        inj.key(code, true, repeat);
                    } else if self.keys.remove(&code) {
                        inj.key(code, false, false);
                    }
                }
                InputEv::Leave => self.release_all(inj),
                _ => {}
            }
        }
        inj.flush();
    }

    pub fn gone(&mut self, inj: &mut dyn Injector, peer: &str) {
        if self.from.as_deref() == Some(peer) {
            self.release_all(inj);
            self.from = None;
        }
    }

    pub fn check_stuck(&mut self, inj: &mut dyn Injector) {
        if self.last.is_some_and(|t| t.elapsed() > STUCK_AFTER) {
            self.release_all(inj);
            self.last = None;
        }
    }

    pub fn release_all(&mut self, inj: &mut dyn Injector) {
        for code in std::mem::take(&mut self.keys).into_iter().rev() {
            inj.key(code, false, false);
        }
        for b in std::mem::take(&mut self.buttons) {
            inj.button(b, false);
        }
        inj.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<String>);

    impl Injector for Fake {
        fn move_to(&mut self, x: i32, y: i32) {
            self.0.push(format!("move {x} {y}"));
        }
        fn button(&mut self, b: u8, down: bool) {
            self.0.push(format!("button {b} {down}"));
        }
        fn wheel(&mut self, dx: i32, dy: i32) {
            self.0.push(format!("wheel {dx} {dy}"));
        }
        fn key(&mut self, code: u16, down: bool, repeat: bool) {
            self.0.push(format!("key {code} {down} {repeat}"));
        }
    }

    #[test]
    fn replays_and_lets_go() {
        let mut r = Replayer::default();
        let mut f = Fake::default();
        r.apply(
            &mut f,
            "pc",
            &[
                InputEv::Move { x: 5, y: 6 },
                InputEv::Key {
                    code: 29,
                    down: true,
                },
                InputEv::Key {
                    code: 46,
                    down: true,
                },
                InputEv::Key {
                    code: 46,
                    down: true,
                },
                InputEv::Button { b: 1, down: true },
                InputEv::Key {
                    code: 46,
                    down: false,
                },
                // Not held: ignored.
                InputEv::Key {
                    code: 30,
                    down: false,
                },
                InputEv::Button { b: 9, down: true },
                InputEv::Unknown,
            ],
        );
        assert_eq!(
            f.0,
            [
                "move 5 6",
                "key 29 true false",
                "key 46 true false",
                "key 46 true true",
                "button 1 true",
                "key 46 false false",
            ]
        );
        f.0.clear();
        // Another device's link going down doesn't matter; ours does.
        r.gone(&mut f, "laptop");
        assert_eq!(f.0, [] as [std::string::String; 0]);
        r.gone(&mut f, "pc");
        assert_eq!(f.0, ["key 29 false false", "button 1 false"]);
    }

    #[test]
    fn wheel_notches_keep_the_rest() {
        let mut w = Wheel::default();
        assert_eq!(w.notches(0, 240), (0, 2));
        assert_eq!(w.notches(60, 60), (0, 0));
        assert_eq!(w.notches(60, -180), (1, -1));
        assert_eq!(w.notches(0, 0), (0, 0));
    }

    #[test]
    fn leave_and_takeover_release_everything() {
        let mut r = Replayer::default();
        let mut f = Fake::default();
        r.apply(
            &mut f,
            "pc",
            &[InputEv::Key {
                code: 42,
                down: true,
            }],
        );
        r.apply(&mut f, "pc", &[InputEv::Leave]);
        r.apply(
            &mut f,
            "pc",
            &[InputEv::Key {
                code: 56,
                down: true,
            }],
        );
        r.apply(&mut f, "laptop", &[InputEv::Wheel { dx: 0, dy: 120 }]);
        assert_eq!(
            f.0,
            [
                "key 42 true false",
                "key 42 false false",
                "key 56 true false",
                "key 56 false false",
                "wheel 0 120",
            ]
        );
    }
}
