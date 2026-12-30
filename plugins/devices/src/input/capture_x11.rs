//! Sending this Linux computer's mouse and keyboard to another device, on X11 (Linux
//! Mint).
//!
//! A thread with its own X connection follows the mouse through XInput 2 *raw motion*:
//! events that come straight from the mouse or touchpad, also while the pointer is held
//! at the edge of the screen, and only while it moves (an idle mouse costs nothing).
//! After each burst of them it asks X once where the pointer is, and whether that, with
//! the direction the mouse moved, leaves the monitors onto a device's screen (see
//! [`layout`](super::layout)).
//!
//! While the mouse is on another device, hubba grabs the pointer and the keyboard (as an
//! open menu does), so this computer's programs get nothing: every movement, click,
//! scroll and key goes to the device instead. Movement is measured from raw motion; the
//! real pointer waits in the middle of the monitor it left from.
//!
//! The way back, besides moving back over the edge: **Ctrl+Alt+Del** brings the mouse
//! and keyboard home (it isn't passed on), as on Windows. After the laptop was asleep
//! (lid closed) they come home too, so the screen lock can take the keyboard (it keeps
//! trying for a few seconds).
//!
//! Input that hubba itself replays here (XTEST, the uinput device) never crosses over:
//! only real pointing devices count.
//!
//! Wayland lets no program follow or grab the mouse, so there the mouse can't leave;
//! see [`send_blocked`](super::send_blocked).

use std::collections::{HashMap, HashSet};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::sync::{mpsc, Arc, RwLock};
use std::thread::JoinHandle;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::ConnectionError;
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    ButtonPressEvent, ConnectionExt as _, EventMask, GrabMode, GrabStatus, KeyButMask,
    KeyPressEvent, Window,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, NONE};

use super::{keys, move_away, park_spot, send_to, Away, Crossed, Moved, Routes};
use crate::wire::InputEv;

/// XInput 2 "all devices" (each real mouse, not only the pointer they move together).
const ALL_DEVICES: u16 = 0;

/// How often, while the mouse is away, we check whether this computer was asleep.
const WATCH_EVERY_MS: i32 = 500;
/// More time than this passing while the clock that stops in sleep stands still means
/// the computer was asleep.
const SLEPT_MS: i128 = 2_000;

/// evdev codes of the keys that make Ctrl+Alt+Del.
const KEY_LEFTCTRL: u16 = 29;
const KEY_RIGHTCTRL: u16 = 97;
const KEY_LEFTALT: u16 = 56;
const KEY_RIGHTALT: u16 = 100;
const KEY_DELETE: u16 = 111;

