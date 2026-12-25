//! Linux: WebKitGTK in a process of its own (`hubba web-view`), in a window inside hubba's.
//!
//! hubba itself never loads GTK: the library is looked up when a page is shown, so hubba
//! starts the same with or without it, and its memory goes back when the page is closed.
//!
//! The two talk in lines: hubba says `show`, `hide`, `draw`, `keys`, `nokeys`, `look …`,
//! `go …` and `quit`; the other process says `plug …` (its window's number), `loaded`,
//! `focus`, `key …`, `link …`, `sent …` and `failed …`.

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr, CString};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use hubba_core::egui::{self, Key};
use hubba_core::shortcuts::Keys;
use hubba_core::web_page::{self, InUse, Problem};
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    ClientMessageEvent, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, EventMask,
    InputFocus, Rectangle, StackMode,
};
use x11rb::rust_connection::RustConnection;

use super::{Event, Failure, Look, Open, Place, Px};

/// Messages of the XEMBED protocol, which GTK wants from the window around it.
mod xembed {
    pub const EMBEDDED_NOTIFY: u32 = 0;
    pub const WINDOW_ACTIVATE: u32 = 1;
    pub const FOCUS_IN: u32 = 4;
    pub const FOCUS_OUT: u32 = 5;
}

/// hubba's side: the window of the other process.
pub struct View {
    /// `None` once it is being ended.
    child: Option<(Child, InUse)>,
    tell: ChildStdin,
    heard: Receiver<String>,
    x: RustConnection,
    xembed: u32,
    parent: u32,
    plug: Option<u32>,
    place: Option<Place>,
    shown: bool,
    keys: Vec<Keys>,
}

fn say_why(e: impl std::fmt::Display) -> Problem {
    format!("The web page could not be shown: {e}").into()
}

