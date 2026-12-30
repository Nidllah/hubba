//! The tray icon (system tray on Windows, panel on Linux, menu bar on macOS).
//!
//! While hubba sits in the tray, the window is hidden but the app keeps running, so wifi
//! device discovery, clipboard sharing and task sync keep working. The tray offers
//! "Open hubba" and "Quit hubba"; a left click on the icon opens the window too.
//!
//! While a plugin has something to notice ([`hubba_core::Plugin::tray_note`], e.g. another
//! device controlling this computer), the icon wears a small dot and the note is its
//! tooltip. The dot is orange while something waits for the person's answer
//! ([`hubba_core::NavStatus::Waiting`]). The pictures are made once per theme (the icon is the theme's, see
//! [`crate::app_icon`]); switching costs nothing per frame.
//!
//! Events arrive on other threads (or inside the OS message loop), so they are put in a
//! channel and the window is woken with `request_repaint`; [`Tray::poll`] reads them in
//! `App::logic`, which eframe runs even while the window is hidden.

use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui;
use hubba_core::theme::Theme;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Something the window should do, asked for by the tray or by a second `hubba` start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Show the window and bring it to the front.
    Show,
    /// Hide the window to the tray (minimize it if there is no tray).
    Hide,
    /// Quit hubba for real.
    Quit,
}

/// Where requests come from: the tray and [`crate::instance`] both send here.
pub struct Requests {
    tx: Sender<Request>,
    rx: Receiver<Request>,
    ctx: egui::Context,
}

impl Requests {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, ctx }
    }

    /// A sender that also wakes the (possibly hidden) window.
    pub fn sender(&self) -> RequestSender {
        RequestSender {
            tx: self.tx.clone(),
            ctx: self.ctx.clone(),
        }
    }

    pub fn poll(&self) -> Option<Request> {
        self.rx.try_recv().ok()
    }
}

#[derive(Clone)]
pub struct RequestSender {
    tx: Sender<Request>,
    ctx: egui::Context,
}

impl RequestSender {
    pub fn send(&self, r: Request) {
        let _ = self.tx.send(r);
        self.ctx.request_repaint();
    }
}

pub struct Tray {
    // Dropping the icon removes it from the tray.
    icon: TrayIcon,
    plain: Icon,
    /// With each [`Dot`].
    dotted: [Icon; 2],
    /// The theme they are from ([`Theme::id`]).
    theme: &'static str,
    /// The note shown now (`None` = plain icon, tooltip "hubba").
    note: Option<(Dot, String)>,
}

/// Why the icon has a dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    /// A plugin has something to notice ([`hubba_core::Plugin::tray_note`]).
    Note,
    /// Something waits for the person's answer ([`hubba_core::NavStatus::Waiting`]).
    Waiting,
}

impl Dot {
    fn color(self) -> [u8; 3] {
        match self {
            // The same light indigo as the dot on the "… is controlling this computer" bar,
            // so the two read as one signal.
            Dot::Note => [0x8b, 0x8c, 0xf8],
            Dot::Waiting => [0xff, 0x8f, 0x57],
        }
    }
}

impl Tray {
    /// Put hubba's icon in the tray. `None` if this desktop has no tray to put it in; then
    /// closing the window quits hubba as before.
    pub fn start(requests: RequestSender, theme: &'static Theme) -> Option<Tray> {
        if !desktop_has_tray() {
            return None;
        }
        let open = MenuItem::new("Open hubba", true, None);
        let quit = MenuItem::new("Quit hubba", true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit])
            .ok()?;
        let (open_id, quit_id): (MenuId, MenuId) = (open.id().clone(), quit.id().clone());

        let r = requests.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            if e.id == open_id {
                r.send(Request::Show);
            } else if e.id == quit_id {
                r.send(Request::Quit);
            }
        })));
        let r = requests;
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                r.send(Request::Show);
            }
        }));

        let (plain, dotted) = tray_icons(theme)?;
        let icon = TrayIconBuilder::new()
            .with_id("hubba")
            .with_tooltip("hubba")
            .with_title("hubba")
            .with_icon(plain.clone())
            .with_menu(Box::new(menu))
            // macOS convention: a click on a menu bar icon opens its menu.
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build();
        match icon {
            Ok(icon) => Some(Tray {
                icon,
                plain,
                dotted,
                theme: theme.id,
                note: None,
            }),
            Err(e) => {
                eprintln!("hubba: no tray icon: {e}");
                None
            }
        }
    }
}

impl Tray {
    /// Show `note` as a dot on the icon and as its tooltip, or go back to the plain icon.
    /// Does nothing when the note didn't change, so it can be called on every wake.
    pub fn set_note(&mut self, note: Option<(Dot, String)>) {
        if note == self.note {
            return;
        }
        let tooltip = note
            .as_ref()
            .map_or_else(|| "hubba".to_owned(), |(_, n)| format!("hubba: {n}"));
        let _ = self.icon.set_tooltip(Some(tooltip));
        self.note = note;
        self.show_icon();
    }

