//! The Files page: this computer's folders on the left, a paired device's on the right,
//! like a file manager (Explorer) with two sides. Each side has back, forward and up, and
//! an address bar that takes a typed or pasted path. Click picks a file (Ctrl or Shift for
//! several); dragging files to the other side copies them there (into the folder shown,
//! or the folder dropped on). Nothing is ever moved, removed or overwritten: a file with
//! the same name gets a new name.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use hubba_core::egui::{
    self, text::LayoutJob, text::TextWrapping, Align, Align2, Button, Color32, CornerRadius,
    FontId, Frame, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, UiBuilder,
};
use hubba_core::shortcuts::{self, Shortcut};
use hubba_core::signs;
use hubba_core::theme::{self, FilledButton, Palette, ThemedText};
use hubba_core::time::local_datetime;

use crate::browse::{self, Entry};
use crate::model::human_size;
use crate::service::{Command, DeviceView, Listing, Status, TransferState, MIN_SPLIT};
use crate::ui::{dashed_outline, notices, Drag, UiState, View};

const UP: Shortcut = Shortcut {
    id: "devices.files_up",
    name: "Files: up one folder",
    defaults: &["Backspace", "Alt+Up"],
    while_typing: false,
};
const REFRESH: Shortcut = Shortcut {
    id: "devices.files_refresh",
    name: "Files: look in both folders again",
    defaults: &["F5"],
    while_typing: false,
};
const ADDRESS: Shortcut = Shortcut {
    id: "devices.files_address",
    name: "Files: edit the address",
    defaults: &["Ctrl+L", "F4"],
    while_typing: false,
};
const SELECT_ALL: Shortcut = Shortcut {
    id: "devices.files_select_all",
    name: "Files: pick every file",
    defaults: &["Ctrl+A"],
    while_typing: false,
};
pub const SHORTCUTS: &[Shortcut] = &[UP, REFRESH, ADDRESS, SELECT_ALL];

const ROW_H: f32 = 28.0;
const SIZE_W: f32 = 80.0;
const DATE_W: f32 = 130.0;
const GAP: f32 = 12.0;
const BAR_H: f32 = 26.0;
/// Beside the names in the address bar, as [`theme::text_button`] has it.
const ROOM: f32 = 6.0;

/// Which side of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Side {
    /// This computer (left).
    #[default]
    Here,
    /// The paired device (right).
    There,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Here => Self::There,
            Self::There => Self::Here,
        }
    }
}

/// One side of the page: the folder shown and how the user got there.
#[derive(Default)]
pub(crate) struct Pane {
    /// The folder ("" = the list of shared folders and drives), or a path as typed
    /// until the answer says where that is.
    pub(crate) path: String,
    back: Vec<String>,
    forward: Vec<String>,
    /// Files picked (Ctrl/Shift-click), and the row clicked last.
    selected: BTreeSet<String>,
    anchor: Option<usize>,
    /// The folder last asked for (device id, "" for this computer; path), so it's asked
    /// once.
    asked: Option<(String, String)>,
    /// What is typed in the address bar while it's being edited.
    typing: Option<String>,
    /// Put the keyboard in the address bar on the next frame (and pick all of it).
    focus_bar: bool,
}

impl Pane {
    /// Open a folder; the one shown now becomes a step back.
    fn go(&mut self, path: String) {
        let path = path.trim().trim_end_matches('/').to_owned();
        if path == self.path {
            self.asked = None;
            return;
        }
        self.back.push(std::mem::replace(&mut self.path, path));
        self.forward.clear();
        self.shown_anew();
    }

    /// Show a folder without a step back (back/forward in the app's history).
    fn set(&mut self, path: String) {
        if path != self.path {
            self.path = path;
            self.shown_anew();
        }
    }

    fn shown_anew(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.asked = None;
        self.typing = None;
    }

    fn go_back(&mut self) {
        if let Some(prev) = self.back.pop() {
            self.forward.push(std::mem::replace(&mut self.path, prev));
            self.shown_anew();
        }
    }

    fn go_forward(&mut self) {
        if let Some(next) = self.forward.pop() {
            self.back.push(std::mem::replace(&mut self.path, next));
            self.shown_anew();
        }
    }

    fn up(&mut self) {
        if !self.path.is_empty() {
            let parent = self
                .path
                .rsplit_once('/')
                .map_or_else(String::new, |(p, _)| p.to_owned());
            self.go(parent);
        }
    }

    /// This side's listing, if `l` answers what it shows. A typed path takes the
    /// folder's real path once it's found ("/home/me/Videos" becomes "Home/Videos").
    fn listing<'a>(&mut self, l: Option<&'a Listing>, key: &str) -> Option<&'a Listing> {
        let l = l?;
        if l.asked == self.path && l.path != self.path && !l.loading && l.error.is_empty() {
            self.path.clone_from(&l.path);
            self.asked = Some((key.to_owned(), l.path.clone()));
        }
        (l.path == self.path || l.asked == self.path).then_some(l)
    }
}

