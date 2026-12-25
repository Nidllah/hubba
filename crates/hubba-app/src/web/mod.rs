//! A real web page inside a plugin's page (T-208).
//!
//! The page is a window of the system's own web view (WebView2 on Windows, WebKitGTK on
//! Linux), laid over hubba's. hubba keeps it where the plugin's page made room for it
//! ([`web_page::show`]) and cuts holes in it where a menu, dialog or tooltip of hubba's lies.
//! Which addresses may be shown is decided before that, in `hubba-wasm`.
//!
//! Nothing is loaded before the first page is shown, and a page nobody looks at for
//! [`KEEP`] is closed: it takes more memory than all of hubba.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::helper;
#[cfg(target_os = "linux")]
use linux::View;
#[cfg(not(any(windows, target_os = "linux")))]
mod none;
#[cfg(not(any(windows, target_os = "linux")))]
use none::View;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::View;

use std::time::{Duration, Instant};

use hubba_core::egui::{self, Rect};
use hubba_core::shortcuts::{self, Keys};
use hubba_core::web_page::{self, InUse, Page, Problem, State, Status};

/// How long a page nobody looks at stays open.
const KEEP: Duration = Duration::from_secs(300);

/// What the system's web view tells hubba.
#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(dead_code, reason = "no web view there yet (none.rs)")
)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    /// There is something to see.
    Loaded,
    /// The user pressed in the page: it has the keyboard now.
    Focus,
    /// Keys of hubba's own were pressed while the page had the keyboard.
    Keys(Keys),
    /// A link the user pressed that leads out of the approved address. It wasn't followed.
    Link(String),
    /// The page itself wanted to go there. It wasn't followed.
    SentOn(String),
    Failed(Failure),
}

#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(dead_code, reason = "no web view there yet (none.rs)")
)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    NoAnswer,
    Certificate,
    /// The web view stopped, or couldn't start.
    Broken,
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "known earlier there")
    )]
    Missing,
}

/// A rectangle in real pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Px {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Where the page is. Everything but `at` is seen from the page's own corner.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Place {
    at: Px,
    /// The part that isn't scrolled out of sight.
    visible: Px,
    /// Where something of hubba's lies over it.
    holes: Vec<Px>,
    /// Under a dialog the page is seen, but can't be used.
    blocked: bool,
    /// hubba's window on the screen: the web view has to know when it moves.
    window: Option<(i32, i32)>,
}

/// What the page follows of hubba.
#[derive(Debug, Clone, PartialEq, Default)]
struct Look {
    dark: bool,
    /// Real pixels per point.
    scale: f32,
    /// hubba's own zoom, on top of the screen's.
    zoom: f32,
    keys: Vec<Keys>,
}

#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(dead_code, reason = "no web view there yet (none.rs)")
)]
struct Open<'a> {
    page: &'a Page,
    look: &'a Look,
    /// To be let go of when nothing writes to the folder any more.
    in_use: InUse,
}

/// The web page in hubba's window, if any.
#[derive(Default)]
pub struct Web {
    open: Option<(View, Page)>,
    look: Look,
    placed: Option<Place>,
    /// The page has the keyboard.
    keyboard: bool,
    /// Nobody looks at it since.
    away: Option<Instant>,
    /// Keys pressed in the page that are for hubba.
    pressed: Vec<egui::Event>,
}

impl Web {
    /// Keys that came through the page, for the window's next frame.
    pub fn take_keys(&mut self) -> Vec<egui::Event> {
        std::mem::take(&mut self.pressed)
    }

    fn close(&mut self) {
        self.open = None;
        self.placed = None;
        self.away = None;
        self.keyboard = false;
    }

    /// Close the page if someone asked for that, or for its sign-in to be deleted.
    fn close_if_asked(&mut self, ctx: &egui::Context) {
        let asked = self.open.as_ref().is_some_and(|(_, page)| {
            web_page::status(ctx).is_none() || web_page::is_forgotten(&page.data)
        });
        if asked {
            self.close();
        }
    }