    /// Wear this theme's icon, with the dot if it is there now.
    pub fn set_theme(&mut self, theme: &'static Theme) {
        if theme.id == self.theme {
            return;
        }
        if let Some((plain, dotted)) = tray_icons(theme) {
            (self.plain, self.dotted) = (plain, dotted);
            self.theme = theme.id;
            self.show_icon();
        }
    }

    fn show_icon(&self) {
        let icon = match self.note {
            None => &self.plain,
            Some((Dot::Note, _)) => &self.dotted[0],
            Some((Dot::Waiting, _)) => &self.dotted[1],
        };
        if let Err(e) = self.icon.set_icon(Some(icon.clone())) {
            eprintln!("hubba: tray icon: {e}");
        }
    }
}

/// The icon pictures for the tray: plain and with each [`Dot`].
fn tray_icons(theme: &Theme) -> Option<(Icon, [Icon; 2])> {
    let data = crate::app_icon::tray_picture(theme)?;
    let with = |dot: Dot| {
        let mut rgba = data.rgba.clone();
        add_dot(&mut rgba, data.width, data.height, dot.color());
        Icon::from_rgba(rgba, data.width, data.height).ok()
    };
    let dotted = [with(Dot::Note)?, with(Dot::Waiting)?];
    let plain = Icon::from_rgba(data.rgba, data.width, data.height).ok()?;
    Some((plain, dotted))
}

/// Paint the dot into the top right corner of an RGBA picture, with a transparent ring
/// around it so it stands apart from the icon on light and dark panels alike.
fn add_dot(rgba: &mut [u8], width: u32, height: u32, color: [u8; 3]) {
    let size = width.min(height) as f32;
    let r = size * 0.19; // dot radius
    let ring = size * 0.07; // gap cut out of the icon around it
    let (cx, cy) = (width as f32 - r - size * 0.02, r + size * 0.02);
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (px * px + py * py).sqrt();
            // Coverage with a one-pixel soft edge (anti-aliasing).
            let dot = (r - d + 0.5).clamp(0.0, 1.0);
            let hole = (r + ring - d + 0.5).clamp(0.0, 1.0);
            if hole == 0.0 {
                continue;
            }
            let i = ((y * width + x) * 4) as usize;
            let px = &mut rgba[i..i + 4];
            // Cut the ring out of the icon, then lay the dot on top.
            let under = f32::from(px[3]) * (1.0 - hole);
            let alpha = dot + under / 255.0 * (1.0 - dot);
            for (c, d) in px.iter_mut().zip(color) {
                let v = f32::from(d) * dot + f32::from(*c) * under / 255.0 * (1.0 - dot);
                *c = if alpha > 0.0 {
                    (v / alpha).round().clamp(0.0, 255.0) as u8
                } else {
                    0
                };
            }
            px[3] = (alpha * 255.0).round() as u8;
        }
    }
}

/// Linux: a tray only exists if the panel runs a StatusNotifier host (Cinnamon, KDE, XFCE,
/// MATE and GNOME with the AppIndicator extension do). Without one the icon would be
/// invisible and a hidden window could not be opened again, so don't hide it then.
#[cfg(target_os = "linux")]
fn desktop_has_tray() -> bool {
    let check = || -> zbus::Result<bool> {
        let conn = zbus::blocking::Connection::session()?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn)?;
        let name = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")?;
        Ok(dbus.name_has_owner(name)?)
    };
    check().unwrap_or(false)
}

/// Wait up to `max` for the desktop's tray to appear. At login hubba can start before the
/// panel is ready; without this it would think there is no tray and stay in sight.
pub fn wait_for_tray(max: std::time::Duration) {
    let start = std::time::Instant::now();
    while !desktop_has_tray() && start.elapsed() < max {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

#[cfg(not(target_os = "linux"))]
fn desktop_has_tray() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> (Vec<u8>, u32) {
        let data =
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-32.png")).unwrap();
        (data.rgba, data.width)
    }

    fn at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn the_dot_sits_top_right_and_leaves_the_rest_alone() {
        let (plain, w) = picture();
        let mut dotted = plain.clone();
        let color = Dot::Waiting.color();
        add_dot(&mut dotted, w, w, color);
        let size = w as f32;
        let r = size * 0.19;
        let (cx, cy) = (size - r - size * 0.02, r + size * 0.02);
        // Centre of the dot: solid dot colour.
        assert_eq!(
            at(&dotted, w, cx as u32, cy as u32),
            [color[0], color[1], color[2], 255]
        );
        // Left of the dot, in the ring: the icon was opaque there and is cut away now.
        let x = (cx - r - size * 0.035) as u32;
        assert_eq!(at(&plain, w, x, cy as u32)[3], 255);
        assert!(at(&dotted, w, x, cy as u32)[3] < 40);
        // The middle and the lower left corner are untouched.
        for (x, y) in [(w / 2, w / 2), (2, w - 3), (w / 4, w / 2)] {
            assert_eq!(at(&dotted, w, x, y), at(&plain, w, x, y));
        }
    }
}