/// Everything the Files page remembers while it's open.
#[derive(Default)]
pub(crate) struct FilesState {
    pub(crate) here: Pane,
    pub(crate) there: Pane,
    /// The device whose folders `there` shows.
    device: String,
    /// The side clicked last: the keyboard works there.
    focus: Side,
    /// Where each side was drawn, to know where dragged files are dropped.
    rects: [Option<Rect>; 2],
    /// While dragging: the folder row under the pointer (side, path).
    drop_row: Option<(Side, String)>,
    /// The split just dragged to (device, this computer's share), shown until the
    /// saved one says the same.
    split: Option<(String, f32)>,
}

impl FilesState {
    fn pane(&mut self, side: Side) -> &mut Pane {
        match side {
            Side::Here => &mut self.here,
            Side::There => &mut self.there,
        }
    }

    /// Show device `id`'s folder `there` (and keep this computer's side as it is).
    /// "" for the same device: where it was.
    pub(crate) fn open(&mut self, id: &str, there: String) {
        if self.device != id {
            id.clone_into(&mut self.device);
            self.there = Pane::default();
        } else if there.is_empty() {
            self.there.asked = None;
            return;
        }
        self.there.go(there);
    }

    /// For the app's back/forward: "<device folder>\u{1f}<this computer's folder>".
    pub(crate) fn location(&self) -> String {
        format!("{}\u{1f}{}", self.there.path, self.here.path)
    }

    pub(crate) fn go_to_location(&mut self, id: &str, location: &str) {
        let (there, here) = location.split_once('\u{1f}').unwrap_or((location, ""));
        if self.device != id {
            id.clone_into(&mut self.device);
            self.there = Pane::default();
        }
        self.there.set(there.to_owned());
        self.here.set(here.to_owned());
    }

    /// The folder on the device that dropped files go into ("": its download folder).
    pub(crate) fn there_folder(&self) -> &str {
        &self.there.path
    }
}

/// Files dragged inside the page, from one side to the other.
#[derive(Clone, Debug)]
struct Dragged {
    from: Side,
    /// Paths as in `Browse` (on the side they come from).
    paths: Vec<String>,
}

pub fn show(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    d: &DeviceView,
    st_ui: &mut UiState,
    drag: Option<Drag>,
    send: &dyn Fn(Command),
) {
    let fs = &mut st_ui.files;
    if fs.device != d.id {
        fs.open(&d.id, String::new());
    }
    let there_ok = d.connected && d.files_browsable == Some(true);
    let here_l = fs.here.listing(Some(&st.here), "");
    let there_l = if there_ok {
        fs.there.listing(st.listings.get(&d.id), &d.id)
    } else {
        None
    };
    ask(fs, d, there_ok, send);
    let page = ui.max_rect().intersect(ui.clip_rect());
    let mut leave = false;
    let mut switch_to = None;
    Frame::new()
        .inner_margin(Margin::symmetric(24, 18))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("←  Devices")
                    .on_hover_text("Back to Devices")
                    .clicked()
                {
                    leave = true;
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Files").size(p.size.page).title(p));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::text_button(ui, "⟳  Refresh", p.size.note, theme::Tone::Quiet)
                        .on_hover_text(shortcuts::tip(
                            ui.ctx(),
                            "Look in both folders again",
                            &REFRESH,
                        ))
                        .clicked()
                    {
                        fs.here.asked = None;
                        fs.there.asked = None;
                    }
                });
            });
            ui.add_space(10.0);
            let notices_h = if st.notices.is_empty() { 0.0 } else { 34.0 };
            let area = Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(
                    ui.available_width(),
                    (ui.available_height() - notices_h).max(ROW_H * 6.0),
                ),
            );
            ui.allocate_rect(area, Sense::hover());
            let split = divider(ui, p, area, fs, d, send);
            let left_w = ((area.width() - GAP) * split).round();
            let left = Rect::from_min_size(area.min, egui::vec2(left_w, area.height()));
            let right = Rect::from_min_max(egui::pos2(left.right() + GAP, area.top()), area.max);
            fs.rects = [Some(left), Some(right)];
            fs.drop_row = None;
            let ctx = PaneCtx { p, st, d, send };
            ctx.pane(ui, left, Side::Here, fs, here_l, None);
            let blocked = there_blocked(d);
            if let Some(id) = ctx.pane(ui, right, Side::There, fs, there_l, blocked.as_deref()) {
                switch_to = Some(id);
            }
            notices(ui, p, st);
        });
    let fs = &mut st_ui.files;
    if let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) {
        drag_between(ui, p, fs, d, &dragged, send);
    }
    leave |= keys(ui, fs, st, d, send);
    if let Some(drag) = drag {
        drop_overlay(ui, p, page, fs, d, drag.files);
    }
    if leave {
        st_ui.view = View::List;
    } else if let Some(id) = switch_to {
        st_ui.files.open(&id, String::new());
        st_ui.view = View::Files(id);
    }
}

