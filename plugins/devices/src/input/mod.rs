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
#[cfg(target_os = "linux")]
mod capture_x11;
pub mod keys;
pub mod layout;
#[cfg(target_os = "linux")]
mod uinput;
#[cfg(windows)]
mod win;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub struct Routes {
    pub monitors: Vec<Rect>,
    pub targets: Vec<Target>,
    /// One per target, same order.
    pub links: Vec<LinkTx>,
}

/// Called with a device's id when the mouse goes over to it.
pub type Crossed = Box<dyn Fn(&str) + Send>;

/// The mouse is on another device (the sending side's state).
#[cfg(any(windows, target_os = "linux"))]
struct Away {
    id: String,
    /// Where the pointer is, in this computer's desktop pixels (inside the device's
    /// placed screen).
    at: (i32, i32),
    /// Where the real pointer waits meanwhile.
    parked: (i32, i32),
}

/// What became of the mouse after a move on another device ([`move_away`]).
#[cfg(any(windows, target_os = "linux"))]
#[derive(Debug, PartialEq, Eq)]
enum Moved {
    /// Still on a device (maybe another one now).
    Away,
    /// Back on this computer, here.
    Home((i32, i32)),
    /// The device went away (link down, removed): the mouse is ours again.
    Gone,
}

/// The mouse, on device `away.id`, moved to `to` (desktop pixels): tell the device
/// where it is now, or let it go and tell the next one (and `crossed`).
#[cfg(any(windows, target_os = "linux"))]
fn move_away(
    routes: &std::sync::RwLock<Routes>,
    away: &mut Away,
    to: (i32, i32),
    crossed: &Crossed,
) -> Moved {
    let Ok(r) = routes.read() else {
        return Moved::Gone;
    };
    // The monitor of that device the pointer is on.
    let Some(i) = r
        .targets
        .iter()
        .position(|t| t.id == away.id && t.rect.contains(away.at))
        .or_else(|| r.targets.iter().position(|t| t.id == away.id))
    else {
        return Moved::Gone;
    };
    match layout::step(&r.monitors, &r.targets, i, to) {
        layout::Step::Stay(j, on) => {
            r.links[j].send_input([InputEv::Move { x: on.0, y: on.1 }]);
            let o = r.targets[j].origin;
            away.at = (o.0 + on.0, o.1 + on.1);
        }
        layout::Step::Switch(j, on) => {
            r.links[i].send_input([InputEv::Leave]);
            r.links[j].send_input([InputEv::Move { x: on.0, y: on.1 }]);
            let o = r.targets[j].origin;
            away.at = (o.0 + on.0, o.1 + on.1);
            away.id.clone_from(&r.targets[j].id);
            drop(r);
            crossed(&away.id);
        }
        layout::Step::Home(at) => return Moved::Home(at),
    }
    Moved::Away
}

/// Send to device `id`. `false` if it's gone (link down, removed).
#[cfg(any(windows, target_os = "linux"))]
fn send_to(
    routes: &std::sync::RwLock<Routes>,
    id: &str,
    evs: impl IntoIterator<Item = InputEv>,
) -> bool {
    let Ok(r) = routes.read() else {
        return false;
    };
    match r.targets.iter().position(|t| t.id == id) {
        Some(i) => {
            r.links[i].send_input(evs);
            true
        }
        None => false,
    }
}

/// Where the real pointer waits while the mouse is on another device: the middle of
/// the monitor it left from, where the system never holds it back at an edge.
#[cfg(any(windows, target_os = "linux"))]
fn park_spot(monitors: &[Rect], pt: (i32, i32)) -> (i32, i32) {
    monitors
        .iter()
        .find(|m| m.contains(pt))
        .or(monitors.first())
        .map_or(pt, |m| (m.x + m.w / 2, m.y + m.h / 2))
}

/// Watches this computer's mouse and keyboard while devices are placed next to its
/// screen, and sends them over when the mouse crosses the edge. Stops when dropped.
pub struct Capture {
    #[cfg(windows)]
    _inner: capture_win::Capture,
    #[cfg(target_os = "linux")]
    _inner: capture_x11::Capture,
}

