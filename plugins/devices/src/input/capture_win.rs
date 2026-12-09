//! Sending this Windows computer's mouse and keyboard to another device.
//!
//! A thread installs low-level mouse and keyboard hooks (`WH_MOUSE_LL`,
//! `WH_KEYBOARD_LL`) and runs a message loop, which Windows needs to call them. While
//! the mouse is on this computer the hooks only watch for it leaving the monitors onto
//! a device's screen (see [`layout`](super::layout)). While it is on another device,
//! every mouse and keyboard event is swallowed here and sent there instead; the real
//! pointer waits in the middle of the monitor it left from (where Windows never holds
//! it back at an edge), and each move is measured from there.
//!
//! Some things get past the hooks: Ctrl+Alt+Del, the sign-in and UAC screens (another
//! desktop, where the hooks aren't called) and programs running as administrator (Task
//! Manager, whose input the hooks of a normal program never see). While the mouse is
//! away, a timer checks every [`WATCH_EVERY_MS`] that we're still on the normal desktop
//! and the real pointer is still parked; if not, someone is using this computer, and the
//! mouse comes home. That makes Ctrl+Alt+Del a sure way back.
//!
//! The hooks must answer quickly (Windows drops a hook that is slow), so they only do
//! arithmetic and hand events to the link ([`LinkTx::send_input`]), which never blocks.
//! The thread only runs while some device is placed next to this screen.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_READOBJECTS, UOI_NAME,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, PostThreadMessageW,
    SetCursorPos, SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HC_ACTION,
    KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use super::layout::{self, Rect, Step};
use super::win::REPLAYED;
use super::{keys, Crossed, Routes};
use crate::wire::InputEv;

/// How often, while the mouse is away, we check that nothing got past the hooks.
const WATCH_EVERY_MS: u32 = 100;

/// Whether the screen showing now is the normal desktop: not Ctrl+Alt+Del, the sign-in
/// or UAC screen, or the screensaver. (Those are other desktops, which a normal program
/// may not even open.)
fn on_normal_desktop() -> bool {
    // SAFETY: the handle is closed below; the name is written into `name` only, at most
    // its size.
    unsafe {
        let desk = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desk.is_null() {
            return false;
        }
        let mut name = [0u16; 64];
        let mut len = 0u32;
        let ok = GetUserObjectInformationW(
            desk,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            u32::try_from(size_of_val(&name)).unwrap_or(0),
            &raw mut len,
        );
        CloseDesktop(desk);
        ok != 0 && is_normal_desktop(&name)
    }
}

/// `name`: a desktop's name as Windows gives it (UTF-16, ends at the first 0).
fn is_normal_desktop(name: &[u16]) -> bool {
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default")
}

/// This computer's monitors, in desktop pixels.
pub fn monitors() -> Vec<Rect> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> i32 {
        // SAFETY: `data` is the Vec below, `r` the monitor's rectangle (Windows' promise).
        unsafe {
            let out = &mut *(data as *mut Vec<Rect>);
            let r = &*r;
            out.push(Rect {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            });
        }
        1
    }
    let mut out: Vec<Rect> = Vec::new();
    // Real pixels, also when asked from `hubba mcp` (which Windows would otherwise give
    // scaled sizes, as to an old program).
    // SAFETY: switches only this thread, and back below.
    let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // SAFETY: the callback only runs during this call, while `out` is alive.
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(each),
            &raw mut out as LPARAM,
        );
        if !old.is_null() {
            SetThreadDpiAwarenessContext(old);
        }
    }
    out
}