/// The line between the two sides: drag it to give one side more room (remembered per
/// device), double-click it for half and half. Returns this computer's share.
fn divider(
    ui: &mut egui::Ui,
    p: &Palette,
    area: Rect,
    fs: &mut FilesState,
    d: &DeviceView,
    send: &dyn Fn(Command),
) -> f32 {
    let (lo, hi) = (MIN_SPLIT, 1.0 - MIN_SPLIT);
    if fs
        .split
        .as_ref()
        .is_some_and(|(id, f)| *id != d.id || (f - d.files_split).abs() < 0.001)
    {
        fs.split = None;
    }
    let split = fs
        .split
        .as_ref()
        .map_or(d.files_split, |(_, f)| *f)
        .clamp(lo, hi);
    let usable = area.width() - GAP;
    let x = area.left() + (usable * split).round();
    let line = Rect::from_x_y_ranges(x..=x + GAP, area.y_range());
    let r = ui
        .interact(
            line,
            egui::Id::unique("hubba-files-split"),
            Sense::click_and_drag(),
        )
        .on_hover_text("Drag to resize · double-click: half and half");
    let active = r.hovered() || r.dragged();
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let mut split = split;
    if r.double_clicked() {
        split = 0.5;
        fs.split = Some((d.id.clone(), split));
        send(Command::SetFilesSplit(d.id.clone(), None));
    } else if r.dragged() {
        if let Some(pos) = r.interact_pointer_pos() {
            split = ((pos.x - area.left() - GAP / 2.0) / usable.max(1.0)).clamp(lo, hi);
            fs.split = Some((d.id.clone(), split));
        }
    } else if r.drag_stopped() {
        send(Command::SetFilesSplit(d.id.clone(), Some(split)));
    }
    // A small grip in the middle, brighter while it's pointed at.
    let grip = Rect::from_center_size(line.center(), egui::vec2(3.0, 44.0));
    let color = if active { p.accent } else { p.line };
    ui.painter().rect_filled(grip, CornerRadius::same(2), color);
    split
}

/// Why the device's side can't show anything (None: it can).
fn there_blocked(d: &DeviceView) -> Option<String> {
    if !d.connected {
        return Some(format!("{} is not connected right now.", d.name));
    }
    match d.files_browsable {
        Some(true) => None,
        Some(false) => Some(format!(
            "{} doesn't let this computer browse its files. Turn on \"See my files\" \
             for this computer in hubba on {}.",
            d.name, d.name
        )),
        None => Some("Update hubba on that computer to browse its files.".into()),
    }
}

/// Ask for the folders shown, once each: on opening, after back/forward, after Refresh
/// and after a reconnect.
fn ask(fs: &mut FilesState, d: &DeviceView, there_ok: bool, send: &dyn Fn(Command)) {
    let here = (String::new(), fs.here.path.clone());
    if fs.here.asked.as_ref() != Some(&here) {
        send(Command::BrowseHere(here.1.clone()));
        fs.here.asked = Some(here);
    }
    if !there_ok {
        fs.there.asked = None;
        return;
    }
    let there = (d.id.clone(), fs.there.path.clone());
    if fs.there.asked.as_ref() != Some(&there) {
        send(Command::Browse {
            device: d.id.clone(),
            path: there.1.clone(),
            request: None,
        });
        fs.there.asked = Some(there);
    }
}

struct PaneCtx<'a> {
    p: &'a Palette,
    st: &'a Status,
    d: &'a DeviceView,
    send: &'a dyn Fn(Command),
}