pub struct Capture {
    /// Dropping this end wakes the thread and ends it.
    stop: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start(routes: Arc<RwLock<Routes>>, crossed: Crossed) -> Option<Self> {
        #[cfg(test)]
        let every_device = tests::EVERY_DEVICE.load(std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(test))]
        let every_device = false;
        Self::start_with(routes, crossed, every_device)
    }

    /// `every_device`: count XTEST's movement as a mouse's too (only tests do, as they
    /// have no other mouse to move).
    fn start_with(
        routes: Arc<RwLock<Routes>>,
        crossed: Crossed,
        every_device: bool,
    ) -> Option<Self> {
        let (stop, stopped) = UnixStream::pair().ok()?;
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hubba-capture".into())
            .spawn(move || match Watcher::open(routes, crossed) {
                Ok(mut w) => {
                    w.every_device = every_device;
                    let _ = tx.send(true);
                    w.run(&stopped);
                }
                Err(e) => {
                    eprintln!("hubba devices: can't follow the mouse ({e})");
                    let _ = tx.send(false);
                }
            })
            .ok()?;
        if rx.recv() == Ok(true) {
            Some(Self {
                stop: Some(stop),
                thread: Some(thread),
            })
        } else {
            let _ = thread.join();
            None
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Raw mouse movement since it was last looked at.
#[derive(Default)]
struct Motion {
    dx: f64,
    dy: f64,
    any: bool,
}

struct Watcher {
    /// Follows the mouse (raw motion) and asks where the pointer is.
    conn: RustConnection,
    /// Holds the grab while the mouse is away, and gets the clicks and keys meanwhile.
    /// X sends no raw motion to the program holding a grab, so that is another
    /// connection.
    grabber: RustConnection,
    root: Window,
    routes: Arc<RwLock<Routes>>,
    crossed: Crossed,
    away: Option<Away>,
    /// Movement not handled yet (handled after each burst of events, and before any
    /// click or key so they happen where the pointer is).
    motion: Motion,
    /// What is left over after whole pixels went to the device.
    frac: (f64, f64),
    /// Input devices by id: whether their movement is a real mouse or touchpad's.
    mice: HashMap<u16, bool>,
    /// Count every device as a mouse (see [`Capture::start_with`]).
    every_device: bool,
    /// X key codes held when the mouse left; their auto-repeat and release stay here.
    held_home: HashSet<u8>,
    /// Keys (evdev codes) held on the device, for Ctrl+Alt+Del.
    held: HashSet<u16>,
    /// Both clocks when the mouse went away or we last looked (see [`slept`]).
    clocks: (i128, i128),
}

impl Watcher {
    fn open(routes: Arc<RwLock<Routes>>, crossed: Crossed) -> Result<Self, String> {
        let (conn, n) = x11rb::connect(None).map_err(|e| format!("no X display: {e}"))?;
        let root = conn.setup().roots.get(n).ok_or("no X screen")?.root;
        conn.extension_information(xinput::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .ok_or("the X server has no XInput extension")?;
        // 2.2 so raw motion also comes while another program grabs the mouse (2.1+).
        let v = conn
            .xinput_xi_query_version(2, 2)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        if (v.major_version, v.minor_version) < (2, 1) {
            return Err(format!(
                "XInput {}.{} is too old",
                v.major_version, v.minor_version
            ));
        }
        // From each device, not from the pointer they all move: X stops sending the
        // pointer's raw motion while hubba (or anything) grabs it, but not the devices'.
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: ALL_DEVICES,
                mask: vec![xinput::XIEventMask::RAW_MOTION | xinput::XIEventMask::HIERARCHY],
            }],
        )
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| format!("can't follow the mouse: {e}"))?;
        let (grabber, _) = x11rb::connect(None).map_err(|e| format!("no X display: {e}"))?;
        // A held key then repeats as presses only, like Windows' (no release between),
        // which the device takes as auto-repeat instead of typing it again and again.
        if grabber
            .xkb_use_extension(1, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.supported)
        {
            let flag = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
            let _ = grabber
                .xkb_per_client_flags(
                    xkb::ID::USE_CORE_KBD.into(),
                    flag,
                    flag,
                    xkb::BoolCtrl::from(0u32),
                    xkb::BoolCtrl::from(0u32),
                    xkb::BoolCtrl::from(0u32),
                )
                .ok()
                .and_then(|c| c.reply().ok());
        }
        Ok(Self {
            conn,
            grabber,
            root,
            routes,
            crossed,
            away: None,
            motion: Motion::default(),
            frac: (0.0, 0.0),
            mice: HashMap::new(),
            every_device: false,
            held_home: HashSet::new(),
            held: HashSet::new(),
            clocks: clocks(),
        })
    }

    fn run(&mut self, stopped: &UnixStream) {
        let mut evs: Vec<Event> = Vec::new();
        loop {
            // Everything X sent already (some may have come along with a reply), in the
            // order it happened: a click after a move lands where the pointer went.
            if drain(&self.conn, &mut evs)
                .and(drain(&self.grabber, &mut evs))
                .is_err()
            {
                // The X server is gone (the session ended).
                break;
            }
            if !evs.is_empty() {
                let first = evs.iter().find_map(event_time).unwrap_or(0);
                // Signed distance from the first, so the clock wrapping doesn't matter.
                evs.sort_by_key(|e| event_time(e).map_or(0, |t| t.wrapping_sub(first) as i32));
                for ev in evs.drain(..) {
                    self.event(ev);
                }
                self.moved();
                continue;
            }
            if self.conn.flush().is_err() || self.grabber.flush().is_err() {
                break;
            }
            let timeout = if self.away.is_some() {
                WATCH_EVERY_MS
            } else {
                -1
            };
            let fd = |fd: i32| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let mut fds = [
                fd(self.conn.stream().as_fd().as_raw_fd()),
                fd(self.grabber.stream().as_fd().as_raw_fd()),
                fd(stopped.as_raw_fd()),
            ];
            // SAFETY: `fds` is a valid array of three pollfds for the whole call.
            let n = unsafe { libc::poll(fds.as_mut_ptr(), 3, timeout) };
            if n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
            if fds[2].revents != 0 {
                break;
            }
            if self.away.is_some() && self.slept() {
                self.go_home(None);
            }
        }
        self.go_home(None);
        let _ = self.grabber.flush();
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::XinputRawMotion(e) => {
                if e.deviceid != e.sourceid || !self.is_mouse(e.sourceid) {
                    return;
                }
                let (dx, dy) = raw_xy(&e.valuator_mask, &e.axisvalues);
                self.motion.dx += dx;
                self.motion.dy += dy;
                self.motion.any = true;
            }
            Event::XinputHierarchy(_) => self.mice.clear(),
            Event::ButtonPress(e) => self.button(&e, true),
            Event::ButtonRelease(e) => self.button(&e, false),
            Event::KeyPress(e) => self.key(&e, true),
            Event::KeyRelease(e) => self.key(&e, false),
            _ => {}
        }
    }

    /// Whether movement from this input device is a real mouse or touchpad's (not
    /// hubba's own replay through XTEST or uinput, not a touchscreen or tablet, which
    /// point at a spot instead of moving).
    fn is_mouse(&mut self, id: u16) -> bool {
        if self.every_device {
            return true;
        }
        if let Some(&m) = self.mice.get(&id) {
            return m;
        }
        let m = self
            .conn
            .xinput_xi_query_device(id)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.infos.into_iter().find(|d| d.deviceid == id))
            .is_some_and(|d| {
                let name = String::from_utf8_lossy(&d.name).to_ascii_lowercase();
                let absolute = d.classes.iter().any(|c| {
                    matches!(&c.data, xinput::DeviceClassData::Valuator(v)
                        if v.number <= 1 && v.mode == xinput::ValuatorMode::ABSOLUTE)
                });
                !absolute && !name.contains("xtest") && !name.starts_with("hubba")
            });
        self.mice.insert(id, m);
        m
    }

    /// Handle the movement gathered so far.
    fn moved(&mut self) {
        let m = std::mem::take(&mut self.motion);
        if !m.any {
            return;
        }
        if self.away.is_some() {
            self.move_away(m.dx, m.dy);
        } else {
            self.maybe_leave(m.dx, m.dy);
        }
    }

    /// The mouse is here and moved: over the edge onto a device?
    fn maybe_leave(&mut self, dx: f64, dy: f64) {
        let Some(p) = self
            .conn
            .query_pointer(self.root)
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            return;
        };
        // Not while dragging something (a window, a selection) on this computer. With any
        // button: its release would go to the device, and here it would stay down.
        let buttons = KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3;
        if !p.same_screen || u16::from(p.mask) & u16::from(buttons) != 0 {
            return;
        }
        let pt = (i32::from(p.root_x), i32::from(p.root_y));
        let prev = (pt.0 - sign(dx), pt.1 - sign(dy));
        let (i, on, id, parked) = {
            let Ok(r) = self.routes.read() else {
                return;
            };
            let Some((i, on)) = super::layout::exit(&r.monitors, &r.targets, prev, pt) else {
                return;
            };
            (i, on, r.targets[i].id.clone(), park_spot(&r.monitors, pt))
        };
        if !self.grab() {
            // Something else holds the mouse or keyboard (an open menu): stay.
            return;
        }
        self.held_home = self
            .conn
            .query_keymap()
            .ok()
            .and_then(|c| c.reply().ok())
            .map_or_default(|k| held_keys(&k.keys));
        self.held.clear();
        self.frac = (0.0, 0.0);
        self.clocks = clocks();
        self.warp(parked);
        let at = match self.routes.read() {
            Ok(r) if r.targets.get(i).is_some_and(|t| t.id == id) => {
                r.links[i].send_input([InputEv::Move { x: on.0, y: on.1 }]);
                (r.targets[i].origin.0 + on.0, r.targets[i].origin.1 + on.1)
            }
            _ => {
                self.ungrab();
                self.warp(pt);
                return;
            }
        };
        (self.crossed)(&id);
        self.away = Some(Away { id, at, parked });
    }

    fn move_away(&mut self, dx: f64, dy: f64) {
        let (fx, fy) = (self.frac.0 + dx, self.frac.1 + dy);
        let (ix, iy) = (fx.trunc(), fy.trunc());
        self.frac = (fx - ix, fy - iy);
        if ix == 0.0 && iy == 0.0 {
            return;
        }
        let Some(away) = self.away.as_mut() else {
            return;
        };
        let to = (
            away.at.0.saturating_add(ix as i32),
            away.at.1.saturating_add(iy as i32),
        );
        let parked = away.parked;
        match move_away(&self.routes, away, to, &self.crossed) {
            // The real pointer moved too: back to its spot.
            Moved::Away => self.warp(parked),
            Moved::Home(at) => self.go_home(Some(at)),
            Moved::Gone => self.go_home(None),
        }
    }

    fn button(&mut self, e: &ButtonPressEvent, down: bool) {
        if self.away.is_none() {
            return;
        }
        self.moved();
        let ev = match (e.detail, down) {
            (1, _) => InputEv::Button { b: 1, down },
            (2, _) => InputEv::Button { b: 3, down },
            (3, _) => InputEv::Button { b: 2, down },
            (8, _) => InputEv::Button { b: 4, down },
            (9, _) => InputEv::Button { b: 5, down },
            // X scrolls with buttons 4-7, one click per notch.
            (4, true) => InputEv::Wheel { dx: 0, dy: 120 },
            (5, true) => InputEv::Wheel { dx: 0, dy: -120 },
            (6, true) => InputEv::Wheel { dx: -120, dy: 0 },
            (7, true) => InputEv::Wheel { dx: 120, dy: 0 },
            _ => return,
        };
        self.send(ev);
    }

    fn key(&mut self, e: &KeyPressEvent, down: bool) {
        if self.away.is_none() {
            return;
        }
        self.moved();
        let xkey = e.detail;
        // Pressed before the mouse left: its repeats and release stay here.
        if self.held_home.contains(&xkey) {
            if !down {
                self.held_home.remove(&xkey);
            }
            return;
        }
        // X key codes are evdev codes + 8.
        let Some(code) = xkey
            .checked_sub(8)
            .map(u16::from)
            .filter(|c| keys::valid(*c))
        else {
            return;
        };
        if down {
            self.held.insert(code);
            if code == KEY_DELETE && ctrl_alt(&self.held) {
                // The sure way home; the device gets its keys let go, not the Delete.
                self.go_home(None);
                return;
            }
        } else {
            self.held.remove(&code);
        }
        self.send(InputEv::Key { code, down });
    }

    fn send(&mut self, ev: InputEv) {
        let Some(away) = &self.away else {
            return;
        };
        if !send_to(&self.routes, &away.id, [ev]) {
            // The device went away: the mouse is ours again.
            self.go_home(None);
        }
    }

    /// Whether the computer was asleep since we last looked.
    fn slept(&mut self) -> bool {
        let now = clocks();
        slept_between(std::mem::replace(&mut self.clocks, now), now)
    }

    /// Back to this computer: let the device go, give the mouse and keyboard back to
    /// this computer's programs, put the pointer at `at` (or where it was parked).
    fn go_home(&mut self, at: Option<(i32, i32)>) {
        let Some(a) = self.away.take() else {
            return;
        };
        send_to(&self.routes, &a.id, [InputEv::Leave]);
        self.ungrab();
        self.warp(at.unwrap_or(a.parked));
        self.held.clear();
        self.held_home.clear();
        self.motion = Motion::default();
    }

    /// Grab from [`grabber`](Self::grabber), the connection [`ungrab`](Self::ungrab)
    /// lets go from: X only lets the client holding a grab release it, so a grab held by
    /// [`conn`](Self::conn) would outlive the trip and keep every click and key here.
    fn grab(&self) -> bool {
        let pointer = self
            .grabber
            .grab_pointer(
                false,
                self.root,
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
                NONE,
                NONE,
                CURRENT_TIME,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.status == GrabStatus::SUCCESS);
        if !pointer {
            return false;
        }
        let keyboard = self
            .grabber
            .grab_keyboard(
                false,
                self.root,
                CURRENT_TIME,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.status == GrabStatus::SUCCESS);
        if !keyboard {
            let _ = self.grabber.ungrab_pointer(CURRENT_TIME);
        }
        keyboard
    }

    fn ungrab(&self) {
        let _ = self.grabber.ungrab_keyboard(CURRENT_TIME);
        let _ = self.grabber.ungrab_pointer(CURRENT_TIME);
    }

    fn warp(&self, (x, y): (i32, i32)) {
        let c = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let _ = self
            .conn
            .warp_pointer(NONE, self.root, 0, 0, 0, 0, c(x), c(y));
    }
}

