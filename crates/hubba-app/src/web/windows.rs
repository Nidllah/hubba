//! Windows: WebView2, in a child window of hubba's. (The page itself runs in processes of
//! WebView2's own.)

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Duration;

use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use hubba_core::egui::{self, Key};
use hubba_core::shortcuts::Keys;
use hubba_core::web_page::{self, may_go, InUse, Problem};
// `allow`, not `expect`: clippy doesn't look for this in test builds.
#[allow(clippy::wildcard_imports)] // some fifty names, all of WebView2's own
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CoTaskMemPWSTR, ContentLoadingEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    FocusChangedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    TrySuspendCompletedHandler,
};
use windows::core::{w, Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, SetFocus, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SetWindowPos, ShowWindow,
    HWND_TOP, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNA, WINDOW_EX_STYLE, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
};

use super::{Event, Failure, Look, Open, Place};

struct Shared {
    /// `None` until WebView2 has started.
    controller: RefCell<Option<ICoreWebView2Controller>>,
    url: RefCell<String>,
    look: RefCell<Look>,
    size: Cell<(i32, i32)>,
    shown: Cell<bool>,
    /// There has been something to see.
    loaded: Cell<bool>,
    events: RefCell<VecDeque<Event>>,
    ctx: egui::Context,
}

impl Shared {
    fn say(&self, e: Event) {
        self.events.borrow_mut().push_back(e);
        self.ctx.request_repaint();
    }

    /// The page is on its way to `to`. `true`: not allowed, stop it.
    fn stops(&self, to: String, by_user: bool) -> bool {
        if may_go(&self.url.borrow(), &to) {
            return false;
        }
        if by_user {
            self.say(Event::Link(to));
        } else if !self.loaded.get() {
            self.say(Event::SentOn(to));
        }
        true
    }

    /// Dark or light, and as large as the rest of hubba. (The screen's own scale is
    /// WebView2's business.)
    fn show_look(&self, c: &ICoreWebView2Controller) {
        let look = self.look.borrow();
        let scheme = if look.dark {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
        } else {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
        };
        // SAFETY: COM calls on the window's own thread. A WebView2 that is too old for one
        // says so, and looks a little different.
        unsafe {
            let _ = c.SetZoomFactor(f64::from(look.zoom));
            let _ = c
                .CoreWebView2()
                .and_then(|w| w.cast::<ICoreWebView2_13>())
                .and_then(|w| w.Profile())
                .and_then(|p| p.SetPreferredColorScheme(scheme));
        }
    }
}

pub struct View {
    parent: HWND,
    window: HWND,
    shared: Rc<Shared>,
    in_use: Option<InUse>,
}

fn say_why(e: impl std::fmt::Display) -> Problem {
    format!("The web page could not be shown: {e}").into()
}