impl View {
    pub fn open(ctx: &egui::Context, frame: &eframe::Frame, o: Open<'_>) -> Result<Self, Problem> {
        let parent = match frame.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xlib(h)) => u32::try_from(h.window).ok(),
            Ok(RawWindowHandle::Xcb(h)) => Some(h.window.get()),
            _ => None,
        };
        let parent =
            parent.ok_or_else(|| say_why("this only works where hubba's window uses X11."))?;
        let (x, _) = x11rb::connect(None).map_err(say_why)?;
        let xembed = x.intern_atom(false, b"_XEMBED").map_err(say_why)?;
        let xembed = xembed.reply().map_err(say_why)?.atom;
        let exe = hubba_core::exe::path().map_err(say_why)?;
        let hosts = web_page::host(&o.page.url).into_iter();
        let hosts: Vec<String> = hosts.chain(o.page.also.iter().cloned()).collect();
        let mut run = Command::new(exe);
        run.arg("web-view")
            .env("HUBBA_WEB_URL", &o.page.url)
            .env("HUBBA_WEB_HOSTS", hosts.join(" "))
            .env("HUBBA_WEB_DATA", &o.page.data)
            .env("HUBBA_WEB_PARENT", parent.to_string())
            .env("GDK_BACKEND", "x11")
            // hubba says how large everything is (`look`).
            .env("GDK_SCALE", "1")
            .env("GDK_DPI_SCALE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // With NVIDIA's own driver WebKit's usual way to draw often leaves the page empty.
        let draws = "WEBKIT_DISABLE_DMABUF_RENDERER";
        if std::path::Path::new("/proc/driver/nvidia").exists() && std::env::var_os(draws).is_none()
        {
            run.env(draws, "1");
        }
        let mut child = run.spawn().map_err(say_why)?;
        let (Some(tell), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(say_why("no pipes"));
        };
        let (tx, heard) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
                ctx.request_repaint();
            }
            let _ = tx.send("failed broken".into());
            ctx.request_repaint();
        });
        let mut view = Self {
            child: Some((child, o.in_use)),
            tell,
            heard,
            x,
            xembed,
            parent,
            plug: None,
            place: None,
            shown: false,
            keys: Vec::new(),
        };
        view.look(o.look);
        Ok(view)
    }

    /// (An error means that the process is gone, which it says itself.)
    fn tell(&mut self, line: &str) {
        let _ = writeln!(self.tell, "{line}");
    }

    pub fn go(&mut self, url: &str) {
        self.tell(&format!("go {url}"));
    }

    pub fn look(&mut self, look: &Look) {
        let known = look.keys.iter().filter_map(|k| Some((*k, sent(*k)?)));
        let (keys, sent): (Vec<_>, Vec<_>) = known.unzip();
        self.keys = keys;
        let (dark, scale) = (i32::from(look.dark), look.scale);
        self.tell(&format!("look {dark} {scale} {}", sent.join(",")));
    }

    fn embed(&self, message: u32) {
        if let Some(plug) = self.plug {
            let data = [0, message, 0, self.parent, 0];
            let e = ClientMessageEvent::new(32, plug, self.xembed, data);
            let _ = self.x.send_event(false, plug, EventMask::NO_EVENT, e);
        }
    }

    pub fn place(&mut self, place: &Place) {
        self.place = Some(place.clone());
        self.apply();
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "X11 counts windows in 16 bits; nothing here is larger or below zero"
    )]
    fn apply(&mut self) {
        let (Some(plug), Some(place)) = (self.plug, &self.place) else {
            return;
        };
        let at = place.at;
        let aux = ConfigureWindowAux::new()
            .x(at.x)
            .y(at.y)
            .width(at.w.max(1) as u32)
            .height(at.h.max(1) as u32)
            .stack_mode(StackMode::ABOVE);
        let _ = self.x.configure_window(plug, &aux);
        let rect = |p: &Px| Rectangle {
            x: p.x as i16,
            y: p.y as i16,
            width: p.w as u16,
            height: p.h as u16,
        };
        let seen = vec![rect(&place.visible)];
        let cut = place.holes.iter().map(rect).collect();
        let hears = if place.blocked { vec![] } else { seen.clone() };
        for (op, kind, list) in [
            (shape::SO::SET, shape::SK::BOUNDING, seen),
            (shape::SO::SUBTRACT, shape::SK::BOUNDING, cut),
            (shape::SO::SET, shape::SK::INPUT, hears),
        ] {
            let order = ClipOrdering::UNSORTED;
            let _ = self.x.shape_rectangles(op, kind, order, plug, 0, 0, &list);
        }
        if !self.shown {
            self.shown = true;
            self.tell("show");
            let _ = self.x.map_window(plug);
        }
        let _ = self.x.flush();
        // Where a hole was, the page has to paint again.
        self.tell("draw");
    }

    pub fn hide(&mut self) {
        if let Some(plug) = self.plug {
            let _ = self.x.unmap_window(plug);
            let _ = self.x.flush();
        }
        self.tell("hide");
        self.shown = false;
        self.place = None;
    }

    fn focus(&self, window: u32) {
        let now = x11rb::CURRENT_TIME;
        let _ = self.x.set_input_focus(InputFocus::PARENT, window, now);
        let _ = self.x.flush();
    }

    pub fn focus_hubba(&mut self) {
        self.embed(xembed::FOCUS_OUT);
        self.tell("nokeys");
        self.focus(self.parent);
    }

    pub fn events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(line) = self.heard.try_recv() {
            let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
            out.push(match word {
                "plug" => {
                    self.plug = rest.parse().ok();
                    self.embed(xembed::EMBEDDED_NOTIFY);
                    self.embed(xembed::WINDOW_ACTIVATE);
                    self.apply();
                    continue;
                }
                "focus" => {
                    self.tell("keys");
                    if let Some(plug) = self.plug {
                        self.embed(xembed::WINDOW_ACTIVATE);
                        self.embed(xembed::FOCUS_IN);
                        self.focus(plug);
                    }
                    Event::Focus
                }
                "key" => match rest.parse().ok().and_then(|n: usize| self.keys.get(n)) {
                    Some(keys) => Event::Keys(*keys),
                    None => continue,
                },
                "loaded" => Event::Loaded,
                "link" => Event::Link(rest.into()),
                "sent" => Event::SentOn(rest.into()),
                "failed" => Event::Failed(match rest {
                    "missing" => Failure::Missing,
                    "answer" => Failure::NoAnswer,
                    "certificate" => Failure::Certificate,
                    _ => Failure::Broken,
                }),
                _ => continue,
            });
        }
        out
    }
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some(plug) = self.plug {
            let _ = self.x.unmap_window(plug);
            let _ = self.x.flush();
        }
        self.tell("quit");
        let Some((mut child, in_use)) = self.child.take() else {
            return;
        };
        std::thread::spawn(move || {
            for _ in 0..40 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
            drop(in_use);
        });
    }
}