/// Take every event that has arrived.
fn drain(c: &RustConnection, evs: &mut Vec<Event>) -> Result<(), ConnectionError> {
    while let Some(ev) = c.poll_for_event()? {
        evs.push(ev);
    }
    Ok(())
}

/// When an event happened (X server time, in ms), for those that say.
fn event_time(e: &Event) -> Option<u32> {
    match e {
        Event::XinputRawMotion(e) => Some(e.time),
        Event::ButtonPress(e) | Event::ButtonRelease(e) => Some(e.time),
        Event::KeyPress(e) | Event::KeyRelease(e) => Some(e.time),
        _ => None,
    }
}

fn sign(v: f64) -> i32 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

/// The x and y movement in a raw motion event: the values of the axes 0 and 1, of those
/// whose bit is set in `mask` (the values come in the order of the set bits).
fn raw_xy(mask: &[u32], values: &[xinput::Fp3232]) -> (f64, f64) {
    let mut out = (0.0, 0.0);
    let mut next = values.iter();
    for axis in 0..2usize {
        if mask.first().is_some_and(|m| m & (1 << axis) != 0) {
            let Some(v) = next.next() else { break };
            let v = f64::from(v.integral) + f64::from(v.frac) / 4_294_967_296.0;
            if axis == 0 {
                out.0 = v;
            } else {
                out.1 = v;
            }
        }
    }
    out
}