impl PaneCtx<'_> {
    /// One side, in `rect`. Returns a device to show instead (picked in the switcher).
    fn pane(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        side: Side,
        fs: &mut FilesState,
        listing: Option<&Listing>,
        blocked: Option<&str>,
    ) -> Option<String> {
        let p = self.p;
        let mut switch_to = None;
        let frame = Frame::new()
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.sheet_line))
            .corner_radius(p.corner.card);
        ui.painter().add(p.pane(&frame, rect));
        let inner = rect.shrink2(egui::vec2(10.0, 8.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            // Title: this computer, or the device with a switcher.
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                match side {
                    Side::Here => {
                        ui.label(
                            RichText::new(format!("{}  This computer", signs::COMPUTER))
                                .size(p.size.pane)
                                .title(p),
                        );
                    }
                    Side::There => switch_to = self.switcher(ui),
                }
            });
            ui.add_space(4.0);
            if blocked.is_none() {
                self.nav_row(ui, side, fs, listing);
                ui.add_space(6.0);
            }
            let footer_h = 38.0;
            let body_h = (ui.available_height() - footer_h).max(ROW_H * 2.0);
            ui.allocate_ui(egui::vec2(ui.available_width(), body_h), |ui| {
                ui.set_min_height(body_h);
                if let Some(why) = blocked {
                    ui.add_space(12.0);
                    ui.label(RichText::new(why).color(p.muted));
                } else {
                    self.body(ui, side, fs, listing);
                }
            });
            self.footer(ui, side, fs);
        });
        // A click anywhere on a side makes the keyboard work there.
        if ui.input(|i| i.pointer.primary_pressed())
            && ui
                .ctx()
                .pointer_interact_pos()
                .is_some_and(|pos| rect.contains(pos))
        {
            fs.focus = side;
        }
        switch_to
    }

    /// "Steam Deck ▾": the device shown, and the other paired devices to switch to.
    fn switcher(&self, ui: &mut egui::Ui) -> Option<String> {
        let p = &self.p;
        let mut pick = None;
        let title = RichText::new(format!("{}  ▾", self.d.name))
            .size(p.size.pane)
            .title(p);
        ui.menu_button(title, |ui| {
            for other in self.st.devices.iter().filter(|o| o.paired) {
                let mut text = RichText::new(&other.name);
                if !other.connected {
                    text = text.color(p.muted);
                }
                let label = if other.id == self.d.id {
                    text.bold(p)
                } else {
                    text
                };
                if ui.button(label).clicked() && other.id != self.d.id {
                    pick = Some(other.id.clone());
                }
            }
        })
        .response
        .on_hover_text("Show another device's files");
        pick
    }

    /// ← → ↑ and the address bar.
    fn nav_row(&self, ui: &mut egui::Ui, side: Side, fs: &mut FilesState, l: Option<&Listing>) {
        let pane = fs.pane(side);
        let root = match side {
            Side::Here => "This computer",
            Side::There => self.d.name.as_str(),
        };
        // A narrow side gets the address on a line of its own, under the buttons.
        let narrow = ui.available_width() < 300.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let small = |ui: &mut egui::Ui, on: bool, icon: &str, tip: &str| {
                let b = Button::new(RichText::new(icon).size(self.p.size.body))
                    .min_size(egui::vec2(BAR_H, BAR_H))
                    .corner_radius(self.p.corner.small);
                ui.add_enabled(on, b).on_hover_text(tip).clicked()
            };
            if small(ui, !pane.back.is_empty(), "←", "Back") {
                pane.go_back();
            }
            if small(ui, !pane.forward.is_empty(), "→", "Forward") {
                pane.go_forward();
            }
            if small(
                ui,
                !pane.path.is_empty(),
                "↑",
                &shortcuts::tip(ui.ctx(), "Up one folder", &UP),
            ) {
                pane.up();
            }
            if !narrow {
                self.address_bar(ui, pane, root, l);
            }
        });
        if narrow {
            ui.add_space(4.0);
            ui.horizontal(|ui| self.address_bar(ui, pane, root, l));
        }
    }

    /// The folder's path. Click it to type or paste one (Enter goes there, Esc doesn't);
    /// its parts open those folders.
    fn address_bar(&self, ui: &mut egui::Ui, pane: &mut Pane, root: &str, l: Option<&Listing>) {
        let p = self.p;
        let size = egui::vec2(ui.available_width(), BAR_H);
        let id = egui::Id::unique(("hubba-files-address", root));
        if let Some(text) = pane.typing.as_mut() {
            let edit = egui::TextEdit::singleline(text)
                .id(id)
                .font(FontId::monospace(p.size.note))
                .hint_text("Type or paste a path, then Enter")
                .align(Align2::LEFT_CENTER)
                .desired_width(size.x)
                .min_size(size)
                .margin(Margin::symmetric(8, 4));
            let r = ui.add(edit);
            if std::mem::take(&mut pane.focus_bar) {
                r.request_focus();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                    state.cursor.set_char_range(Some(
                        egui::text_selection::CCursorRange::select_all_str(text),
                    ));
                    state.store(ui.ctx(), id);
                }
            } else if r.lost_focus() {
                let go = ui.input(|i| i.key_pressed(egui::Key::Enter));
                let typed = pane.typing.take().unwrap_or_default();
                if go && !typed.trim().is_empty() {
                    pane.go(typed);
                }
            }
            return;
        }
        let (bar, resp) = ui.allocate_exact_size(size, Sense::click());
        let hovered = resp.hovered();
        ui.painter().rect(
            bar,
            p.corner.small,
            p.well(),
            Stroke::new(1.0, if hovered { p.accent } else { p.line }),
            egui::StrokeKind::Inside,
        );
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let location = l.map_or("", |l| l.location.as_str());
        let resp = if location.is_empty() {
            resp.on_hover_text("Click to type or paste a path")
        } else {
            resp.on_hover_text(format!("{location}\nClick to type or paste a path"))
        };
        if resp.clicked() {
            pane.typing = Some(if location.is_empty() {
                pane.path.clone()
            } else {
                location.to_owned()
            });
            pane.focus_bar = true;
        }
        // The parts: "Steam Deck › Home › Videos". What doesn't fit becomes "…", the
        // last parts stay.
        let path = pane.path.clone();
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let crumbs: Vec<(&str, String)> = std::iter::once((root, String::new()))
            .chain(
                parts
                    .iter()
                    .enumerate()
                    .map(|(i, name)| (*name, parts[..=i].join("/"))),
            )
            .collect();
        let inner = bar.shrink2(egui::vec2(8.0, 0.0));
        let width = |text: &str| {
            let g = ui.painter().layout_no_wrap(
                text.to_owned(),
                FontId::proportional(p.size.note),
                p.text,
            );
            g.size().x + 14.0
        };
        let sep = width("›");
        let last = crumbs.len() - 1;
        let mut first = last;
        let mut used = width(crumbs[last].0);
        while first > 0 {
            let w = width(crumbs[first - 1].0) + sep;
            if used + w > inner.width() {
                break;
            }
            used += w;
            first -= 1;
        }
        let with_root = first > 1 && used + width(root) + 2.0 * sep + width("…") <= inner.width();
        let mut go = None;
        // In a ui of its own that takes no room: the list below stays where it is, whatever
        // the bar shows.
        let row = UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center));
        {
            let ui = &mut ui.new_child(row);
            ui.set_clip_rect(bar.shrink(1.0).intersect(ui.clip_rect()));
            ui.spacing_mut().interact_size.y = 0.0;
            // A link has room on both sides, a text gets it here.
            ui.spacing_mut().item_spacing.x = 0.0;
            if last > 0 && (with_root || first == 0) {
                ui.add_space(-ROOM);
            }
            let muted = |ui: &mut egui::Ui, t: &str| {
                ui.label(RichText::new(t).size(p.size.note).color(p.muted));
            };
            if with_root {
                if theme::text_button(ui, root, p.size.note, theme::Tone::Link).clicked() {
                    go = Some(String::new());
                }
                muted(ui, "›");
            }
            if first > 0 {
                if with_root {
                    ui.add_space(ROOM);
                }
                muted(ui, "…");
                ui.add_space(ROOM);
            }
            for (i, (name, target)) in crumbs.iter().enumerate().skip(first) {
                if i > 0 {
                    muted(ui, "›");
                }
                if i == last {
                    if i > 0 {
                        ui.add_space(ROOM);
                    }
                    ui.label(RichText::new(*name).size(p.size.note).color(p.text));
                } else if theme::text_button(ui, name, p.size.note, theme::Tone::Link).clicked() {
                    go = Some(target.clone());
                }
            }
        }
        if let Some(path) = go {
            pane.go(path);
        }
    }

    /// The folder's contents, or why there is nothing to show.
    fn body(&self, ui: &mut egui::Ui, side: Side, fs: &mut FilesState, l: Option<&Listing>) {
        let p = self.p;
        let muted = |ui: &mut egui::Ui, text: &str| {
            ui.add_space(12.0);
            ui.label(RichText::new(text).color(p.muted));
        };
        let Some(l) = l.filter(|l| !l.loading || !l.entries.is_empty()) else {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Loading…").color(p.muted));
            });
            return;
        };
        if !l.error.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("⚠ {}", l.error)).color(p.warning));
            return;
        }
        if l.entries.is_empty() {
            let pane = fs.pane(side);
            return muted(
                ui,
                if pane.path.is_empty() {
                    "Nothing here can be shown."
                } else {
                    "This folder is empty."
                },
            );
        }
        // Forget picks that are no longer there (deleted meanwhile).
        fs.pane(side)
            .selected
            .retain(|n| l.entries.iter().any(|e| !e.dir && e.name == *n));
        self.table(ui, side, fs, l);
        if l.truncated {
            ui.label(
                RichText::new(format!(
                    "Showing the first {} items: this folder has more.",
                    browse::MAX_ENTRIES
                ))
                .size(p.size.small)
                .color(p.muted),
            );
        }
    }

    fn table(&self, ui: &mut egui::Ui, side: Side, fs: &mut FilesState, l: &Listing) {
        let p = self.p;
        let entries = &l.entries;
        let w = ui.available_width();
        let show_size = w > 300.0;
        let show_date = w > 480.0;
        let cols = |rect: Rect| {
            let date = if show_date { DATE_W } else { 0.0 };
            let size_right = rect.right() - 10.0 - date;
            (size_right, rect.right() - 10.0)
        };
        let (head, _) = ui.allocate_exact_size(egui::vec2(w, 22.0), Sense::hover());
        let (size_right, date_right) = cols(head);
        let title = |pos: egui::Pos2, align: Align2, text: &str| {
            ui.painter().text(
                pos,
                align,
                text,
                FontId::proportional(p.size.label),
                p.muted,
            );
        };
        title(
            egui::pos2(head.left() + 10.0, head.center().y),
            Align2::LEFT_CENTER,
            "NAME",
        );
        if show_size {
            title(
                egui::pos2(size_right, head.center().y),
                Align2::RIGHT_CENTER,
                "SIZE",
            );
        }
        if show_date {
            title(
                egui::pos2(date_right, head.center().y),
                Align2::RIGHT_CENTER,
                "CHANGED",
            );
        }
        ui.painter()
            .hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.line));

        let dragging = egui::DragAndDrop::payload::<Dragged>(ui.ctx());
        let drop_here = dragging.as_ref().is_some_and(|d| d.from != side);
        let pointer = ui.ctx().pointer_latest_pos();
        let mut open = None;
        let mut copy = Vec::new();
        let mut start_drag = None;
        let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pane = fs.pane(side);
        let mut drop_row = None;
        ScrollArea::vertical()
            .id_salt(("hubba-files-rows", side as u8))
            .auto_shrink(false)
            // Room for the line about what isn't shown, when there is one.
            .max_height(ui.available_height() - if l.truncated { 18.0 } else { 0.0 })
            .show_rows(ui, ROW_H, entries.len(), |ui, range| {
                for i in range {
                    let e = &entries[i];
                    let sense = if e.dir {
                        Sense::click()
                    } else {
                        Sense::click_and_drag()
                    };
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H), sense);
                    let picked = !e.dir && pane.selected.contains(&e.name);
                    // While files are dragged here: a folder under the pointer takes them.
                    let target = drop_here && e.dir && pointer.is_some_and(|p| rect.contains(p));
                    if target {
                        drop_row = Some(browse::join(&pane.path, &e.name));
                    }
                    let hovered = resp.hovered() && dragging.is_none();
                    let fill = if picked {
                        p.accent.gamma_multiply(0.22)
                    } else if hovered || target {
                        p.chip
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(rect, p.corner.small, fill);
                    if target {
                        dashed_outline(ui, p, rect);
                    }
                    let (size_right, date_right) = cols(rect);
                    let icon = if e.dir {
                        signs::FOLDER
                    } else {
                        file_icon(&e.name)
                    };
                    ui.painter().text(
                        egui::pos2(rect.left() + 10.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        icon,
                        FontId::proportional(p.size.item),
                        p.text,
                    );
                    let name_left = rect.left() + 34.0;
                    let name_end = if show_size {
                        size_right - SIZE_W
                    } else {
                        rect.right() - 10.0
                    };
                    let name_w = (name_end - name_left).max(40.0);
                    let galley = ui
                        .painter()
                        .layout_job(elided(&e.name, p.size.row, name_w, p.text));
                    let elided_name = galley.elided;
                    ui.painter().galley(
                        egui::pos2(name_left, rect.center().y - galley.size().y / 2.0),
                        galley,
                        p.text,
                    );
                    let small = |text: String, x: f32| {
                        ui.painter().text(
                            egui::pos2(x, rect.center().y),
                            Align2::RIGHT_CENTER,
                            text,
                            FontId::proportional(p.size.small),
                            p.muted,
                        );
                    };
                    if show_size && !e.dir {
                        small(human_size(e.size), size_right);
                    }
                    if show_date && e.modified > 0 {
                        small(local_datetime(e.modified), date_right);
                    }
                    if hovered {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let resp = if elided_name {
                        resp.on_hover_text(&e.name)
                    } else {
                        resp
                    };
                    if resp.drag_started() {
                        start_drag = Some(i);
                    } else if resp.double_clicked() {
                        if e.dir {
                            open = Some(e.name.clone());
                        } else {
                            copy.push(browse::join(&pane.path, &e.name));
                        }
                    } else if resp.clicked() {
                        pick(&mut *pane, entries, i, ctrl, shift);
                    }
                }
            });
        if let Some(i) = start_drag {
            // A picked file drags all picked files; another one drags only itself.
            let name = &entries[i].name;
            if !pane.selected.contains(name) {
                pane.selected.clear();
                pane.selected.insert(name.clone());
                pane.anchor = Some(i);
            }
            let paths = pane
                .selected
                .iter()
                .map(|n| browse::join(&pane.path, n))
                .collect();
            egui::DragAndDrop::set_payload(ui.ctx(), Dragged { from: side, paths });
        }
        if let Some(name) = open {
            let path = browse::join(&pane.path, &name);
            pane.go(path);
        }
        if let Some(row) = drop_row {
            fs.drop_row = Some((side, row));
        }
        if !copy.is_empty() {
            match side {
                // A file here: open it, as a file manager does.
                Side::Here => {
                    for path in &copy {
                        if let Some(real) = here_path(l, path) {
                            crate::notify::open_path(&real);
                        }
                    }
                }
                Side::There => {
                    let into = fs.here.path.clone();
                    copy_files(self.send, &self.d.id, Side::There, copy, &into, self.d);
                }
            }
        }
    }

    /// What's going on: files on their way, or "Copy N files" for the picked ones.
    fn footer(&self, ui: &mut egui::Ui, side: Side, fs: &mut FilesState) {
        let p = self.p;
        let d = self.d;
        let st = self.st;
        ui.horizontal(|ui| {
            ui.set_min_height(26.0);
            // Files on their way: from the device for this side, to it for the other.
            let incoming = side == Side::Here;
            let moving: Vec<_> = st
                .transfers
                .iter()
                .filter(|t| t.key.incoming == incoming && t.key.peer == d.id)
                .filter(|t| !t.state.finished())
                .collect();
            if !moving.is_empty() {
                let (done, total) = moving
                    .iter()
                    .fold((0u64, 0u64), |(a, b), t| (a + t.done, b + t.size.max(1)));
                let what = if moving.len() == 1 {
                    moving[0].name.clone()
                } else {
                    format!("{} files", moving.len())
                };
                let verb = if incoming { "Getting" } else { "Sending" };
                ui.label(
                    RichText::new(format!(
                        "{verb} {what}, {} %",
                        done.saturating_mul(100) / total.max(1)
                    ))
                    .size(p.size.small)
                    .color(p.accent),
                );
            } else if let Some(t) = st
                .transfers
                .iter()
                .rev()
                .find(|t| t.key.incoming == incoming && t.key.peer == d.id)
                .filter(|t| t.state.finished())
                .filter(|t| hubba_core::time::now_unix() - t.finished_at < 30)
            {
                match &t.state {
                    TransferState::Done(path) if incoming => {
                        let text = format!("✔ {} · Show in folder", t.name);
                        if theme::text_button(ui, &text, p.size.small, theme::Tone::Link).clicked()
                        {
                            if let Some(dir) = path.parent() {
                                crate::notify::open_path(dir);
                            }
                        }
                    }
                    TransferState::Done(_) => {
                        ui.label(
                            RichText::new(format!("✔ {} copied", t.name))
                                .size(p.size.small)
                                .color(p.muted),
                        );
                    }
                    TransferState::Failed(why) => {
                        ui.label(
                            RichText::new(format!("⚠ {}: {why}", t.name))
                                .size(p.size.small)
                                .color(p.warning),
                        );
                    }
                    _ => {}
                }
            }
            let pane = fs.pane(side);
            let n = pane.selected.len();
            if n == 0 {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let files = if n == 1 {
                    "1 file".to_owned()
                } else {
                    format!("{n} files")
                };
                let (label, tip) = match side {
                    Side::Here => (
                        format!("Copy {files} to {}  →", d.name),
                        "Into the folder shown on the right (or drag them there)",
                    ),
                    Side::There => (
                        format!("←  Copy {files} here"),
                        "Into the folder shown on the left (or drag them there)",
                    ),
                };
                let b =
                    Button::new(RichText::new(label).color(p.on_fill).bold(p)).filled(p, p.accent);
                let can = side == Side::There || d.connected;
                if ui.add_enabled(can, b).on_hover_text(tip).clicked() {
                    copy_picked(fs, side, d, self.send);
                }
            });
        });
    }
}