/// What can reach a page's own host and the others approved with it, and nothing else.
/// (Cancelling a request hides the answer, but it may already be on its way.)
fn only(page: &web_page::Page) -> String {
    let hosts = web_page::host(&page.url).into_iter();
    let mut rules = "MAP * ~NOTFOUND".to_owned();
    for host in hosts.chain(page.also.iter().cloned()) {
        let _ = write!(rules, ", EXCLUDE {host}");
        if host.parse::<std::net::IpAddr>().is_err() {
            let _ = write!(rules, ", EXCLUDE *.{host}");
        }
    }
    format!("--host-resolver-rules=\"{rules}\"")
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes the message on unchanged.
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Why there is nothing to see, if so. (An answer like "not found" is something to see.)
fn failure(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<Failure> {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => Some(Failure::Certificate),
        COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE
        | COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT
        | COREWEBVIEW2_WEB_ERROR_STATUS_ERROR_HTTP_INVALID_SERVER_RESPONSE
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
        | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED
        | COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED
        | COREWEBVIEW2_WEB_ERROR_STATUS_UNEXPECTED_ERROR => Some(Failure::NoAnswer),
        _ => None,
    }
}

/// Windows' number for a key. `None` for a few keys nobody has as a shortcut.
fn number(key: Key) -> Option<u32> {
    let name = key.name();
    Some(match key {
        Key::Backspace => 0x08,
        Key::Enter => 0x0d,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::End => 0x23,
        Key::Home => 0x24,
        Key::ArrowLeft => 0x25,
        Key::ArrowUp => 0x26,
        Key::ArrowRight => 0x27,
        Key::ArrowDown => 0x28,
        Key::Delete => 0x2e,
        Key::Comma => 0xbc,
        Key::Period => 0xbe,
        // Letters and digits have their capital's number.
        _ if name.len() == 1 => name.as_bytes()[0].to_ascii_uppercase().into(),
        _ => 0x6f + name.strip_prefix('F')?.parse::<u32>().ok()?,
    })
}

fn take(p: PWSTR) -> String {
    CoTaskMemPWSTR::from(p).to_string()
}

impl View {
    pub fn open(ctx: &egui::Context, frame: &eframe::Frame, o: Open<'_>) -> Result<Self, Problem> {
        let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|h| h.as_raw()) else {
            return Err(say_why("there is no window"));
        };
        let parent = HWND(h.hwnd.get() as *mut _);
        let mut version = PWSTR::null();
        // SAFETY: gives back text of its own, or an error if there is no WebView2.
        let there = unsafe { GetAvailableCoreWebView2BrowserVersionString(None, &raw mut version) };
        if there.is_err() || take(version).is_empty() {
            return Err(super::missing());
        }
        let shared = Rc::new(Shared {
            controller: RefCell::new(None),
            url: RefCell::new(o.page.url.clone()),
            look: RefCell::new(o.look.clone()),
            size: Cell::new((1, 1)),
            shown: Cell::new(false),
            loaded: Cell::new(false),
            events: RefCell::default(),
            ctx: ctx.clone(),
        });
        // SAFETY: Win32 and COM calls on the window's own thread, with live handles.
        let window = unsafe { Self::start(parent, &shared, o.page) }.map_err(say_why)?;
        Ok(Self {
            parent,
            window,
            shared,
            in_use: Some(o.in_use),
        })
    }

    unsafe fn start(
        parent: HWND,
        shared: &Rc<Shared>,
        page: &web_page::Page,
    ) -> windows::core::Result<HWND> {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("hubba-web"),
            ..Default::default()
        };
        RegisterClassW(&raw const class); // again is harmless
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("hubba-web"),
            w!(""),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(parent),
            None,
            Some(instance.into()),
            None,
        )?;
        let s = shared.clone();
        let ready =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                let Some(env) = result.ok().and(env) else {
                    s.say(Event::Failed(Failure::Broken));
                    return Ok(());
                };
                let s2 = s.clone();
                env.CreateCoreWebView2Controller(
                    window,
                    &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                        move |result, controller| {
                            let done = result.and_then(|()| match controller {
                                Some(c) => Self::ready(&s2, &c),
                                None => Err(windows::core::Error::empty()),
                            });
                            if let Err(e) = done {
                                eprintln!("hubba web page: {e}");
                                s2.say(Event::Failed(Failure::Broken));
                            }
                            Ok(())
                        },
                    )),
                )
            }));
        let options = CoreWebView2EnvironmentOptions::default();
        options.set_additional_browser_arguments(only(page));
        let options: ICoreWebView2EnvironmentOptions = options.into();
        CreateCoreWebView2EnvironmentWithOptions(
            None,
            &HSTRING::from(page.data.as_os_str()),
            &options,
            &ready,
        )?;
        Ok(window)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one short closure per thing it may not do"
    )]
    unsafe fn ready(s: &Rc<Shared>, c: &ICoreWebView2Controller) -> windows::core::Result<()> {
        let web = c.CoreWebView2()?;
        let set = web.Settings()?;
        set.SetIsWebMessageEnabled(false)?;
        set.SetAreHostObjectsAllowed(false)?;
        set.SetAreDevToolsEnabled(false)?;
        set.SetAreDefaultContextMenusEnabled(false)?;
        set.SetIsStatusBarEnabled(false)?;
        let mut token = 0;

        let s1 = s.clone();
        let going = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                let (mut to, mut by_user) = (PWSTR::null(), BOOL::default());
                a.Uri(&raw mut to)?;
                a.IsUserInitiated(&raw mut by_user)?;
                if s1.stops(take(to), by_user.as_bool()) {
                    a.SetCancel(true)?;
                }
            }
            Ok(())
        }));
        web.add_NavigationStarting(&going, &raw mut token)?;
        web.add_FrameNavigationStarting(&going, &raw mut token)?;

        let s1 = s.clone();
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |web, args| {
                if let Some(a) = args {
                    let (mut to, mut by_user) = (PWSTR::null(), BOOL::default());
                    a.Uri(&raw mut to)?;
                    a.IsUserInitiated(&raw mut by_user)?;
                    a.SetHandled(true)?;
                    let (to, by_user) = (take(to), by_user.as_bool());
                    // One that stays at the same address opens here instead.
                    if !s1.stops(to.clone(), by_user) && by_user {
                        if let Some(web) = web {
                            web.Navigate(&HSTRING::from(to))?;
                        }
                    }
                }
                Ok(())
            })),
            &raw mut token,
        )?;

        // Camera, microphone, location, notifications…
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                args.map_or(Ok(()), |a| a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
            })),
            &raw mut token,
        )?;
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    a.SetCancel(true)?;
                    a.SetHandled(true)?;
                }
                Ok(())
            })),
            &raw mut token,
        )?;

        let s1 = s.clone();
        web.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                let mut error = BOOL::default();
                if let Some(a) = args {
                    a.IsErrorPage(&raw mut error)?;
                }
                if !error.as_bool() {
                    s1.loaded.set(true);
                    s1.say(Event::Loaded);
                }
                Ok(())
            })),
            &raw mut token,
        )?;
        let s1 = s.clone();
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                if let Some(a) = args {
                    a.WebErrorStatus(&raw mut status)?;
                }
                if let Some(why) = failure(status) {
                    s1.say(Event::Failed(why));
                }
                Ok(())
            })),
            &raw mut token,
        )?;
        let s1 = s.clone();
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(a) = args {
                    a.ProcessFailedKind(&raw mut kind)?;
                }
                // WebView2 starts its other processes again by itself.
                if [
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
                ]
                .contains(&kind)
                {
                    s1.say(Event::Failed(Failure::Broken));
                }
                Ok(())
            })),
            &raw mut token,
        )?;
        let s1 = s.clone();
        c.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                s1.say(Event::Focus);
                Ok(())
            })),
            &raw mut token,
        )?;
        let s1 = s.clone();
        c.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let (mut key, mut kind) = (0, COREWEBVIEW2_KEY_EVENT_KIND::default());
                    a.VirtualKey(&raw mut key)?;
                    a.KeyEventKind(&raw mut kind)?;
                    let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
                    let held = |k: VIRTUAL_KEY| GetKeyState(k.0.into()) < 0;
                    let now = (held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT));
                    let look = s1.look.borrow();
                    let ours = |k: &&Keys| {
                        (k.command, k.alt, k.shift) == now && number(k.key) == Some(key)
                    };
                    if let Some(keys) = look.keys.iter().find(ours).filter(|_| down) {
                        a.SetHandled(true)?;
                        s1.say(Event::Keys(*keys));
                    }
                }
                Ok(())
            })),
            &raw mut token,
        )?;

        let (w, h) = s.size.get();
        c.SetBounds(RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        })?;
        s.show_look(c);
        c.SetIsVisible(s.shown.get())?;
        web.Navigate(&HSTRING::from(s.url.borrow().as_str()))?;
        *s.controller.borrow_mut() = Some(c.clone());
        Ok(())
    }

    pub fn go(&mut self, url: &str) {
        url.clone_into(&mut self.shared.url.borrow_mut());
        // Until WebView2 has started, that is where it will go.
        if let Some(c) = &*self.shared.controller.borrow() {
            // SAFETY: COM calls on the window's own thread.
            let _ = unsafe {
                c.CoreWebView2()
                    .and_then(|w| w.Navigate(&HSTRING::from(url)))
            };
        }
    }

    pub fn look(&mut self, look: &Look) {
        *self.shared.look.borrow_mut() = look.clone();
        if let Some(c) = &*self.shared.controller.borrow() {
            self.shared.show_look(c);
        }
    }

    pub fn place(&mut self, place: &Place) {
        let (at, seen) = (place.at, place.visible);
        let (w, h) = (at.w.max(1), at.h.max(1));
        // SAFETY: live handles on the window's own thread; the system owns the region after
        // SetWindowRgn.
        unsafe {
            let _ = EnableWindow(self.window, !place.blocked);
            let top = Some(HWND_TOP);
            let _ = SetWindowPos(self.window, top, at.x, at.y, w, h, SWP_NOACTIVATE);
            let all = CreateRectRgn(seen.x, seen.y, seen.x + seen.w, seen.y + seen.h);
            for p in &place.holes {
                let cut = CreateRectRgn(p.x, p.y, p.x + p.w, p.y + p.h);
                CombineRgn(Some(all), Some(all), Some(cut), RGN_DIFF);
                let _ = DeleteObject(cut.into());
            }
            SetWindowRgn(self.window, Some(all), true);
            let sized = self.shared.size.replace((w, h)) != (w, h);
            let newly = !self.shared.shown.replace(true);
            if let Some(c) = &*self.shared.controller.borrow() {
                if sized || newly {
                    let _ = c.SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    });
                }
                // Its lists and tooltips are windows of their own, next to it.
                let _ = c.NotifyParentWindowPositionChanged();
                if newly {
                    if let Ok(web) = c.CoreWebView2().and_then(|w| w.cast::<ICoreWebView2_3>()) {
                        let _ = web.Resume();
                    }
                    let _ = c.SetIsVisible(true);
                }
            }
            if newly {
                let _ = ShowWindow(self.window, SW_SHOWNA);
            }
        }
    }

    pub fn hide(&mut self) {
        self.shared.shown.set(false);
        // SAFETY: as in `place`.
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
            if let Some(c) = &*self.shared.controller.borrow() {
                let _ = c.SetIsVisible(false);
                // Asleep: no scripts, no live updates, less memory.
                if let Ok(web) = c.CoreWebView2().and_then(|w| w.cast::<ICoreWebView2_3>()) {
                    let done = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                    let _ = web.TrySuspend(&done);
                }
            }
        }
    }

    pub fn focus_hubba(&mut self) {
        // SAFETY: a live handle on the window's own thread.
        let _ = unsafe { SetFocus(Some(self.parent)) };
    }

    pub fn events(&mut self) -> Vec<Event> {
        self.shared.events.borrow_mut().drain(..).collect()
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: as in `place`.
        unsafe {
            if let Some(c) = self.shared.controller.borrow_mut().take() {
                let _ = c.Close();
            }
            let _ = DestroyWindow(self.window);
        }
        // Its processes write a little longer.
        let in_use = self.in_use.take();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            drop(in_use);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_as_windows_has_them() {
        let number = |k: &str| number(Keys::parse(k).unwrap().key);
        assert_eq!(number("Ctrl+K"), Some(0x4b));
        assert_eq!(number("Ctrl+3"), Some(0x33));
        assert_eq!(number("Alt+Left"), Some(0x25));
        assert_eq!(number("F5"), Some(0x74));
    }

    #[test]
    fn only_the_approved_hosts() {
        let page = web_page::Page {
            url: "https://a.b:81/x".into(),
            also: vec!["c.d".into(), "::1".into()],
            data: std::path::PathBuf::new(),
            rect: egui::Rect::NOTHING,
            visible: egui::Rect::NOTHING,
        };
        let rules = "MAP * ~NOTFOUND, EXCLUDE a.b, EXCLUDE *.a.b, EXCLUDE c.d, EXCLUDE *.c.d, \
                     EXCLUDE ::1";
        assert_eq!(only(&page), format!("--host-resolver-rules=\"{rules}\""));
    }
}