/// The X key codes held down, from a key bitmap (`QueryKeymap`).
fn held_keys(map: &[u8; 32]) -> HashSet<u8> {
    (8..=255u8)
        .filter(|k| map[usize::from(k / 8)] & (1 << (k % 8)) != 0)
        .collect()
}

fn ctrl_alt(held: &HashSet<u16>) -> bool {
    (held.contains(&KEY_LEFTCTRL) || held.contains(&KEY_RIGHTCTRL))
        && (held.contains(&KEY_LEFTALT) || held.contains(&KEY_RIGHTALT))
}

/// Milliseconds on the clock that counts sleep and on the one that doesn't.
fn clocks() -> (i128, i128) {
    let ms = |id| {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime only writes the timespec.
        unsafe { libc::clock_gettime(id, &raw mut t) };
        i128::from(t.tv_sec) * 1000 + i128::from(t.tv_nsec) / 1_000_000
    };
    (ms(libc::CLOCK_BOOTTIME), ms(libc::CLOCK_MONOTONIC))
}

/// Whether the computer slept between two readings of [`clocks`]: the clock that
/// counts sleep went on much further than the one that doesn't.
fn slept_between(then: (i128, i128), now: (i128, i128)) -> bool {
    (now.0 - then.0) - (now.1 - then.1) > SLEPT_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(integral: i32, frac: u32) -> xinput::Fp3232 {
        xinput::Fp3232 { integral, frac }
    }

    #[test]
    fn raw_motion_axes() {
        // Both axes, and a scroll axis after them.
        assert_eq!(
            raw_xy(&[0b1011], &[fp(3, 1 << 31), fp(-2, 0), fp(9, 0)]),
            (3.5, -2.0)
        );
        // Only y moved.
        assert_eq!(raw_xy(&[0b10], &[fp(4, 0)]), (0.0, 4.0));
        // Only a scroll axis.
        assert_eq!(raw_xy(&[0b1000], &[fp(1, 0)]), (0.0, 0.0));
        assert_eq!(raw_xy(&[], &[]), (0.0, 0.0));
    }

    #[test]
    fn keys_held_from_the_keymap() {
        let mut map = [0u8; 32];
        // 37 = left Ctrl, 64 = left Alt.
        map[4] |= 1 << 5;
        map[8] |= 1;
        assert_eq!(held_keys(&map), HashSet::from([37, 64]));
    }

    #[test]
    fn ctrl_alt_on_either_side() {
        assert!(ctrl_alt(&HashSet::from([KEY_LEFTCTRL, KEY_RIGHTALT])));
        assert!(ctrl_alt(&HashSet::from([KEY_RIGHTCTRL, KEY_LEFTALT, 30])));
        assert!(!ctrl_alt(&HashSet::from([KEY_LEFTCTRL, 30])));
    }

    /// Fake input through XTEST, as a real mouse and keyboard would give it.
    struct Fake {
        conn: RustConnection,
        root: Window,
    }

    impl Fake {
        fn new() -> Self {
            let (conn, n) = x11rb::connect(None).unwrap();
            let root = conn.setup().roots[n].root;
            Self { conn, root }
        }

        fn input(&self, kind: u8, detail: u8, (x, y): (i16, i16)) {
            use x11rb::protocol::xtest::ConnectionExt as _;
            self.conn
                .xtest_fake_input(kind, detail, CURRENT_TIME, self.root, x, y, 0)
                .unwrap();
            self.conn.flush().unwrap();
        }

        /// The mouse moves by (dx, dy).
        fn nudge(&self, dx: i16, dy: i16) {
            self.input(x11rb::protocol::xproto::MOTION_NOTIFY_EVENT, 1, (dx, dy));
        }

        fn key(&self, xkey: u8, down: bool) {
            use x11rb::protocol::xproto::{KEY_PRESS_EVENT, KEY_RELEASE_EVENT};
            let kind = if down {
                KEY_PRESS_EVENT
            } else {
                KEY_RELEASE_EVENT
            };
            self.input(kind, xkey, (0, 0));
        }

        fn click(&self, button: u8) {
            use x11rb::protocol::xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT};
            self.input(BUTTON_PRESS_EVENT, button, (0, 0));
            self.input(BUTTON_RELEASE_EVENT, button, (0, 0));
        }

        /// Whether another program could take the mouse and keyboard now (nobody
        /// else holds them); lets go right after.
        fn free(&self) -> bool {
            let pointer = self
                .conn
                .grab_pointer(
                    false,
                    self.root,
                    EventMask::BUTTON_PRESS,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                    NONE,
                    NONE,
                    CURRENT_TIME,
                )
                .unwrap()
                .reply()
                .unwrap()
                .status
                == GrabStatus::SUCCESS;
            let keyboard = self
                .conn
                .grab_keyboard(
                    false,
                    self.root,
                    CURRENT_TIME,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .unwrap()
                .reply()
                .unwrap()
                .status
                == GrabStatus::SUCCESS;
            self.conn.ungrab_pointer(CURRENT_TIME).unwrap();
            self.conn.ungrab_keyboard(CURRENT_TIME).unwrap();
            self.conn.flush().unwrap();
            pointer && keyboard
        }

        fn pointer(&self) -> (i32, i32) {
            let p = self.conn.query_pointer(self.root).unwrap().reply().unwrap();
            (p.root_x.into(), p.root_y.into())
        }

        fn warp(&self, x: i16, y: i16) {
            self.conn
                .warp_pointer(NONE, self.root, 0, 0, 0, 0, x, y)
                .unwrap();
            self.conn.flush().unwrap();
        }
    }

    /// Waits (up to 2 s) until the link got at least `n` events, and takes them.
    fn sent(q: &std::sync::Mutex<Vec<InputEv>>, n: usize) -> Vec<InputEv> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            {
                let mut q = q.lock().unwrap();
                if q.len() >= n || std::time::Instant::now() > until {
                    return std::mem::take(&mut *q);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// What [`Capture::start`] gives [`Capture::start_with`], for tests that can't call that
    /// one themselves. Change it only while holding `X_DISPLAY`.
    pub(super) static EVERY_DEVICE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    /// A device beside this screen is unpaired: the mouse stops at the edge again, and
    /// nothing typed here goes over there.
    #[test]
    fn stays_home_when_the_device_is_unpaired() {
        use crate::end_to_end::{linked, pair, sb_view, temp, wait_for};
        use crate::model::Access;
        use crate::service::Command;
        if std::env::var_os("DISPLAY").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return;
        }
        let _x = crate::input::X_DISPLAY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fake = Fake::new();
        let (w, _) = crate::input::x11::screen().unwrap();
        fake.warp(100, 100);
        let every_device = |on| EVERY_DEVICE.store(on, std::sync::atomic::Ordering::Relaxed);
        every_device(true);
        let (da, db) = (temp("edge-a"), temp("edge-b"));
        let (a, b, a_id, b_id) = linked(&da, &db);
        pair(&a, &b, &a_id, &b_id);
        b.send(Command::SetAccess(a_id.clone(), Access::Control, true));
        wait_for(&a, &b, "A may control B", |_, _| {
            sb_view(&a, &b_id, |d| d.screen.is_some())
        });
        a.send(Command::PlaceScreen(
            b_id.clone(),
            i32::try_from(w).unwrap(),
            0,
        ));
        std::thread::sleep(std::time::Duration::from_millis(500));

        a.send(Command::Unpair(b_id.clone()));
        wait_for(&a, &b, "unpaired", |_, _| {
            !sb_view(&a, &b_id, |d| d.paired) && !sb_view(&b, &a_id, |d| d.paired)
        });
        fake.warp(i16::try_from(w - 1).unwrap(), 100);
        fake.nudge(5, 0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        every_device(false);
        assert!(fake.free(), "nothing holds the mouse and keyboard");
        assert_eq!(fake.pointer(), (i32::try_from(w - 1).unwrap(), 100));
        drop((a, b));
        for d in [da, db] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// The whole trip on a real X server: over the right edge onto a device, moving,
    /// typing and clicking there, back over the edge, and Ctrl+Alt+Del home.
    /// Needs an X display (`xvfb-run cargo test`); skipped without one.
    #[test]
    fn over_the_edge_and_back() {
        if std::env::var_os("DISPLAY").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return;
        }
        let _x = crate::input::X_DISPLAY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fake = Fake::new();
        let (w, h) = crate::input::x11::screen().unwrap();
        let (w, h) = (i32::try_from(w).unwrap(), i32::try_from(h).unwrap());
        let (link, q) = crate::link::LinkTx::for_test();
        let deck = crate::input::layout::Rect {
            x: w,
            y: 0,
            w: 1280,
            h: 800,
        };
        let routes = Arc::new(RwLock::new(Routes {
            monitors: vec![crate::input::layout::Rect { x: 0, y: 0, w, h }],
            targets: vec![crate::input::layout::Target {
                id: "deck".into(),
                rect: deck,
                origin: (deck.x, deck.y),
            }],
            links: vec![link],
        }));
        let crossings = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let c = crossings.clone();
        let cap = Capture::start_with(
            routes.clone(),
            Box::new(move |id: &str| c.lock().unwrap().push(id.to_owned())),
            true,
        )
        .expect("capture starts");
        let parked = (w / 2, h / 2);
        assert!(fake.free(), "nothing holds the mouse before it leaves");

        // Against the right edge, then further right: over to the device.
        fake.warp(i16::try_from(w - 1).unwrap(), 100);
        fake.nudge(5, 0);
        assert_eq!(sent(&q, 1), [InputEv::Move { x: 0, y: 100 }]);
        assert_eq!(*crossings.lock().unwrap(), ["deck"]);
        assert_eq!(fake.pointer(), parked);
        // Away: hubba holds the mouse and keyboard, so this computer's programs get
        // nothing.
        assert!(!fake.free());

        // Moving on the device; the real pointer stays parked.
        fake.nudge(10, 3);
        assert_eq!(sent(&q, 1), [InputEv::Move { x: 10, y: 103 }]);
        assert_eq!(fake.pointer(), parked);

        // Typing (X key 38 is A, evdev 30) and clicking go to the device.
        fake.key(38, true);
        fake.key(38, false);
        fake.click(1);
        fake.click(4);
        assert_eq!(
            sent(&q, 5),
            [
                InputEv::Key {
                    code: 30,
                    down: true
                },
                InputEv::Key {
                    code: 30,
                    down: false
                },
                InputEv::Button { b: 1, down: true },
                InputEv::Button { b: 1, down: false },
                InputEv::Wheel { dx: 0, dy: 120 },
            ]
        );

        // Back over the edge: the device lets go, the pointer comes out at the edge.
        fake.nudge(-20, 0);
        assert_eq!(sent(&q, 1), [InputEv::Leave]);
        assert_eq!(fake.pointer(), (w - 10, 103));
        // Home: the mouse and keyboard are this computer's programs' again (a grab
        // left behind kept every click and key from them, T-110).
        assert!(fake.free(), "the grab is let go back home");
        fake.click(1);

        // Over again, then Ctrl+Alt+Del: home, the Delete isn't passed on.
        fake.warp(i16::try_from(w - 1).unwrap(), 50);
        fake.nudge(5, 0);
        assert_eq!(sent(&q, 1), [InputEv::Move { x: 0, y: 50 }]);
        fake.key(37, true); // left Ctrl
        fake.key(64, true); // left Alt
        fake.key(119, true); // Delete
        let evs = sent(&q, 3);
        assert_eq!(
            evs,
            [
                InputEv::Key {
                    code: KEY_LEFTCTRL,
                    down: true
                },
                InputEv::Key {
                    code: KEY_LEFTALT,
                    down: true
                },
                InputEv::Leave,
            ]
        );
        for k in [119, 64, 37] {
            fake.key(k, false);
        }
        // Home: typing and clicking here reach nobody else, and nothing holds them.
        fake.key(38, true);
        fake.key(38, false);
        fake.click(1);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(fake.free(), "the grab is let go after Ctrl+Alt+Del");
        drop(cap);
        assert_eq!(*q.lock().unwrap(), []);
        assert_eq!(fake.pointer(), parked);

        // Outside tests, hubba's own replayed input (XTEST) never crosses over.
        let cap = Capture::start(routes, Box::new(|_: &str| {})).expect("capture starts");
        fake.warp(i16::try_from(w - 1).unwrap(), 100);
        fake.nudge(5, 0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(cap);
        assert_eq!(*q.lock().unwrap(), []);
        assert_eq!(fake.pointer(), (w - 1, 100));
    }

    #[test]
    fn sleep_shows_as_clocks_drifting_apart() {
        let then = (10_000, 9_000);
        assert!(!slept_between(then, (10_500, 9_500)));
        assert!(slept_between(then, (70_500, 9_500)));
    }
}
