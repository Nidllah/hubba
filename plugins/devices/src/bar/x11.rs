//! The bar on Linux: an override-redirect X window. The window manager leaves such
//! windows alone, so it never gets the focus and sits where we put it. Under Wayland
//! hubba runs through Xwayland (T-76), so this covers the Steam Deck too.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux,
    EventMask, ImageFormat, StackMode, VisualClass, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::{OnStop, Painter, Picture};

pub struct Bar {
    tx: Sender<Option<String>>,
}

impl Bar {
    pub fn start(on_stop: OnStop) -> Option<Self> {
        std::env::var_os("DISPLAY")?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("hubba-bar".into())
            .spawn(move || run(&rx, &on_stop))
            .ok()?;
        Some(Self { tx })
    }

    pub fn show(&self, device: Option<String>) {
        let _ = self.tx.send(device);
    }
}

/// How often X is looked at while the bar shows (hover, clicks). Hidden, the thread
/// just waits.
const POLL: Duration = Duration::from_millis(30);

fn run(rx: &Receiver<Option<String>>, on_stop: &OnStop) {
    let mut win: Option<Window> = None;
    let mut painter: Option<Painter> = None;
    let mut device: Option<String> = None;
    loop {
        let next = if device.is_some() {
            match rx.recv_timeout(POLL) {
                Ok(d) => Some(d),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(d) => Some(d),
                Err(_) => return,
            }
        };
        if let Some(d) = next {
            device = d;
            match &device {
                Some(name) => {
                    if win.is_none() {
                        win = Window::open().map_err(|e| eprintln!("hubba bar: {e}")).ok();
                    }
                    if let Some(w) = win.as_mut() {
                        let p = painter.get_or_insert_with(Painter::new);
                        w.hover = false;
                        w.look_again();
                        w.show(p, name);
                    }
                }
                None => {
                    if let Some(w) = win.as_mut() {
                        w.hide();
                    }
                }
            }
        }
        if let (Some(w), Some(name), Some(p)) = (win.as_mut(), device.as_deref(), painter.as_mut())
        {
            if w.events(p, name) {
                on_stop();
            }
        }
    }
}

struct Window {
    conn: RustConnection,
    root: u32,
    id: u32,
    gc: u32,
    depth: u8,
    rounded: bool,
    scale: f32,
    /// The monitor to show on: (x, y, width).
    monitor: (i32, i32, i32),
    /// The "Stop" button, in window pixels.
    stop: hubba_core::egui::Rect,
    hover: bool,
    hand: u32,
    pic: Option<Picture>,
}

