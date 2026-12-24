//! A web page inside a plugin's page: the part both sides share.
//!
//! The page is a window of the system's own web view that the app lays over the place
//! [`show`] makes for it. Whoever calls [`show`] says which address; the app opens it, keeps
//! it in place and tells how it went ([`Status`]), which [`show`] draws. Nothing about what
//! is on the page ever comes back.
//!
//! Which addresses a plugin may show is decided in `hubba-wasm`. What a page may reach is
//! the same on every system: it can only *go* to its own address ([`may_go`]), and only
//! *load* things from its own host, the other hosts that were approved with it, and their
//! subdomains.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use egui::{Context, CursorIcon, Id, Rect, RichText, Sense, Ui, UiBuilder};

use crate::theme::{self, Palette, Tone};

/// Where an address leads, as browsers compare them: `https://example.com:443`. `None` for
/// anything but a plain `http(s)` address, also one that hides its host (`user@host`).
pub fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let usual = match scheme.as_str() {
        "http" => "80",
        "https" => "443",
        _ => return None,
    };
    // Browsers read `\` as `/`.
    let place = rest.split(['/', '?', '#', '\\']).next()?;
    let (host, port) = match place.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (h, if p.is_empty() { usual } else { p }),
        _ => (place, usual),
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-[:]".contains(c);
    let port: u16 = port.parse().ok()?;
    (!host.is_empty() && host.chars().all(plain))
        .then(|| format!("{scheme}://{}:{port}", host.to_ascii_lowercase()))
}

/// The host of an address, without the brackets of an IPv6 address.
pub fn host(url: &str) -> Option<String> {
    let whole = origin(url)?;
    let host = whole.split_once("://")?.1.rsplit_once(':')?.0;
    Some(host.trim_matches(['[', ']']).to_owned())
}

/// An address the way people write it: `https://example.com`, without the usual port.
pub fn shown(origin: &str) -> &str {
    let usual = if origin.starts_with("https:") {
        ":443"
    } else {
        ":80"
    };
    origin.strip_suffix(usual).unwrap_or(origin)
}

/// May a page that was opened at `home` go to `url`? Only within the approved address,
/// whatever leads there.
pub fn may_go(home: &str, url: &str) -> bool {
    url == "about:blank" || origin(url).is_some_and(|to| origin(home) == Some(to))
}

/// A page to show in the window, this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub url: String,
    /// Other hosts it may load things from.
    pub also: Vec<String>,
    /// Where its cookies and sign-in are kept.
    pub data: PathBuf,
    /// Its place in the window, in points.
    pub rect: Rect,
    /// The part of `rect` that isn't scrolled out of sight.
    pub visible: Rect,
}

impl Page {
    /// Can one web view show both, one after the other?
    pub fn same_place(&self, other: &Page) -> bool {
        self.data == other.data
            && self.also == other.also
            && origin(&self.url) == origin(&other.url)
    }
}

/// Why there is no page to see, for the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problem {
    pub text: String,
    /// Something to type in a terminal that helps.
    pub command: Option<&'static str>,
    /// A page that helps: what to call it, and its address.
    pub link: Option<(&'static str, &'static str)>,
}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Loading,
    Shown,
    Problem(Problem),
}

/// How the page is doing: written by the app, drawn by [`show`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub url: String,
    pub state: State,
    /// A link out of the page that the user pressed.
    pub stopped: Option<String>,
}

fn page_id() -> Id {
    Id::unique("hubba-web-page")
}

fn status_id() -> Id {
    Id::unique("hubba-web-status")
}

/// For the app: the page that was asked for in this frame, if any.
pub fn take(ctx: &Context) -> Option<Page> {
    ctx.data_mut(|d| {
        let page = d.get_temp(page_id());
        d.remove::<Page>(page_id());
        page
    })
}

pub fn status(ctx: &Context) -> Option<Status> {
    ctx.data(|d| d.get_temp(status_id()))
}

pub fn set_status(ctx: &Context, status: Status) {
    ctx.data_mut(|d| d.insert_temp(status_id(), status));
}

/// Close the page that is open, if any: the app does it before the next frame.
pub fn close(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Status>(status_id()));
    ctx.request_repaint();
}

/// Least room for a page.
const LEAST: f32 = 240.0;