/// The real path of a file shown on this computer's side, from the folder's location.
fn here_path(l: &Listing, path: &str) -> Option<PathBuf> {
    let name = path.rsplit('/').next()?;
    (!l.location.is_empty()).then(|| PathBuf::from(&l.location).join(name))
}

/// Copy the picked files on `side` to the folder shown on the other side.
fn copy_picked(fs: &mut FilesState, side: Side, d: &DeviceView, send: &dyn Fn(Command)) {
    let pane = fs.pane(side);
    let paths: Vec<String> = std::mem::take(&mut pane.selected)
        .iter()
        .map(|n| browse::join(&pane.path, n))
        .collect();
    let into = fs.pane(side.other()).path.clone();
    copy_files(send, &d.id, side, paths, &into, d);
}

/// Copy files from `from`'s side into folder `into` on the other side. On the device's
/// root (or when it doesn't let us add files) they go to its download folder; on this
/// computer's root, to ours.
fn copy_files(
    send: &dyn Fn(Command),
    id: &str,
    from: Side,
    paths: Vec<String>,
    into: &str,
    d: &DeviceView,
) {
    if !browse::is_relative(into) {
        return; // still finding a typed path
    }
    match from {
        Side::Here => {
            let into = if d.files_addable { into } else { "" };
            send(Command::SendHereTo(id.to_owned(), paths, into.to_owned()));
        }
        Side::There => {
            for path in paths {
                send(if into.is_empty() {
                    Command::Fetch(id.to_owned(), path)
                } else {
                    Command::FetchInto(id.to_owned(), path, into.to_owned())
                });
            }
        }
    }
}