/// What to do about a computer without WebKitGTK. `os`: its `/etc/os-release`.
pub fn missing(os: &str) -> Problem {
    let is = |id: &str| {
        os.lines()
            .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
            .any(|v| v.trim_matches('"').split(' ').any(|w| w == id))
    };
    let (text, command) = if is("steamos") {
        // Its system can't be added to without losing it in the next update.
        (
            "The Steam Deck doesn't have the part that shows web pages.",
            None,
        )
    } else if is("debian") || is("ubuntu") {
        (
            "This computer is missing the part that shows web pages. To install it:",
            Some("sudo apt install libwebkit2gtk-4.1-0"),
        )
    } else if is("fedora") {
        (
            "This computer is missing the part that shows web pages. To install it:",
            Some("sudo dnf install webkit2gtk4.1"),
        )
    } else if is("arch") {
        (
            "This computer is missing the part that shows web pages. To install it:",
            Some("sudo pacman -S webkit2gtk-4.1"),
        )
    } else {
        (
            "This computer is missing the part that shows web pages: WebKitGTK 4.1 \
             (webkit2gtk-4.1).",
            None,
        )
    };
    Problem {
        text: text.into(),
        command,
        link: None,
    }
}

/// Bits of a key press, as X11 has them.
const SHIFT: c_uint = 1;
const CTRL: c_uint = 1 << 2;
const ALT: c_uint = 1 << 3;

/// Keys as the other process is told about them: the bits above, and X11's number for the
/// key. `None` for a few keys nobody has as a shortcut.
fn sent(keys: Keys) -> Option<String> {
    let mut bits = 0;
    for (on, bit) in [(keys.shift, SHIFT), (keys.command, CTRL), (keys.alt, ALT)] {
        if on {
            bits |= bit;
        }
    }
    let name = keys.key.name();
    let symbol = match keys.key {
        Key::ArrowLeft => 0xff51,
        Key::ArrowUp => 0xff52,
        Key::ArrowRight => 0xff53,
        Key::ArrowDown => 0xff54,
        Key::Home => 0xff50,
        Key::End => 0xff57,
        Key::PageUp => 0xff55,
        Key::PageDown => 0xff56,
        Key::Backspace => 0xff08,
        Key::Delete => 0xffff,
        Key::Enter => 0xff0d,
        _ if name.len() == 1 => u32::from(name.as_bytes()[0].to_ascii_lowercase()),
        _ => match name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
            Some(n) => 0xffbd + n,
            None => u32::from(keys.key.symbol_or_name().chars().next()?),
        },
    };
    Some(format!("{bits}:{symbol}"))
}

// ---- The other process ----

type P = *mut c_void;