impl Capture {
    /// `None` where we can't capture input (see [`send_blocked`]). `crossed` is told
    /// the device the mouse just went over to (its clipboard goes along).
    pub fn start(
        routes: std::sync::Arc<std::sync::RwLock<Routes>>,
        crossed: Crossed,
    ) -> Option<Self> {
        if send_blocked().is_some() {
            return None;
        }
        #[cfg(windows)]
        {
            Some(Self {
                _inner: capture_win::Capture::start(routes, crossed)?,
            })
        }
        #[cfg(target_os = "linux")]
        {
            Some(Self {
                _inner: capture_x11::Capture::start(routes, crossed)?,
            })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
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
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    {
        let mut m = x11::monitors();
        m.sort_by_key(|r| (r.x, r.y));
        m
    }
    #[cfg(any(target_os = "macos", target_os = "android"))]
    {
        Vec::new()
    }
}

/// Why the mouse can't go over to other devices from this computer, in words for the
/// person; `None` if it can.
#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(
        clippy::unnecessary_wraps,
        reason = "always a reason here, never elsewhere"
    )
)]
pub fn send_blocked() -> Option<&'static str> {
    #[cfg(windows)]
    {
        None
    }
    #[cfg(target_os = "linux")]
    {
        linux_send_blocked(
            |k| std::env::var(k).ok().filter(|v| !v.is_empty()),
            steam_deck(),
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Some("Moving the mouse over to your devices works from Windows and Linux so far.")
    }
}

#[cfg(target_os = "linux")]
fn linux_send_blocked(env: impl Fn(&str) -> Option<String>, deck: bool) -> Option<&'static str> {
    if deck {
        // Filip's call: the Deck is a screen you reach from a real desk, never the
        // other way round.
        Some("A Steam Deck only receives: move the mouse over to it from another computer.")
    } else if env("WAYLAND_DISPLAY").is_some()
        || env("XDG_SESSION_TYPE").is_some_and(|t| t.eq_ignore_ascii_case("wayland"))
    {
        Some(
            "Moving the mouse over to your devices needs an X11 session here: Wayland \
             doesn't let programs follow the mouse. Other devices can still control this one.",
        )
    } else if env("DISPLAY").is_none() {
        Some("Moving the mouse over to your devices needs a desktop session (X11).")
    } else {
        None
    }
}

/// Whether this is a Steam Deck (or another Valve handheld running SteamOS).
#[cfg(target_os = "linux")]
fn steam_deck() -> bool {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    read("/sys/class/dmi/id/sys_vendor").trim() == "Valve"
        || read("/etc/os-release")
            .lines()
            .any(|l| l.trim() == "ID=steamos" || l.trim() == "ID=\"steamos\"")
}

/// Tests that use the X display (under `xvfb-run`) take turns: they all move its one
/// pointer.
#[cfg(all(test, unix, not(any(target_os = "macos", target_os = "android"))))]
pub static X_DISPLAY: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What the link threads hand to the input thread.
pub enum InputIn {
    Events(String, Vec<InputEv>),
    /// The link to this device went down.
    Gone(String),
    /// Let go of everything and end the thread.
    Stop,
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

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn platform_screen() -> Option<(u32, u32)> {
    // Under Wayland this is Xwayland's screen, which covers every monitor too.
    x11::screen()
}

#[cfg(any(target_os = "macos", target_os = "android"))]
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

/// Run the input thread until [`InputIn::Stop`]. `problem` is told (once) when events
/// can't be replayed here.
pub fn run(rx: Receiver<InputIn>, problem: impl Fn(String)) {
    let mut r = Replayer::default();
    let mut injector: Option<Box<dyn Injector>> = None;
    let mut failed = false;
    loop {
        // Only something held down needs looking after (see `check_stuck`).
        let next = if r.holding() {
            rx.recv_timeout(Duration::from_millis(500))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match next {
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
            Ok(InputIn::Stop) | Err(RecvTimeoutError::Disconnected) => break,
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

    /// Some key or button is down.
    fn holding(&self) -> bool {
        !self.keys.is_empty() || !self.buttons.is_empty()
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

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_sends_from_x11_only_and_never_from_a_deck() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                vars.iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert_eq!(linux_send_blocked(env(&[("DISPLAY", ":0")]), false), None);
        assert!(linux_send_blocked(env(&[("DISPLAY", ":0")]), true)
            .is_some_and(|w| w.contains("Steam Deck")));
        for wayland in [
            &[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")][..],
            &[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "wayland")][..],
        ] {
            assert!(linux_send_blocked(env(wayland), false).is_some_and(|w| w.contains("Wayland")));
        }
        assert!(linux_send_blocked(env(&[]), false).is_some());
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