    /// After everything else is drawn: put the page where it was asked for. `hidden`: hubba's
    /// window can't be seen.
    pub fn update(&mut self, ctx: &egui::Context, frame: &eframe::Frame, hidden: bool) {
        self.close_if_asked(ctx);
        let Some(page) = web_page::take(ctx).filter(|_| !hidden) else {
            self.away(ctx);
            return;
        };
        let before = web_page::status(ctx);
        let mut status = before
            .clone()
            .filter(|s| s.url == page.url)
            .unwrap_or_else(|| Status {
                url: page.url.clone(),
                ..Status::default()
            });
        self.step(ctx, frame, &page, &mut status);
        if before.as_ref() != Some(&status) {
            web_page::set_status(ctx, status);
            ctx.request_repaint();
        }
    }

    fn step(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        page: &Page,
        status: &mut Status,
    ) {
        if self
            .open
            .as_ref()
            .is_some_and(|(_, now)| !now.same_place(page))
        {
            self.close();
        }
        if let State::Problem(_) = status.state {
            self.close();
            return;
        }
        let look = Look {
            dark: ctx.global_style().visuals.dark_mode,
            scale: ctx.pixels_per_point(),
            zoom: ctx.zoom_factor(),
            keys: shortcuts::everywhere(ctx),
        };
        if let Some((view, now)) = &mut self.open {
            if now.url != page.url {
                view.go(&page.url);
                now.url.clone_from(&page.url);
                // What was there stays until the new page comes.
                if self.placed.is_some() {
                    status.state = State::Shown;
                }
            }
            if self.look != look {
                view.look(&look);
                self.look = look;
            }
        } else {
            let Some(in_use) = InUse::new(&page.data) else {
                // The last sign-in is still being deleted.
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            };
            private_folder(&page.data);
            let open = Open {
                page,
                look: &look,
                in_use,
            };
            match View::open(ctx, frame, open) {
                Ok(view) => self.open = Some((view, page.clone())),
                Err(problem) => {
                    status.state = State::Problem(problem);
                    return;
                }
            }
            self.look = look;
        }
        if self.away.take().is_some() {
            self.placed = None;
        }
        self.listen(ctx, page, status);
        if status.state == State::Shown {
            self.place(ctx, page);
        }
    }

    /// What the page said since the last frame.
    fn listen(&mut self, ctx: &egui::Context, page: &Page, status: &mut Status) {
        let Some((view, _)) = &mut self.open else {
            return;
        };
        for e in view.events() {
            if let State::Problem(_) = status.state {
                break; // what comes after is only the page being closed
            }
            match e {
                Event::Loaded => {
                    status.state = State::Shown;
                    status.stopped = None;
                }
                Event::Focus => {
                    self.keyboard = true;
                    egui::Popup::close_all(ctx);
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                }
                Event::Keys(keys) => {
                    self.keyboard = false;
                    view.focus_hubba();
                    self.pressed.push(keys.press());
                    ctx.request_repaint();
                }
                Event::Link(to) => status.stopped = openable(&to).then_some(to),
                Event::SentOn(to) if status.state == State::Loading && openable(&to) => {
                    let name = |url: &str| {
                        web_page::origin(url).map_or_default(|o| web_page::shown(&o).to_owned())
                    };
                    let text = format!(
                        "{} sends you on to {}, which this plugin may not show.",
                        name(&page.url),
                        name(&to)
                    );
                    status.state = State::Problem(text.into());
                }
                Event::SentOn(_) => {}
                Event::Failed(why) => status.state = State::Problem(why.explain(&page.url)),
            }
        }
        if let State::Problem(_) = status.state {
            self.close();
        }
    }