/// Files dragged inside the page: where they'd go, and the copy when they're dropped.
fn drag_between(
    ui: &egui::Ui,
    p: &Palette,
    fs: &mut FilesState,
    d: &DeviceView,
    dragged: &Dragged,
    send: &dyn Fn(Command),
) {
    let to = dragged.from.other();
    let Some(target) = fs.rects[to as usize] else {
        return;
    };
    let pointer = ui.ctx().pointer_latest_pos();
    let over = pointer.is_some_and(|pos| target.contains(pos));
    let folder = fs
        .drop_row
        .clone()
        .filter(|(side, _)| *side == to)
        .map_or_else(|| fs.pane(to).path.clone(), |(_, path)| path);
    let what = if dragged.paths.len() == 1 {
        dragged.paths[0].rsplit('/').next().unwrap_or("").to_owned()
    } else {
        format!("{} files", dragged.paths.len())
    };
    let shown_folder = folder.rsplit('/').next().unwrap_or("").to_owned();
    let place = match to {
        Side::There if !d.connected => format!("{} is not connected", d.name),
        Side::There if folder.is_empty() || !d.files_addable => {
            format!("{}'s download folder", d.name)
        }
        Side::Here if folder.is_empty() => "this computer's download folder".to_owned(),
        _ => shown_folder,
    };
    if over {
        dashed_outline(ui, p, target.shrink(2.0));
    }
    if let Some(pos) = pointer {
        let text = if over {
            format!("Copy {what} to {place}")
        } else {
            what.clone()
        };
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("hubba-files-drag"));
        let tip = ui.ctx().layer_painter(layer);
        let galley = tip.layout_no_wrap(text, FontId::proportional(p.size.body), p.text);
        let r = Rect::from_min_size(pos + egui::vec2(14.0, 10.0), galley.size())
            .expand2(egui::vec2(9.0, 5.0));
        tip.rect(
            r,
            p.corner.small,
            p.panel,
            Stroke::new(1.0, if over { p.accent } else { p.line }),
            egui::StrokeKind::Inside,
        );
        tip.galley(r.min + egui::vec2(9.0, 5.0), galley, p.text);
    }
    ui.ctx().set_cursor_icon(if over {
        egui::CursorIcon::Copy
    } else {
        egui::CursorIcon::Grabbing
    });
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        if over && (to == Side::Here || d.connected) {
            copy_files(send, &d.id, dragged.from, dragged.paths.clone(), &folder, d);
            fs.pane(dragged.from).selected.clear();
        }
    }
}