/// Make room for the web page at `url` and ask for it. `height`: that high, or else the
/// rest of the page down to `bottom`. One page fits in the window: `false` if there already
/// is one.
pub fn show(
    ui: &mut Ui,
    url: &str,
    also: &[String],
    data: &Path,
    height: Option<f32>,
    bottom: f32,
) -> bool {
    if ui.data(|d| d.get_temp::<Page>(page_id())).is_some() {
        return false;
    }
    let height = height
        .unwrap_or(bottom - ui.cursor().top())
        .clamp(LEAST, 4000.0);
    let size = egui::vec2(ui.available_width(), height);
    let (mut rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = theme::palette(ui.ctx());
    let mut status = status(ui.ctx())
        .filter(|s| s.url == url)
        .unwrap_or_default();
    if status.stopped.is_some() {
        let strip = Rect::from_min_size(rect.min, egui::vec2(rect.width(), 34.0));
        rect.min.y = strip.max.y;
        stopped(ui, &p, strip, &mut status);
    }
    match &status.state {
        State::Shown => {}
        State::Loading => {
            let what = origin(url).map_or_default(|o| shown(&o).to_owned());
            let text = RichText::new(format!("Opening {what} …")).color(p.muted);
            ui.put(rect, egui::Label::new(text));
        }
        State::Problem(problem) => {
            let problem = problem.clone();
            if trouble(ui, &p, rect, url, &problem) {
                status.state = State::Loading;
                set_status(ui.ctx(), status);
            }
        }
    }
    let page = Page {
        url: url.to_owned(),
        also: also.to_vec(),
        data: data.to_owned(),
        rect,
        visible: rect.intersect(ui.clip_rect()),
    };
    ui.data_mut(|d| d.insert_temp(page_id(), page));
    true
}

/// "Stopped a link to …", above the page.
fn stopped(ui: &mut Ui, p: &Palette, strip: Rect, status: &mut Status) {
    let Some(to) = status.stopped.clone() else {
        return;
    };
    let mut done = false;
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(strip)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            done |= theme::text_button(ui, "✕", p.size.body, Tone::Remove).clicked();
            if theme::text_button(ui, "Open in your browser", p.size.body, Tone::Link).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&to));
                done = true;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let where_to = origin(&to).map_or_default(|o| shown(&o).to_owned());
                let text = format!("That link leads out of this page, to {where_to}");
                ui.add(egui::Label::new(RichText::new(text).color(p.muted)).truncate())
                    .on_hover_text(&to);
            });
        },
    );
    if done {
        status.stopped = None;
        set_status(ui.ctx(), status.clone());
    }
}

/// What went wrong and what helps. `true`: try again.
fn trouble(ui: &mut Ui, p: &Palette, rect: Rect, url: &str, problem: &Problem) -> bool {
    let inner = rect.shrink2(egui::vec2(24.0, 0.0));
    let mut again = false;
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space((rect.height() * 0.3).min(160.0));
            ui.label(RichText::new(&problem.text).color(p.text));
            if let Some(command) = problem.command {
                ui.label(RichText::new(command).monospace().color(p.muted));
                let copy = theme::text_button(ui, "Copy", p.size.body, Tone::Quiet);
                if copy.clicked() {
                    ui.ctx().copy_text(command.to_owned());
                }
            }
            if let Some((name, to)) = problem.link {
                ui.hyperlink_to(name, to)
                    .on_hover_cursor(CursorIcon::PointingHand);
            }
            ui.add_space(8.0);
            again = theme::text_button(ui, "Try again", p.size.body, Tone::Link).clicked();
            let open = theme::text_button(ui, "Open in your browser", p.size.body, Tone::Quiet);
            if open.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        });
    });
    again
}

// ---- Cookies and sign-in ----

/// A folder is only deleted when no web view has it open: Windows can't, and on Linux the
/// view would write it anew. Until then a file next to it says that it is to go, also after
/// a restart.
fn mark(data: &Path) -> PathBuf {
    let mut name = data.as_os_str().to_owned();
    name.push(".forget");
    name.into()
}

#[derive(Default)]
struct Folders {
    /// Open in how many web views.
    open: BTreeMap<PathBuf, usize>,
    /// Being deleted by a thread of ours.
    going: Vec<PathBuf>,
}

static FOLDERS: Mutex<Folders> = Mutex::new(Folders {
    open: BTreeMap::new(),
    going: Vec::new(),
});

fn folders() -> MutexGuard<'static, Folders> {
    FOLDERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Held by a web view for as long as it may write to its folder.
pub struct InUse(PathBuf);

impl InUse {
    /// `None` while the last sign-in is being deleted: try again soon.
    pub fn new(data: &Path) -> Option<Self> {
        if mark(data).exists() {
            forget(data);
            return None;
        }
        *folders().open.entry(data.to_owned()).or_default() += 1;
        Some(Self(data.to_owned()))
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let mut f = folders();
        if let Some(n) = f.open.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                f.open.remove(&self.0);
            }
        }
    }
}