impl Window {
    fn open() -> Result<Self, String> {
        let (conn, n) = x11rb::connect(None).map_err(|e| format!("no X display ({e})"))?;
        let screen = conn.setup().roots.get(n).ok_or("no X screen")?.clone();
        let err = |e: x11rb::errors::ConnectionError| e.to_string();
        let reply = |e: x11rb::errors::ReplyError| e.to_string();

        // See-through corners need a 32-bit visual and a compositor to show them.
        let cm = conn
            .intern_atom(false, format!("_NET_WM_CM_S{n}").as_bytes())
            .map_err(err)?
            .reply()
            .map_err(reply)?
            .atom;
        let composited = conn
            .get_selection_owner(cm)
            .map_err(err)?
            .reply()
            .is_ok_and(|r| r.owner != 0);
        let argb = screen
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.class == VisualClass::TRUE_COLOR)
            .map(|v| v.visual_id);
        let id = conn.generate_id().map_err(|e| e.to_string())?;
        let mask = EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::LEAVE_WINDOW
            | EventMask::EXPOSURE;
        let (depth, rounded) = match argb.filter(|_| composited) {
            Some(visual) => {
                let cmap = conn.generate_id().map_err(|e| e.to_string())?;
                conn.create_colormap(ColormapAlloc::NONE, cmap, screen.root, visual)
                    .map_err(err)?;
                let aux = CreateWindowAux::new()
                    .background_pixel(0)
                    .border_pixel(0)
                    .colormap(cmap)
                    .override_redirect(1)
                    .event_mask(mask);
                conn.create_window(
                    32,
                    id,
                    screen.root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    visual,
                    &aux,
                )
                .map_err(err)?;
                (32, true)
            }
            None => {
                let aux = CreateWindowAux::new()
                    .background_pixel(screen.black_pixel)
                    .override_redirect(1)
                    .event_mask(mask);
                conn.create_window(
                    screen.root_depth,
                    id,
                    screen.root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    screen.root_visual,
                    &aux,
                )
                .map_err(err)?;
                (screen.root_depth, false)
            }
        };
        let _ = conn.change_property8(
            x11rb::protocol::xproto::PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"hubba",
        );
        let gc = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_gc(gc, id, &CreateGCAux::new()).map_err(err)?;
        // The pointing hand from the standard cursor font, for "Stop".
        let hand = (|| {
            let font = conn.generate_id().ok()?;
            conn.open_font(font, b"cursor").ok()?;
            let c = conn.generate_id().ok()?;
            conn.create_glyph_cursor(c, font, font, 60, 61, 0, 0, 0, 0xffff, 0xffff, 0xffff)
                .ok()?;
            let _ = conn.close_font(font);
            Some(c)
        })()
        .unwrap_or(0);
        let monitor = (0, 0, i32::from(screen.width_in_pixels));
        conn.flush().map_err(err)?;
        let mut window = Self {
            conn,
            root: screen.root,
            id,
            gc,
            depth,
            rounded,
            scale: 1.0,
            monitor,
            stop: hubba_core::egui::Rect::NOTHING,
            hover: false,
            hand,
            pic: None,
        };
        window.look_again();
        Ok(window)
    }

    /// Where the main monitor is now, and the desktop's scale: a monitor may have been
    /// unplugged since the bar last showed, and it would show where that one was.
    fn look_again(&mut self) {
        if let Some(m) = primary_monitor(&self.conn, self.root) {
            self.monitor = m;
        }
        self.scale = xft_scale(&self.conn, self.root).unwrap_or(1.0);
    }

    fn show(&mut self, painter: &mut Painter, device: &str) {
        let pic = painter.draw(device, self.scale, self.hover, self.rounded);
        let (mx, my, mw) = self.monitor;
        let x = mx + (mw - pic.w as i32) / 2;
        let y = my + (8.0 * self.scale).round() as i32;
        let aux = ConfigureWindowAux::new()
            .x(x)
            .y(y)
            .width(pic.w)
            .height(pic.h)
            .stack_mode(StackMode::ABOVE);
        let _ = self.conn.configure_window(self.id, &aux);
        let _ = self.conn.map_window(self.id);
        self.stop = pic.stop;
        self.pic = Some(pic);
        self.paint();
    }

    fn hide(&mut self) {
        let _ = self.conn.unmap_window(self.id);
        let _ = self.conn.flush();
        self.pic = None;
    }

    fn paint(&self) {
        let Some(pic) = &self.pic else { return };
        // In bands, so no request is too big for the X server.
        let row = pic.w as usize * 4;
        let rows = (128 * 1024 / row.max(1)).max(1);
        for (i, band) in pic.bgra.chunks(row * rows).enumerate() {
            let h = (band.len() / row) as u16;
            let y = (i * rows) as i16;
            let _ = self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.id,
                self.gc,
                pic.w as u16,
                h,
                0,
                y,
                0,
                self.depth,
                band,
            );
        }
        let _ = self.conn.flush();
    }

    /// Handle what X sent. True when "Stop" was pressed.
    fn events(&mut self, painter: &mut Painter, device: &str) -> bool {
        let mut stop = false;
        let mut hover = self.hover;
        let mut expose = false;
        while let Ok(Some(ev)) = self.conn.poll_for_event() {
            match ev {
                Event::MotionNotify(m) => {
                    hover = self
                        .stop
                        .contains(hubba_core::egui::pos2(m.event_x.into(), m.event_y.into()));
                }
                Event::LeaveNotify(_) => hover = false,
                Event::ButtonRelease(b) if b.detail == 1 => {
                    let at = hubba_core::egui::pos2(b.event_x.into(), b.event_y.into());
                    stop |= self.stop.contains(at);
                }
                Event::Expose(_) => expose = true,
                _ => {}
            }
        }
        if hover != self.hover {
            self.hover = hover;
            let cursor = if hover { self.hand } else { 0 };
            let aux = x11rb::protocol::xproto::ChangeWindowAttributesAux::new().cursor(cursor);
            let _ = self.conn.change_window_attributes(self.id, &aux);
            self.show(painter, device);
        } else if expose {
            self.paint();
        }
        stop
    }
}

/// The primary monitor (RandR): x, y and width in X pixels.
fn primary_monitor(conn: &RustConnection, root: u32) -> Option<(i32, i32, i32)> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let reply = conn.randr_get_monitors(root, true).ok()?.reply().ok()?;
    let m = reply
        .monitors
        .iter()
        .find(|m| m.primary)
        .or(reply.monitors.first())?;
    Some((m.x.into(), m.y.into(), m.width.into()))
}

/// The desktop's scale from `Xft.dpi` (96 = 1.0), as GTK and Qt read it.
fn xft_scale(conn: &RustConnection, root: u32) -> Option<f32> {
    let prop = conn
        .get_property(
            false,
            root,
            AtomEnum::RESOURCE_MANAGER,
            AtomEnum::STRING,
            0,
            1 << 16,
        )
        .ok()?
        .reply()
        .ok()?;
    let text = String::from_utf8_lossy(&prop.value);
    text.lines()
        .find_map(|l| l.strip_prefix("Xft.dpi:"))
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map(|dpi| (dpi / 96.0).clamp(1.0, 4.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo};

    /// Needs an X display (e.g. `xvfb-run cargo test`); skipped without one.
    #[test]
    fn the_bar_follows_the_main_monitor() {
        if std::env::var_os("DISPLAY").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return;
        }
        let _x = crate::input::X_DISPLAY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut w = Window::open().unwrap();
        let (x, y, width) = w.monitor;
        // Another main monitor, as when a laptop is put in its dock.
        let name = w.conn.intern_atom(false, b"hubba-test").unwrap();
        let name = name.reply().unwrap().atom;
        let main = MonitorInfo {
            name,
            primary: true,
            x: 300,
            y: 200,
            width: 320,
            height: 240,
            width_in_millimeters: 300,
            height_in_millimeters: 200,
            ..MonitorInfo::default()
        };
        let set = w.conn.randr_set_monitor(w.root, main).unwrap();
        set.check().unwrap();
        w.look_again();
        let docked = w.monitor;
        let gone = w.conn.randr_delete_monitor(w.root, name).unwrap();
        gone.check().unwrap();
        w.look_again();
        assert_eq!(docked, (300, 200, 320));
        assert_eq!(w.monitor, (x, y, width));
    }
}