pub struct Capture {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start(routes: Arc<RwLock<Routes>>, crossed: Crossed) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hubba-capture".into())
            .spawn(move || run(routes, crossed, tx))
            .ok()?;
        match rx.recv() {
            Ok(Some(thread_id)) => Some(Self {
                thread_id,
                thread: Some(thread),
            }),
            _ => {
                let _ = thread.join();
                None
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: plain message to our own thread.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn run(routes: Arc<RwLock<Routes>>, crossed: Crossed, started: mpsc::Sender<Option<u32>>) {
    // Real pixels, so the pointer positions we compare match the hooks' and monitors'.
    // SAFETY: switches only this thread, which is ours.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    STATE.with(|s| *s.borrow_mut() = Some(State::new(routes, crossed)));
    // SAFETY: standard hook setup; the procs below match HOOKPROC.
    let (mouse, keyboard) = unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        (
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0),
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0),
        )
    };
    if mouse.is_null() || keyboard.is_null() {
        eprintln!("hubba devices: can't watch the mouse and keyboard (hooks refused)");
        // SAFETY: unhooking what we got.
        unsafe {
            if !mouse.is_null() {
                UnhookWindowsHookEx(mouse);
            }
            if !keyboard.is_null() {
                UnhookWindowsHookEx(keyboard);
            }
        }
        let _ = started.send(None);
        return;
    }
    // SAFETY: plain query.
    let _ = started.send(Some(unsafe { GetCurrentThreadId() }));
    // SAFETY: a standard message loop; it ends with WM_QUIT from `Capture::drop`.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_TIMER && msg.hwnd.is_null() {
                STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.watch();
                    }
                });
                continue;
            }
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
        UnhookWindowsHookEx(mouse);
        UnhookWindowsHookEx(keyboard);
    }
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.go_home(None);
        }
    });
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo != REPLAYED {
            let swallow = STATE.with(|s| {
                s.try_borrow_mut()
                    .ok()
                    .and_then(|mut s| s.as_mut().map(|s| s.on_mouse(wparam as u32, info)))
                    .unwrap_or(false)
            });
            if swallow {
                return 1;
            }
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != REPLAYED {
            let swallow = STATE.with(|s| {
                s.try_borrow_mut()
                    .ok()
                    .and_then(|mut s| s.as_mut().map(|s| s.on_key(info)))
                    .unwrap_or(false)
            });
            if swallow {
                return 1;
            }
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Whether the real pointer left its parking spot (a pixel either way is rounding).
fn moved_off(parked: (i32, i32), now: (i32, i32)) -> bool {
    (now.0 - parked.0).abs() > 1 || (now.1 - parked.1).abs() > 1
}

/// The mouse is on another device.
struct Away {
    id: String,
    /// Where the pointer is, in this computer's desktop pixels (inside the device's
    /// placed screen).
    at: (i32, i32),
    /// Where the real pointer waits meanwhile.
    parked: (i32, i32),
}

struct State {
    routes: Arc<RwLock<Routes>>,
    crossed: Crossed,
    away: Option<Away>,
    /// The last pointer position seen while home.
    last: Option<(i32, i32)>,
    /// Keys pressed on this computer and not let go yet (scan code, extended). When one
    /// is let go while the mouse is away, that goes to this computer, or Windows would
    /// think it still held (a stuck Ctrl).
    held_home: HashSet<(u32, bool)>,
    /// The [`State::watch`] timer, while it runs (only while the mouse is away).
    timer: usize,
    /// Whether to watch for other desktops (Ctrl+Alt+Del). Off if we can't even tell
    /// the normal one, or the mouse could never leave.
    watch_desktop: bool,
}

impl State {
    fn new(routes: Arc<RwLock<Routes>>, crossed: Crossed) -> Self {
        Self {
            routes,
            crossed,
            away: None,
            last: None,
            held_home: HashSet::new(),
            timer: 0,
            watch_desktop: on_normal_desktop(),
        }
    }

    /// Runs every [`WATCH_EVERY_MS`] while the mouse is away: if the screen switched to
    /// Ctrl+Alt+Del (or sign-in, UAC) or the real pointer moved off its parking spot (input
    /// that got past the hooks, as in Task Manager), the mouse comes home.
    fn watch(&mut self) {
        let Some(away) = &self.away else {
            self.stop_watch();
            return;
        };
        if self.watch_desktop && !on_normal_desktop() {
            self.go_home(None);
            return;
        }
        let mut now = POINT { x: 0, y: 0 };
        // SAFETY: GetCursorPos only writes the POINT.
        if unsafe { GetCursorPos(&raw mut now) } != 0 && moved_off(away.parked, (now.x, now.y)) {
            // Leave the pointer where the person put it.
            self.go_home(Some((now.x, now.y)));
        }
    }

    fn start_watch(&mut self) {
        if self.timer == 0 {
            // SAFETY: a thread timer: WM_TIMER comes to this thread's message loop.
            self.timer = unsafe { SetTimer(null_mut(), 0, WATCH_EVERY_MS, None) };
        }
    }

    fn stop_watch(&mut self) {
        if self.timer != 0 {
            // SAFETY: our own thread timer.
            unsafe { KillTimer(null_mut(), self.timer) };
            self.timer = 0;
        }
    }

    /// Send to the device the mouse is on. `false` if it's gone (link down, removed).
    fn send(&self, id: &str, evs: impl IntoIterator<Item = InputEv>) -> bool {
        let Ok(r) = self.routes.read() else {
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

    /// Back to this computer: let the device go, put the pointer at `at` (or where it
    /// was parked).
    fn go_home(&mut self, at: Option<(i32, i32)>) {
        if let Some(a) = self.away.take() {
            self.send(&a.id, [InputEv::Leave]);
            let (x, y) = at.unwrap_or(a.parked);
            // SAFETY: plain call.
            unsafe { SetCursorPos(x, y) };
            self.last = Some((x, y));
        }
        self.stop_watch();
    }

    fn on_mouse(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> bool {
        let pt = (info.pt.x, info.pt.y);
        let Some(away) = &self.away else {
            if msg != WM_MOUSEMOVE {
                return false;
            }
            let prev = self.last.replace(pt).unwrap_or(pt);
            // Not while dragging something (a window, a selection) on this computer.
            // SAFETY: plain query.
            if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } < 0 {
                return false;
            }
            let Ok(r) = self.routes.read() else {
                return false;
            };
            let Some((i, on)) = layout::exit(&r.monitors, &r.targets, prev, pt) else {
                return false;
            };
            let t = &r.targets[i];
            let mut now = POINT {
                x: prev.0,
                y: prev.1,
            };
            // SAFETY: GetCursorPos only writes the POINT.
            unsafe { GetCursorPos(&raw mut now) };
            let parked = r
                .monitors
                .iter()
                .find(|m| m.contains((now.x, now.y)))
                .or(r.monitors.first())
                .map_or((now.x, now.y), |m| (m.x + m.w / 2, m.y + m.h / 2));
            // SAFETY: plain call.
            unsafe { SetCursorPos(parked.0, parked.1) };
            r.links[i].send_input([InputEv::Move { x: on.0, y: on.1 }]);
            let away = Away {
                id: t.id.clone(),
                at: (t.rect.x + on.0, t.rect.y + on.1),
                parked,
            };
            drop(r);
            (self.crossed)(&away.id);
            self.away = Some(away);
            self.start_watch();
            return true;
        };
        let id = away.id.clone();
        let ev = match msg {
            WM_MOUSEMOVE => return self.on_move_away(pt),
            WM_LBUTTONDOWN => InputEv::Button { b: 1, down: true },
            WM_LBUTTONUP => InputEv::Button { b: 1, down: false },
            WM_RBUTTONDOWN => InputEv::Button { b: 2, down: true },
            WM_RBUTTONUP => InputEv::Button { b: 2, down: false },
            WM_MBUTTONDOWN => InputEv::Button { b: 3, down: true },
            WM_MBUTTONUP => InputEv::Button { b: 3, down: false },
            WM_XBUTTONDOWN | WM_XBUTTONUP => InputEv::Button {
                // XBUTTON1 (back) = 1, XBUTTON2 (forward) = 2, in the high word.
                b: if (info.mouseData >> 16) & 0xFFFF == 2 {
                    5
                } else {
                    4
                },
                down: msg == WM_XBUTTONDOWN,
            },
            WM_MOUSEWHEEL => InputEv::Wheel {
                dx: 0,
                dy: i32::from(((info.mouseData >> 16) & 0xFFFF) as u16 as i16),
            },
            WM_MOUSEHWHEEL => InputEv::Wheel {
                dx: i32::from(((info.mouseData >> 16) & 0xFFFF) as u16 as i16),
                dy: 0,
            },
            _ => return true,
        };
        if !self.send(&id, [ev]) {
            // The device went away: the mouse is ours again.
            self.away = None;
            return false;
        }
        true
    }

    fn on_move_away(&mut self, pt: (i32, i32)) -> bool {
        let Some(away) = &self.away else {
            return false;
        };
        let to = (
            away.at.0 + pt.0 - away.parked.0,
            away.at.1 + pt.1 - away.parked.1,
        );
        let step = {
            let Ok(r) = self.routes.read() else {
                return false;
            };
            let Some(i) = r.targets.iter().position(|t| t.id == away.id) else {
                drop(r);
                self.away = None;
                return false;
            };
            let s = layout::step(&r.monitors, &r.targets, i, to);
            match s {
                Step::Stay(on) => {
                    r.links[i].send_input([InputEv::Move { x: on.0, y: on.1 }]);
                    let rect = r.targets[i].rect;
                    Some((rect.x + on.0, rect.y + on.1, None))
                }
                Step::Switch(j, on) => {
                    r.links[i].send_input([InputEv::Leave]);
                    r.links[j].send_input([InputEv::Move { x: on.0, y: on.1 }]);
                    let rect = r.targets[j].rect;
                    Some((rect.x + on.0, rect.y + on.1, Some(r.targets[j].id.clone())))
                }
                Step::Home(_) => None,
            }
        };
        match step {
            Some((x, y, switched)) => {
                if let Some(a) = self.away.as_mut() {
                    a.at = (x, y);
                    if let Some(id) = switched {
                        (self.crossed)(&id);
                        a.id = id;
                    }
                }
            }
            None => self.go_home(Some(to)),
        }
        true
    }

    fn on_key(&mut self, info: &KBDLLHOOKSTRUCT) -> bool {
        let key = (info.scanCode, info.flags & LLKHF_EXTENDED != 0);
        let up = info.flags & LLKHF_UP != 0;
        let Some(away) = &self.away else {
            if up {
                self.held_home.remove(&key);
            } else {
                self.held_home.insert(key);
            }
            return false;
        };
        if up && self.held_home.remove(&key) {
            return false;
        }
        // AltGr comes with a made-up left Ctrl (scan code 0x21D); the other side's
        // AltGr makes its own.
        if info.scanCode > 0xFF {
            return true;
        }
        let Some(code) = keys::from_windows(key.0 as u16, key.1) else {
            return true;
        };
        let ev = InputEv::Key { code, down: !up };
        if !self.send(&away.id.clone(), [ev]) {
            self.away = None;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_default_desktop_is_normal() {
        let w = |s: &str| s.encode_utf16().chain([0, 0, 7]).collect::<Vec<u16>>();
        assert!(is_normal_desktop(&w("Default")));
        assert!(is_normal_desktop(&w("default")));
        assert!(!is_normal_desktop(&w("Winlogon")));
        assert!(!is_normal_desktop(&w("Screen-saver")));
        assert!(!is_normal_desktop(&[]));
    }

    #[test]
    fn a_parked_pointer_that_moves_comes_home() {
        assert!(!moved_off((960, 540), (960, 540)));
        assert!(!moved_off((960, 540), (961, 539)));
        assert!(moved_off((960, 540), (963, 540)));
        assert!(moved_off((960, 540), (200, 900)));
    }
}