/// A click on row `i`: pick only it, or with Ctrl add/remove it, or with Shift pick
/// everything from the last clicked row to it. Folders are opened, not picked.
fn pick(pane: &mut Pane, entries: &[Entry], i: usize, ctrl: bool, shift: bool) {
    let name = entries[i].name.clone();
    if shift {
        let from = pane.anchor.unwrap_or(i).min(entries.len() - 1);
        let (a, b) = (from.min(i), from.max(i));
        if !ctrl {
            pane.selected.clear();
        }
        for e in &entries[a..=b] {
            if !e.dir {
                pane.selected.insert(e.name.clone());
            }
        }
        return;
    }
    pane.anchor = Some(i);
    if entries[i].dir {
        if !ctrl {
            pane.selected.clear();
        }
        return;
    }
    if ctrl {
        if !pane.selected.remove(&name) {
            pane.selected.insert(name);
        }
    } else {
        pane.selected.clear();
        pane.selected.insert(name);
    }
}

/// One line of text, cut with "…" to fit `width`.
fn elided(text: &str, size: f32, width: f32, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job
}

/// A picture for the kind of file.
fn file_icon(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map_or("", |(_, e)| e)
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "svg" => signs::PICTURE,
        "mp3" | "flac" | "wav" | "ogg" | "m4a" => signs::MUSIC,
        "mp4" | "mkv" | "mov" | "avi" | "webm" => signs::FILM,
        "zip" | "7z" | "rar" | "gz" | "tar" | "xz" => signs::PACKAGE,
        _ => signs::FILE,
    }
}