macro_rules! api {
    ($($name:ident ( $($a:ty),* $(,)? ) $(-> $r:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Api { $($name: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
        impl Api {
            unsafe fn load(web: &'static libloading::Library) -> Result<Self, String> {
                Ok(Self { $($name: *web
                    .get(concat!(stringify!($name), "\0").as_bytes())
                    .map_err(|e| e.to_string())?,)* })
            }
        }
    };
}

// dlsym on a library also looks in what it depends on, so GTK's and GLib's come through WebKit.
api! {
    gtk_init_check(*mut c_int, *mut *mut *mut c_char) -> c_int;
    gtk_plug_new(c_ulong) -> P;
    gtk_plug_get_id(P) -> c_ulong;
    gtk_container_add(P, P);
    gtk_widget_realize(P);
    gtk_widget_show(P);
    gtk_widget_show_all(P);
    gtk_widget_hide(P);
    gtk_widget_queue_draw(P);
    gtk_widget_get_window(P) -> P;
    gdk_window_get_events(P) -> c_int;
    gdk_window_set_events(P, c_int);
    gtk_widget_grab_focus(P);
    gtk_main();
    gtk_main_quit();
    gtk_settings_get_default() -> P;
    gdk_event_get_keyval(P, *mut c_uint) -> c_int;
    gdk_event_get_state(P, *mut c_uint) -> c_int;
    g_signal_connect_data(P, *const c_char, *const c_void, P, *const c_void, c_int) -> c_ulong;
    g_idle_add(unsafe extern "C" fn(P) -> c_int, P) -> c_uint;
    webkit_web_context_new_with_website_data_manager(P) -> P;
    webkit_web_context_get_cookie_manager(P) -> P;
    webkit_cookie_manager_set_persistent_storage(P, *const c_char, c_int);
    webkit_web_view_new_with_context(P) -> P;
    webkit_web_view_get_settings(P) -> P;
    webkit_settings_set_enable_fullscreen(P, c_int);
    webkit_settings_set_enable_webrtc(P, c_int);
    webkit_web_view_set_zoom_level(P, f64);
    webkit_network_proxy_settings_new(*const c_char, *const *const c_char) -> P;
    webkit_website_data_manager_set_network_proxy_settings(P, c_int, P);
    webkit_web_view_load_uri(P, *const c_char);
    webkit_navigation_policy_decision_get_navigation_action(P) -> P;
    webkit_navigation_action_get_request(P) -> P;
    webkit_navigation_action_is_user_gesture(P) -> c_int;
    webkit_uri_request_get_uri(P) -> *const c_char;
    webkit_policy_decision_ignore(P);
    webkit_policy_decision_use(P);
    webkit_response_policy_decision_is_mime_type_supported(P) -> c_int;
    webkit_permission_request_deny(P);
    webkit_download_cancel(P);
}

static API: OnceLock<Api> = OnceLock::new();
/// The page and the window it is in. (Only used on GTK's thread.)
static VIEW: OnceLock<usize> = OnceLock::new();
static PLUG: OnceLock<usize> = OnceLock::new();
/// The address that was approved.
static HOME: OnceLock<String> = OnceLock::new();
/// hubba's own keys: bits and key.
static KEYS: Mutex<Vec<(c_uint, c_uint)>> = Mutex::new(Vec::new());
/// What hubba said and nobody has done yet.
static ORDERS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// The page has something to show.
static LOADED: AtomicBool = AtomicBool::new(false);

fn api() -> &'static Api {
    API.get().expect("loaded first")
}

fn say(line: &str) {
    println!("{}", line.replace(['\n', '\r'], " "));
}

/// SAFETY: `p` is null or text that ends with a zero.
unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// Every step of the page to somewhere, also in a frame in it.
unsafe extern "C" fn decide(_: P, d: P, kind: c_int, _: P) -> c_int {
    const RESPONSE: c_int = 2;
    let a = api();
    if kind == RESPONSE {
        // Not something to look at: it would become a download.
        if (a.webkit_response_policy_decision_is_mime_type_supported)(d) == 0 {
            (a.webkit_policy_decision_ignore)(d);
            return 1;
        }
        return 0;
    }
    let act = (a.webkit_navigation_policy_decision_get_navigation_action)(d);
    let request = (a.webkit_navigation_action_get_request)(act);
    let url = text((a.webkit_uri_request_get_uri)(request));
    let home = HOME.get().map_or("", String::as_str);
    let new_window = kind != 0;
    if !new_window && web_page::may_go(home, &url) {
        (a.webkit_policy_decision_use)(d);
        return 1;
    }
    (a.webkit_policy_decision_ignore)(d);
    let by_user = (a.webkit_navigation_action_is_user_gesture)(act) != 0;
    if by_user && web_page::may_go(home, &url) {
        // A link that opens a new window, to the same address: here instead.
        if let Ok(url) = CString::new(url) {
            (a.webkit_web_view_load_uri)(*VIEW.get().unwrap_or(&0) as P, url.as_ptr());
        }
    } else if by_user {
        say(&format!("link {url}"));
    } else if !LOADED.load(Ordering::Relaxed) {
        say(&format!("sent {url}"));
    }
    1
}

unsafe extern "C" fn no_window(_: P, _: P, _: P) -> P {
    null_mut()
}

unsafe extern "C" fn no_menu(_: P, _: P, _: P, _: P, _: P) -> c_int {
    1
}

/// Camera, microphone, location, notifications…
unsafe extern "C" fn permission(_: P, request: P, _: P) -> c_int {
    (api().webkit_permission_request_deny)(request);
    1
}

unsafe extern "C" fn download(_: P, d: P, _: P) {
    (api().webkit_download_cancel)(d);
}

unsafe extern "C" fn load(_: P, step: c_int, _: P) {
    const COMMITTED: c_int = 2;
    if step == COMMITTED {
        LOADED.store(true, Ordering::Relaxed);
        say("loaded");
    }
}

/// The start of GLib's `GError`.
#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
}

unsafe extern "C" fn failed(_: P, _: c_int, _: P, error: *const GError, _: P) -> c_int {
    // Not errors: stopped by `decide`, by the page itself or for a download; shown elsewhere.
    const STOPPED: [c_int; 4] = [102, 203, 204, 302];
    if !STOPPED.contains(&(*error).code) {
        say("failed answer");
    }
    1
}

unsafe extern "C" fn no_trust(_: P, _: P, _: P, _: c_int, _: P) -> c_int {
    say("failed certificate");
    1
}

unsafe extern "C" fn ended(_: P, _: c_int, _: P) {
    say("failed broken");
}

unsafe extern "C" fn pressed(view: P, _: P, _: P) -> c_int {
    (api().gtk_widget_grab_focus)(view);
    say("focus");
    0
}

unsafe extern "C" fn key(_: P, e: P, _: P) -> c_int {
    let (mut key, mut bits) = (0, 0);
    (api().gdk_event_get_keyval)(e, &raw mut key);
    (api().gdk_event_get_state)(e, &raw mut bits);
    if (0x41..=0x5a).contains(&key) {
        key += 0x20; // a capital: Shift is one of the bits
    }
    let now = (bits & (SHIFT | CTRL | ALT), key);
    let keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(n) = keys.iter().position(|k| *k == now) else {
        return 0;
    };
    say(&format!("key {n}"));
    1
}

/// X11 gives keys to the window under the mouse, also when hubba's window (around it) has
/// the keyboard. So the page's window only asks for keys while it has the keyboard.
unsafe fn hear_keys(on: bool) {
    const KEYS: c_int = 1 << 10 | 1 << 11;
    let a = api();
    let window = (a.gtk_widget_get_window)(*PLUG.get().unwrap_or(&0) as P);
    let now = (a.gdk_window_get_events)(window);
    (a.gdk_window_set_events)(window, if on { now | KEYS } else { now & !KEYS });
}

/// `look <dark> <scale> <bits>:<key>,…`
unsafe fn look(rest: &str) {
    let mut parts = rest.split(' ');
    let dark = parts.next() == Some("1");
    let scale = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let keys = parts.next().unwrap_or_default().split(',');
    let keys = keys.filter_map(|k| {
        let (bits, key) = k.split_once(':')?;
        Some((bits.parse().ok()?, key.parse().ok()?))
    });
    *KEYS.lock().unwrap_or_else(PoisonError::into_inner) = keys.collect();
    let a = api();
    set(
        (a.gtk_settings_get_default)(),
        c"gtk-application-prefer-dark-theme",
        c_int::from(dark),
    );
    (a.webkit_web_view_set_zoom_level)(*VIEW.get().unwrap_or(&0) as P, scale);
}

/// Set a number of a GObject.
unsafe fn set(object: P, name: &CStr, to: c_int) {
    // Really variadic; the callee reads pairs until null.
    type Set = unsafe extern "C" fn(P, *const c_char, ...);
    if let Some(set) = LIBRARY
        .get()
        .and_then(|l| l.get::<Set>(b"g_object_set\0").ok())
    {
        set(object, name.as_ptr(), to, null::<c_char>());
    }
}

/// Do what hubba said.
unsafe extern "C" fn orders(_: P) -> c_int {
    let a = api();
    let view = *VIEW.get().unwrap_or(&0) as P;
    let next = || {
        ORDERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    };
    while let Some(line) = next() {
        let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
        match word {
            "show" => (a.gtk_widget_show)(view),
            "hide" => (a.gtk_widget_hide)(view),
            "draw" => (a.gtk_widget_queue_draw)(view),
            "keys" => hear_keys(true),
            "nokeys" => hear_keys(false),
            "look" => look(rest),
            "go" => {
                if let Ok(url) = CString::new(rest) {
                    (a.webkit_web_view_load_uri)(view, url.as_ptr());
                }
            }
            _ => (a.gtk_main_quit)(),
        }
    }
    0
}

unsafe fn on(what: P, signal: &CStr, f: *const c_void) {
    (api().g_signal_connect_data)(what, signal.as_ptr(), f, null_mut(), null(), 0);
}

static LIBRARY: OnceLock<libloading::Library> = OnceLock::new();

fn library() -> Option<&'static libloading::Library> {
    let names = ["libwebkit2gtk-4.1.so.0", "libwebkit2gtk-4.0.so.37"];
    // SAFETY: the system's own GTK and WebKit; loading them runs their usual start-up code.
    let found = names
        .iter()
        .find_map(|n| unsafe { libloading::Library::new(n) }.ok())?;
    Some(LIBRARY.get_or_init(|| found))
}

/// A page can only reach the hosts that were approved, whatever part of it asks and in
/// whatever way: everything else is sent to a proxy that isn't there. (Cancelling requests
/// one by one misses connections, workers and redirects.) A name here covers its subdomains.
unsafe fn only(manager: P, hosts: &str) -> Result<(), String> {
    const CUSTOM: c_int = 2;
    let hosts: Result<Vec<CString>, _> = hosts.split(' ').map(CString::new).collect();
    let hosts = hosts.map_err(|e| e.to_string())?;
    let mut list: Vec<*const c_char> = hosts.iter().map(|h| h.as_ptr()).collect();
    list.push(null());
    let a = api();
    let nowhere = c"http://127.0.0.1:0".as_ptr();
    let settings = (a.webkit_network_proxy_settings_new)(nowhere, list.as_ptr());
    (a.webkit_website_data_manager_set_network_proxy_settings)(manager, CUSTOM, settings);
    Ok(())
}

/// `hubba web-view`: only started by hubba.
pub fn helper() {
    let Some(web) = library() else {
        say("failed missing");
        return;
    };
    if let Err(e) = run(web) {
        eprintln!("hubba web page: {e}");
        say("failed broken");
    }
}

fn run(web: &'static libloading::Library) -> Result<(), String> {
    // Really variadic; the callee reads pairs until null.
    type New = unsafe extern "C" fn(*const c_char, ...) -> P;
    let var = |n: &str| std::env::var(n).map_err(|e| format!("{n}: {e}"));
    let (url, data) = (var("HUBBA_WEB_URL")?, var("HUBBA_WEB_DATA")?);
    let parent: c_ulong = var("HUBBA_WEB_PARENT")?.parse().map_err(|_| "parent")?;
    let hosts = var("HUBBA_WEB_HOSTS")?;
    let _ = HOME.set(url.clone());
    let c = |s: &str| CString::new(s).map_err(|e| e.to_string());
    // SAFETY: signatures as in the GTK 3 and WebKitGTK 4.1 headers; everything runs on this
    // one thread except g_idle_add, which GLib allows from any.
    unsafe {
        let _ = API.set(Api::load(web)?);
        let a = api();
        if (a.gtk_init_check)(null_mut(), null_mut()) == 0 {
            return Err("GTK could not start".into());
        }
        // Newer WebKits make the page larger on a screen with small pixels by themselves,
        // older ones only its letters. Neither here: hubba says how large it is (`look`).
        let settings = (a.gtk_settings_get_default)();
        set(settings, c"gtk-xft-dpi", 96 * 1024);
        let new = web
            .get::<New>(b"webkit_website_data_manager_new\0")
            .map_err(|e| e.to_string())?;
        let (base, cache) = (c(&data)?, c(&format!("{data}/cache"))?);
        let manager = new(
            c"base-data-directory".as_ptr(),
            base.as_ptr(),
            c"base-cache-directory".as_ptr(),
            cache.as_ptr(),
            null::<c_char>(),
        );
        only(manager, &hosts)?;
        let context = (a.webkit_web_context_new_with_website_data_manager)(manager);
        let cookies = (a.webkit_web_context_get_cookie_manager)(context);
        let file = c(&format!("{data}/cookies.sqlite"))?;
        (a.webkit_cookie_manager_set_persistent_storage)(cookies, file.as_ptr(), 1);
        on(context, c"download-started", download as *const c_void);
        let view = (a.webkit_web_view_new_with_context)(context);
        let settings = (a.webkit_web_view_get_settings)(view);
        (a.webkit_settings_set_enable_fullscreen)(settings, 0);
        // Its connections don't go through a proxy.
        (a.webkit_settings_set_enable_webrtc)(settings, 0);
        for (signal, f) in [
            (c"decide-policy", decide as *const c_void),
            (c"create", no_window as *const c_void),
            (c"context-menu", no_menu as *const c_void),
            (c"permission-request", permission as *const c_void),
            (c"load-changed", load as *const c_void),
            (c"load-failed", failed as *const c_void),
            (c"load-failed-with-tls-errors", no_trust as *const c_void),
            (c"web-process-terminated", ended as *const c_void),
            (c"button-press-event", pressed as *const c_void),
            (c"key-press-event", key as *const c_void),
        ] {
            on(view, signal, f);
        }
        let _ = VIEW.set(view as usize);
        let plug = (a.gtk_plug_new)(parent);
        (a.gtk_container_add)(plug, view);
        (a.gtk_widget_realize)(plug);
        (a.gtk_widget_show_all)(plug);
        let _ = PLUG.set(plug as usize);
        hear_keys(false);
        say(&format!("plug {}", (a.gtk_plug_get_id)(plug)));
        (a.webkit_web_view_load_uri)(view, c(&url)?.as_ptr());
        std::thread::spawn(move || {
            let order = |line: String| {
                ORDERS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push_back(line);
                (api().g_idle_add)(orders, null_mut());
            };
            std::io::stdin()
                .lines()
                .map_while(Result::ok)
                .for_each(order);
            order("quit".into()); // hubba is gone
        });
        (a.gtk_main)();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helps_where_it_can() {
        let mint = "NAME=\"Linux Mint\"\nID=linuxmint\nID_LIKE=\"ubuntu debian\"\n";
        assert!(missing(mint).command.unwrap().contains("apt"));
        let deck = missing("ID=steamos\nID_LIKE=arch\n");
        assert!(deck.command.is_none() && deck.text.contains("Steam Deck"));
        assert!(missing("").text.contains("webkit2gtk-4.1"));
    }

    #[test]
    fn keys_as_x11_has_them() {
        let sent = |k: &str| sent(Keys::parse(k).unwrap()).unwrap();
        assert_eq!(sent("Ctrl+K"), "4:107");
        assert_eq!(sent("Ctrl+Shift+K"), "5:107");
        assert_eq!(sent("Alt+Left"), "8:65361");
        assert_eq!(sent("F5"), "0:65474");
        assert_eq!(sent("Ctrl+Comma"), "4:44");
        assert_eq!(sent("Ctrl+3"), "4:51");
    }
}