    fn place(&mut self, ctx: &egui::Context, page: &Page) {
        let Some((view, _)) = &mut self.open else {
            return;
        };
        let scale = ctx.pixels_per_point();
        let at = px(page.rect, scale);
        let inside = |r: Rect| {
            let r = px(r.intersect(page.rect), scale);
            Px {
                x: r.x - at.x,
                y: r.y - at.y,
                ..r
            }
        };
        let place = Place {
            at,
            visible: inside(page.visible),
            holes: above(ctx)
                .into_iter()
                .filter(|r| r.intersect(page.visible).is_positive())
                .map(inside)
                .collect(),
            blocked: ctx.memory(|m| m.top_modal_layer().is_some()),
            window: ctx
                .input(|i| i.viewport().outer_rect)
                .map(|r| px(r, scale))
                .map(|r| (r.x, r.y)),
        };
        if self.placed.as_ref() != Some(&place) {
            view.place(&place);
            self.placed = Some(place);
        }
        if self.keyboard && ctx.input(|i| i.pointer.any_pressed()) {
            self.keyboard = false;
            view.focus_hubba();
        }
    }

    /// The page isn't in sight: hide it, and close it after a while. Also called while
    /// hubba is hidden in the tray.
    pub fn away(&mut self, ctx: &egui::Context) {
        self.close_if_asked(ctx);
        if web_page::status(ctx).is_some_and(|s| matches!(s.state, State::Problem(_))) {
            web_page::close(ctx); // tried again next time
        }
        let Some((view, _)) = &mut self.open else {
            return;
        };
        let since = *self.away.get_or_insert_with(|| {
            view.hide();
            if self.keyboard {
                view.focus_hubba();
            }
            Instant::now()
        });
        self.keyboard = false;
        let left = KEEP.saturating_sub(since.elapsed());
        if left.is_zero() {
            self.close();
            web_page::close(ctx);
        } else {
            ctx.request_repaint_after(left);
        }
    }
}

impl Failure {
    fn explain(&self, url: &str) -> Problem {
        let at = web_page::origin(url).map_or_default(|o| web_page::shown(&o).to_owned());
        match self {
            Self::NoAnswer => format!("{at} doesn't answer.").into(),
            Self::Certificate => format!(
                "{at} can't prove that it is the right server (its certificate isn't trusted)."
            )
            .into(),
            Self::Broken => "The web page stopped working. The rest of hubba is fine."
                .to_owned()
                .into(),
            Self::Missing => missing(),
        }
    }
}

/// Nothing on this computer can show a web page.
fn missing() -> Problem {
    #[cfg(target_os = "linux")]
    return linux::missing(&std::fs::read_to_string("/etc/os-release").unwrap_or_default());
    #[cfg(windows)]
    return Problem {
        text: "This computer is missing the part of Windows that shows web pages (WebView2)."
            .into(),
        command: None,
        link: Some((
            "Get it from Microsoft",
            "https://developer.microsoft.com/microsoft-edge/webview2/consumer/",
        )),
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    Problem::default()
}

/// Only addresses for a browser are offered to open there.
fn openable(url: &str) -> bool {
    web_page::origin(url).is_some()
}

fn px(r: Rect, scale: f32) -> Px {
    #[expect(clippy::cast_possible_truncation, reason = "a place in a window")]
    let round = |v: f32| (v * scale).round() as i32;
    let (x, y) = (round(r.left()), round(r.top()));
    Px {
        x,
        y,
        w: (round(r.right()) - x).max(0),
        h: (round(r.bottom()) - y).max(0),
    }
}

/// Everything of hubba's that lies over the page: menus, dialogs, tooltips.
fn above(ctx: &egui::Context) -> Vec<Rect> {
    ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| l.order > egui::Order::Background)
            .filter_map(|l| m.area_rect(l.id))
            .collect()
    })
}

/// The sign-in is only for this user to read, like the keys in `logins.json`.
fn private_folder(data: &std::path::Path) {
    let _ = std::fs::create_dir_all(data);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(data, std::fs::Permissions::from_mode(0o700));
    }
}