/// Keys work on the side clicked last: Enter copies the picked files to the other side,
/// Esc lets go of the picks, and [`SHORTCUTS`]. True: Esc with nothing picked, to leave
/// the page.
fn keys(
    ui: &egui::Ui,
    fs: &mut FilesState,
    st: &Status,
    d: &DeviceView,
    send: &dyn Fn(Command),
) -> bool {
    if ui.ctx().egui_wants_keyboard_input() {
        return false;
    }
    let up = shortcuts::pressed(ui.ctx(), &UP);
    let all = shortcuts::pressed(ui.ctx(), &SELECT_ALL);
    let address = shortcuts::pressed(ui.ctx(), &ADDRESS);
    let refresh = shortcuts::pressed(ui.ctx(), &REFRESH);
    let (enter, esc) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let side = fs.focus;
    if enter && !fs.pane(side).selected.is_empty() {
        copy_picked(fs, side, d, send);
    }
    if up {
        fs.pane(side).up();
    }
    if refresh {
        fs.here.asked = None;
        fs.there.asked = None;
    }
    if address {
        let pane = fs.pane(side);
        pane.typing = Some(pane.path.clone());
        pane.focus_bar = true;
    }
    if all {
        let l = match side {
            Side::Here => Some(&st.here),
            Side::There => st.listings.get(&d.id),
        };
        let pane = fs.pane(side);
        if let Some(l) = l.filter(|l| l.path == pane.path) {
            pane.selected = l
                .entries
                .iter()
                .filter(|e| !e.dir)
                .map(|e| e.name.clone())
                .collect();
        }
    }
    if esc {
        let pane = fs.pane(side);
        if pane.selected.is_empty() {
            return true;
        }
        pane.selected.clear();
    }
    false
}

/// While files from outside hubba are dragged over the window: where they will go.
fn drop_overlay(ui: &egui::Ui, p: &Palette, page: Rect, fs: &FilesState, d: &DeviceView, n: usize) {
    ui.ctx().request_repaint_after(Duration::from_millis(50));
    let what = if n == 1 {
        "it".to_string()
    } else {
        format!("{n} files")
    };
    let folder = fs.there.path.rsplit('/').next().unwrap_or("");
    let text = if !d.connected {
        format!("{} is not connected", d.name)
    } else if d.files_addable && !folder.is_empty() {
        format!("⬇  Drop to copy {what} into {folder} on {}", d.name)
    } else {
        format!("⬇  Drop to send {what} to {}'s download folder", d.name)
    };
    let area = fs.rects[Side::There as usize].unwrap_or(page);
    ui.painter()
        .rect_filled(area, p.corner.card, p.bg.gamma_multiply(0.85));
    dashed_outline(ui, p, area.shrink(4.0));
    ui.painter().text(
        area.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(p.size.question),
        p.text,
    );
}
