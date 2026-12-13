//! The bar on Windows: a layered tool window that never activates
//! (`WS_EX_NOACTIVATE`, `MA_NOACTIVATE`), so clicking it or showing it never takes the
//! focus from the program being typed in. Its picture goes in with
//! `UpdateLayeredWindow`, round corners and all.

use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver, Sender};

use hubba_core::egui::{pos2, Rect};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW,
    PostThreadMessageW, RegisterClassW, SetCursor, SetWindowPos, ShowWindow, SystemParametersInfoW,
    TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, IDC_HAND, MA_NOACTIVATE, MSG,
    SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA,
    WM_APP, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_QUIT, WM_SETCURSOR, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::{OnStop, Painter};

/// The pointer left the window (asked for with `TrackMouseEvent`). Its constant lives
/// in windows-sys' `Win32_UI_Controls`, a big feature for one number.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// "Look at the channel": sent to the bar's thread.
const WM_BAR: u32 = WM_APP + 41;

pub struct Bar {
    tx: Sender<Option<String>>,
    thread_id: u32,
}

impl Bar {
    pub fn start(on_stop: OnStop) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let (started_tx, started) = mpsc::channel();
        std::thread::Builder::new()
            .name("hubba-bar".into())
            .spawn(move || run(rx, on_stop, &started_tx))
            .ok()?;
        let thread_id = started.recv().ok().flatten()?;
        Some(Self { tx, thread_id })
    }

    pub fn show(&self, device: Option<String>) {
        if self.tx.send(device).is_ok() {
            // SAFETY: a plain message to the bar's own thread.
            unsafe { PostThreadMessageW(self.thread_id, WM_BAR, 0, 0) };
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        // SAFETY: a plain message to the bar's own thread; it ends its loop.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
    }
}

struct State {
    hwnd: HWND,
    painter: Painter,
    device: Option<String>,
    hover: bool,
    stop: Rect,
    on_stop: OnStop,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn run(rx: Receiver<Option<String>>, on_stop: OnStop, started: &Sender<Option<u32>>) {
    // Real pixels, so the picture is sharp at any display scale.
    // SAFETY: switches only this thread, which is ours.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let class = wide("hubba-bar");
    let title = wide("hubba");
    // SAFETY: standard window class and window creation; the strings outlive the calls.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&raw const wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        let _ = started.send(None);
        return;
    }
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            hwnd,
            painter: Painter::new(),
            device: None,
            hover: false,
            stop: Rect::NOTHING,
            on_stop,
        });
    });
    // SAFETY: plain query.
    let _ = started.send(Some(unsafe { GetCurrentThreadId() }));
    // SAFETY: a standard message loop; it ends with WM_QUIT from `Bar::drop`.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_BAR && msg.hwnd.is_null() {
                let mut last = None;
                while let Ok(d) = rx.try_recv() {
                    last = Some(d);
                }
                if let Some(device) = last {
                    with_state(|st| {
                        st.device = device;
                        st.hover = false;
                        st.update();
                    });
                }
                continue;
            }
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(st) = s.as_mut() {
                f(st);
            }
        }
    });
}

impl State {
    /// Draw the bar for the current device and show it, or hide it.
    fn update(&mut self) {
        let Some(device) = self.device.clone() else {
            // SAFETY: our own window.
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            return;
        };
        // SAFETY: plain query.
        let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let pic = self.painter.draw(&device, scale, self.hover, true);
        self.stop = pic.stop;
        // The middle of the main monitor's top edge (above the taskbar, if it's up there).
        let mut work: RECT = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        // SAFETY: SPI_GETWORKAREA writes one RECT.
        unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0) };
        let at = POINT {
            x: work.left + (work.right - work.left - pic.w as i32) / 2,
            y: work.top + (8.0 * scale).round() as i32,
        };
        // SAFETY: a top-down 32-bit DIB of exactly the picture's size, filled from the
        // picture and handed to UpdateLayeredWindow; every handle is released after.
        unsafe {
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: pic.w as i32,
                biHeight: -(pic.h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bmp = CreateDIBSection(
                dc,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                null_mut(),
                0,
            );
            if !bmp.is_null() && !bits.is_null() {
                std::ptr::copy_nonoverlapping(pic.bgra.as_ptr(), bits.cast::<u8>(), pic.bgra.len());
                let old = SelectObject(dc, bmp);
                let size = SIZE {
                    cx: pic.w as i32,
                    cy: pic.h as i32,
                };
                let from = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    self.hwnd,
                    screen,
                    &raw const at,
                    &raw const size,
                    dc,
                    &raw const from,
                    0,
                    &raw const blend,
                    ULW_ALPHA,
                );
                SelectObject(dc, old);
            }
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn set_hover(&mut self, hover: bool) {
        if hover != self.hover {
            self.hover = hover;
            self.update();
        }
    }
}

fn mouse_at(lparam: LPARAM) -> hubba_core::egui::Pos2 {
    let x = (lparam & 0xffff) as u16 as i16;
    let y = ((lparam >> 16) & 0xffff) as u16 as i16;
    pos2(x.into(), y.into())
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        // Clicking the bar must not take the focus from what is being typed in.
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let at = mouse_at(lparam);
            with_state(|st| st.set_hover(st.stop.contains(at)));
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: asks for one WM_MOUSELEAVE on our own window.
            unsafe { TrackMouseEvent(&raw mut track) };
            return 0;
        }
        WM_MOUSELEAVE => {
            with_state(|st| st.set_hover(false));
            return 0;
        }
        WM_SETCURSOR => {
            let mut hover = false;
            with_state(|st| hover = st.hover);
            if hover {
                // SAFETY: a system cursor.
                unsafe { SetCursor(LoadCursorW(null_mut(), IDC_HAND)) };
                return 1;
            }
        }
        WM_LBUTTONUP => {
            let at = mouse_at(lparam);
            let mut pressed = false;
            with_state(|st| pressed = st.stop.contains(at));
            if pressed {
                with_state(|st| (st.on_stop)());
            }
            return 0;
        }
        _ => {}
    }
    // SAFETY: everything else gets the default handling.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
