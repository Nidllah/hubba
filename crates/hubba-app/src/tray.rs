//! The tray icon (system tray on Windows, panel on Linux, menu bar on macOS).
//!
//! While hubba sits in the tray, the window is hidden but the app keeps running, so wifi
//! device discovery, clipboard sharing and task sync keep working. The tray offers
//! "Open hubba" and "Quit hubba"; a left click on the icon opens the window too.
//!
//! Events arrive on other threads (or inside the OS message loop), so they are put in a
//! channel and the window is woken with `request_repaint`; [`Tray::poll`] reads them in
//! `App::logic`, which eframe runs even while the window is hidden.

use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui;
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
    _icon: TrayIcon,
}

impl Tray {
    /// Put hubba's icon in the tray. `None` if this desktop has no tray to put it in; then
    /// closing the window quits hubba as before.
    pub fn start(requests: RequestSender) -> Option<Tray> {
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

        let icon = TrayIconBuilder::new()
            .with_id("hubba")
            .with_tooltip("hubba")
            .with_title("hubba")
            .with_icon(tray_icon()?)
            .with_menu(Box::new(menu))
            // macOS convention: a click on a menu bar icon opens its menu.
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build();
        match icon {
            Ok(icon) => Some(Tray { _icon: icon }),
            Err(e) => {
                eprintln!("hubba: no tray icon: {e}");
                None
            }
        }
    }
}

/// The icon picture for the tray. Windows draws tray icons at 16 to 32 px, so a 32 px
/// picture stays sharp there; other desktops scale the 64 px one.
fn tray_icon() -> Option<Icon> {
    let png: &[u8] = if cfg!(windows) {
        include_bytes!("../assets/icon-32.png")
    } else {
        include_bytes!("../assets/icon-64.png")
    };
    let data = eframe::icon_data::from_png_bytes(png).ok()?;
    Icon::from_rgba(data.rgba, data.width, data.height).ok()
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