/// Is this folder to be deleted? Then its page has to be closed.
pub fn is_forgotten(data: &Path) -> bool {
    mark(data).exists()
}

/// Is there anything saved here?
pub fn has_data(data: &Path) -> bool {
    data.exists() && !is_forgotten(data)
}

/// Delete what a page saved: cookies, sign-in, everything. A page that has it open is
/// closed first.
pub fn forget(data: &Path) {
    if !data.exists() && !mark(data).exists() {
        return;
    }
    let _ = std::fs::write(mark(data), "");
    {
        let mut f = folders();
        if f.going.iter().any(|g| g == data) {
            return;
        }
        f.going.push(data.to_owned());
    }
    let data = data.to_owned();
    let work = move || {
        // The system's own processes may write a little after the page has closed: only when
        // it has stayed away for a moment is it gone.
        let mut gone = false;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(250));
            if folders().open.contains_key(&data) {
                continue;
            }
            let there = data.exists();
            if there && std::fs::remove_dir_all(&data).is_err() {
                gone = false;
            } else if gone && !there {
                let _ = std::fs::remove_file(mark(&data));
                if let Some(owner) = data.parent() {
                    let _ = std::fs::remove_dir(owner); // only if it was the last one
                }
                break;
            } else {
                gone = true;
            }
        }
        folders().going.retain(|g| *g != data);
    };
    let _ = std::thread::Builder::new()
        .name("hubba-web-forget".into())
        .spawn(work);
}

/// [`forget`] every page of one owner: the folders in `owner`.
pub fn forget_all(owner: &Path) {
    for e in std::fs::read_dir(owner).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            forget(&e.path());
        }
    }
}

/// Finish what was being deleted when hubba was closed. `root`: a folder of owners.
pub fn finish_forgetting(root: &Path) {
    for owner in std::fs::read_dir(root).into_iter().flatten().flatten() {
        for e in std::fs::read_dir(owner.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let file = e.path();
            if file.extension().is_some_and(|x| x == "forget") {
                forget(&file.with_extension(""));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_approved_address() {
        let home = "http://media.local:8096/web/home";
        for ok in [
            "http://media.local:8096/login?x=1",
            "http://MEDIA.local:8096",
            "about:blank",
        ] {
            assert!(may_go(home, ok), "{ok}");
        }
        for no in [
            "http://media.local/",
            "https://media.local:8096/",
            "http://media.local:8096@evil.example/",
            "http://media.local.evil.example:8096/",
            "http://evil.example\\@media.local:8096/",
            "http://evil.example:8096\\.media.local:8096/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "",
        ] {
            assert!(!may_go(home, no), "{no}");
        }
        assert!(
            !may_go("", ""),
            "two broken addresses aren't the same place"
        );
        assert!(may_go("http://a.b/", "http://a.b:80/x"));
        assert!(may_go("http://a.b/", "http://a.b:/x"));
        assert_eq!(host(home).as_deref(), Some("media.local"));
        assert_eq!(host("http://[::1]:80/").as_deref(), Some("::1"));
        assert_eq!(host("http://a b\" --x/"), None);
        assert_eq!(host("http://a.b:80x/"), None);
        assert_eq!(shown(&origin("https://a.b/x").unwrap()), "https://a.b");
        assert_eq!(shown("http://a.b:443"), "http://a.b:443");
    }

    #[test]
    fn a_sign_in_is_deleted_once_its_page_is_closed() {
        let root = std::env::temp_dir().join(format!("hubba-webdata-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("lamps").join("http-a.b-80");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("cookies"), "x").unwrap();
        let open = InUse::new(&data).unwrap();
        assert!(has_data(&data));

        forget_all(&root.join("lamps"));
        assert!(is_forgotten(&data) && !has_data(&data));
        assert!(InUse::new(&data).is_none(), "not until it is deleted");
        std::thread::sleep(Duration::from_millis(600));
        assert!(data.exists(), "still open");
        drop(open);
        let gone = |what: &Path| {
            for _ in 0..100 {
                if !what.exists() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };
        assert!(gone(&mark(&data)) && gone(&root.join("lamps")));

        // hubba was closed in the middle of it.
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(mark(&data), "").unwrap();
        finish_forgetting(&root);
        assert!(gone(&mark(&data)) && gone(&data));
        assert!(InUse::new(&data).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}
