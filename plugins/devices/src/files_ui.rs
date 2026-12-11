//! The Files page: a paired device's folders, like a file manager (Explorer). Click picks
//! a file (Ctrl or Shift for several), double-click opens a folder or gets a file, "Get"
//! copies files to this computer. Files dropped on the page go into the folder shown,
//! when that device lets this computer add files; otherwise to its download folder.

use std::time::{Duration, Instant};

use hubba_core::egui::{
    self, text::LayoutJob, text::TextWrapping, Align, Align2, Button, Color32, CornerRadius,
    FontId, Frame, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
};
use hubba_core::theme::{self, Palette};
use hubba_core::time::local_datetime;

use crate::browse::{self, Entry};
use crate::model::human_size;
use crate::service::{Command, DeviceView, Status, TransferState};
use crate::ui::{dashed_outline, notices, short_path, Drag, UiState, View};

const ROW_H: f32 = 30.0;
const SIZE_W: f32 = 90.0;
const DATE_W: f32 = 140.0;

pub fn show(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    d: &DeviceView,
    st_ui: &mut UiState,
    drag: Option<Drag>,
    send: &dyn Fn(Command),
) {
    ask_for_folder(d, st_ui, send);
    let page = ui.max_rect().intersect(ui.clip_rect());
    Frame::new()
        .inner_margin(Margin::symmetric(28, 22))
        .show(ui, |ui| {
            let visible = ui.clip_rect().right() - ui.max_rect().left() - 28.0;
            ui.set_max_width(visible.clamp(240.0, 1100.0));
            header(ui, p, d, st_ui);
            ui.add_space(6.0);
            breadcrumb(ui, p, d, st_ui);
            ui.add_space(10.0);
            let footer_h = 64.0;
            let body_h = (ui.available_height() - footer_h).max(ROW_H * 3.0);
            ui.allocate_ui(egui::vec2(ui.available_width(), body_h), |ui| {
                ui.set_min_height(body_h);
                body(ui, p, st, d, st_ui, send);
            });
            footer(ui, p, st, d, st_ui, send);
        });
    keys(ui, st, d, st_ui, send);
    if let Some(drag) = drag {
        drop_overlay(ui, p, page, d, st_ui, drag.files);
    }
}

/// Ask the device for the folder shown, once: on opening it, after back/forward, and
/// again after a reconnect.
fn ask_for_folder(d: &DeviceView, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    if !d.connected || d.files_browsable != Some(true) {
        st_ui.files_asked = None;
        return;
    }
    let asked = st_ui
        .files_asked
        .as_ref()
        .is_some_and(|(id, path, _)| *id == d.id && *path == st_ui.files_path);
    if !asked {
        send(Command::Browse {
            device: d.id.clone(),
            path: st_ui.files_path.clone(),
            request: None,
        });
        st_ui.files_asked = Some((d.id.clone(), st_ui.files_path.clone(), Instant::now()));
    }
}

fn header(ui: &mut egui::Ui, p: &Palette, d: &DeviceView, st_ui: &mut UiState) {
    ui.horizontal(|ui| {
        if ui
            .button("←  Devices")
            .on_hover_text("Back to Devices")
            .clicked()
        {
            st_ui.view = View::List;
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Files on {}", d.name))
                .size(22.0)
                .strong(),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::text_button(ui, "⟳  Refresh", 12.5, theme::Tone::Quiet)
                .on_hover_text("Look in this folder again")
                .clicked()
            {
                st_ui.files_asked = None;
            }
            if !d.connected {
                ui.label(RichText::new("Not connected").size(12.5).color(p.muted));
            }
        });
    });
}

/// "Stationara › Home › Documents": every part but the last opens that folder.
fn breadcrumb(ui: &mut egui::Ui, p: &Palette, d: &DeviceView, st_ui: &mut UiState) {
    let mut go = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let path = st_ui.files_path.clone();
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let crumbs = std::iter::once((d.name.as_str(), String::new())).chain(
            parts
                .iter()
                .enumerate()
                .map(|(i, name)| (*name, parts[..=i].join("/"))),
        );
        let last = parts.len();
        for (i, (name, target)) in crumbs.enumerate() {
            if i > 0 {
                ui.label(RichText::new("›").color(p.muted));
            }
            if i == last {
                ui.label(RichText::new(name).strong());
            } else if theme::text_button(ui, name, 14.0, theme::Tone::Link).clicked() {
                go = Some(target);
            }
        }
    });
    if let Some(path) = go {
        st_ui.open_folder(&d.id.clone(), path);
    }
}

/// The folder's contents, or why there is nothing to show.
fn body(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    d: &DeviceView,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.add_space(12.0);
        ui.label(RichText::new(text).color(p.muted));
    };
    if !d.connected {
        return muted(ui, &format!("{} is not connected right now.", d.name));
    }
    match d.files_browsable {
        Some(true) => {}
        Some(false) => {
            return muted(
                ui,
                &format!(
                    "{} doesn't let this computer browse its files. Turn on \
                     \"Let it browse my files\" for this computer in hubba on {}.",
                    d.name, d.name
                ),
            );
        }
        None => return muted(ui, "Update hubba on that computer to browse its files."),
    }
    let listing = st
        .listings
        .get(&d.id)
        .filter(|l| l.path == st_ui.files_path);
    let Some(l) = listing.filter(|l| !l.loading || !l.entries.is_empty()) else {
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
        let text = if st_ui.files_path.is_empty() {
            "That computer shares nothing it can show."
        } else {
            "This folder is empty."
        };
        return muted(ui, text);
    }
    // Forget picks that are no longer there (deleted on that computer).
    st_ui
        .files_selected
        .retain(|n| l.entries.iter().any(|e| !e.dir && e.name == *n));
    table(ui, p, d, &l.entries, st_ui, send);
    if l.truncated {
        ui.label(
            RichText::new(format!(
                "Showing the first {} items: this folder has more.",
                browse::MAX_ENTRIES
            ))
            .size(12.0)
            .color(p.muted),
        );
    }
}

fn table(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    entries: &[Entry],
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let w = ui.available_width();
    let show_date = w > 520.0;
    let cols = |rect: Rect| {
        let date = if show_date { DATE_W } else { 0.0 };
        let size_right = rect.right() - 12.0 - date;
        (size_right, rect.right() - 12.0)
    };
    // Column titles.
    let (head, _) = ui.allocate_exact_size(egui::vec2(w, 24.0), Sense::hover());
    let (size_right, date_right) = cols(head);
    let title = |pos: egui::Pos2, align: Align2, text: &str| {
        ui.painter()
            .text(pos, align, text, FontId::proportional(11.5), p.muted);
    };
    title(
        egui::pos2(head.left() + 12.0, head.center().y),
        Align2::LEFT_CENTER,
        "NAME",
    );
    title(
        egui::pos2(size_right, head.center().y),
        Align2::RIGHT_CENTER,
        "SIZE",
    );
    if show_date {
        title(
            egui::pos2(date_right, head.center().y),
            Align2::RIGHT_CENTER,
            "CHANGED",
        );
    }
    ui.painter()
        .hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.line));

    let mut open = None;
    let mut get = Vec::new();
    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    ScrollArea::vertical()
        .auto_shrink(false)
        .max_height(ui.available_height() - 20.0)
        .show_rows(ui, ROW_H, entries.len(), |ui, range| {
            for i in range {
                let e = &entries[i];
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H), Sense::click());
                let picked = !e.dir && st_ui.files_selected.contains(&e.name);
                let hovered = resp.hovered();
                let fill = if picked {
                    p.accent.gamma_multiply(0.22)
                } else if hovered {
                    p.chip
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
                let (size_right, date_right) = cols(rect);
                let icon = if e.dir { "📁" } else { file_icon(&e.name) };
                ui.painter().text(
                    egui::pos2(rect.left() + 12.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    icon,
                    FontId::proportional(15.0),
                    p.text,
                );
                // Room for the name: up to the size column, minus "Get" while hovered.
                let get_w = if hovered && !e.dir { 70.0 } else { 0.0 };
                let name_left = rect.left() + 40.0;
                let name_w = (size_right - SIZE_W - get_w - name_left).max(40.0);
                let galley = ui.painter().layout_job(elided(&e.name, name_w, p.text));
                let elided_name = galley.elided;
                ui.painter().galley(
                    egui::pos2(name_left, rect.center().y - galley.size().y / 2.0),
                    galley,
                    p.text,
                );
                let small = |text: String| (text, FontId::proportional(12.5), p.muted);
                if !e.dir {
                    let (t, f, c) = small(human_size(e.size));
                    ui.painter().text(
                        egui::pos2(size_right, rect.center().y),
                        Align2::RIGHT_CENTER,
                        t,
                        f,
                        c,
                    );
                }
                if show_date && e.modified > 0 {
                    let (t, f, c) = small(local_datetime(e.modified));
                    ui.painter().text(
                        egui::pos2(date_right, rect.center().y),
                        Align2::RIGHT_CENTER,
                        t,
                        f,
                        c,
                    );
                }
                if hovered && !e.dir {
                    let b = Rect::from_min_size(
                        egui::pos2(size_right - SIZE_W - get_w + 6.0, rect.center().y - 11.0),
                        egui::vec2(get_w - 12.0, 22.0),
                    );
                    // Drawn by hand on top of the row, so it never moves the rows.
                    let r = ui
                        .interact(b, egui::Id::unique(("hubba-files-get", i)), Sense::click())
                        .on_hover_text("Copy it to this computer");
                    let fill = if r.hovered() { p.accent } else { p.panel };
                    ui.painter().rect(
                        b,
                        CornerRadius::same(6),
                        fill,
                        Stroke::new(1.0, if r.hovered() { p.accent } else { p.line }),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        b.center(),
                        Align2::CENTER_CENTER,
                        "⬇ Get",
                        FontId::proportional(12.5),
                        if r.hovered() { Color32::WHITE } else { p.text },
                    );
                    if r.clicked() {
                        get.push(e.name.clone());
                    }
                }
                if hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let resp = if elided_name {
                    resp.on_hover_text(&e.name)
                } else {
                    resp
                };
                if resp.double_clicked() {
                    if e.dir {
                        open = Some(e.name.clone());
                    } else {
                        get.push(e.name.clone());
                    }
                } else if resp.clicked() {
                    pick(entries, i, st_ui, ctrl, shift);
                }
            }
        });
    if let Some(name) = open {
        let path = browse::join(&st_ui.files_path, &name);
        st_ui.open_folder(&d.id.clone(), path);
    }
    for name in get {
        send(Command::Fetch(
            d.id.clone(),
            browse::join(&st_ui.files_path, &name),
        ));
    }
}

/// A click on row `i`: pick only it, or with Ctrl add/remove it, or with Shift pick
/// everything from the last clicked row to it. Folders are opened, not picked.
fn pick(entries: &[Entry], i: usize, st_ui: &mut UiState, ctrl: bool, shift: bool) {
    let name = entries[i].name.clone();
    if shift {
        let from = st_ui.files_anchor.unwrap_or(i).min(entries.len() - 1);
        let (a, b) = (from.min(i), from.max(i));
        if !ctrl {
            st_ui.files_selected.clear();
        }
        for e in &entries[a..=b] {
            if !e.dir {
                st_ui.files_selected.insert(e.name.clone());
            }
        }
        return;
    }
    st_ui.files_anchor = Some(i);
    if entries[i].dir {
        if !ctrl {
            st_ui.files_selected.clear();
        }
        return;
    }
    if ctrl {
        if !st_ui.files_selected.remove(&name) {
            st_ui.files_selected.insert(name);
        }
    } else {
        st_ui.files_selected.clear();
        st_ui.files_selected.insert(name);
    }
}

/// One line of text, cut with "…" to fit `width`.
fn elided(text: &str, width: f32, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(14.0), color);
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
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "svg" => "🖼",
        "mp3" | "flac" | "wav" | "ogg" | "m4a" => "🎵",
        "mp4" | "mkv" | "mov" | "avi" | "webm" => "🎞",
        "zip" | "7z" | "rar" | "gz" | "tar" | "xz" => "🗜",
        _ => "📄",
    }
}

/// Where gotten files go, what's on its way, and "Get N files" for picked files.
fn footer(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    d: &DeviceView,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    ui.add_space(6.0);
    let dir = st.download_dir.display().to_string();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Files you get go to {}", short_path(&dir)))
                .size(12.5)
                .color(p.muted),
        )
        .on_hover_text(&dir);
        // Files coming from that device right now.
        let coming: Vec<_> = st
            .transfers
            .iter()
            .filter(|t| t.key.incoming && t.key.peer == d.id && !t.state.finished())
            .collect();
        if !coming.is_empty() {
            let (done, size) = coming
                .iter()
                .fold((0u64, 0u64), |(a, b), t| (a + t.done, b + t.size.max(1)));
            let what = if coming.len() == 1 {
                coming[0].name.clone()
            } else {
                format!("{} files", coming.len())
            };
            ui.label(
                RichText::new(format!(
                    "· getting {what}, {} %",
                    done.saturating_mul(100) / size.max(1)
                ))
                .size(12.5)
                .color(p.accent),
            );
        } else if let Some(t) = st
            .transfers
            .iter()
            .rev()
            .find(|t| t.key.incoming && t.key.peer == d.id && t.state.finished())
            .filter(|t| hubba_core::time::now_unix() - t.finished_at < 30)
        {
            if let TransferState::Done(path) = &t.state {
                if theme::text_button(
                    ui,
                    &format!("✔ {} · Show in folder", t.name),
                    12.5,
                    theme::Tone::Link,
                )
                .clicked()
                {
                    if let Some(dir) = path.parent() {
                        crate::notify::open_path(dir);
                    }
                }
            }
        }
        let n = st_ui.files_selected.len();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if n > 0 {
                let label = if n == 1 {
                    "⬇  Get 1 file".to_string()
                } else {
                    format!("⬇  Get {n} files")
                };
                let b =
                    Button::new(RichText::new(label).color(Color32::WHITE).strong()).fill(p.accent);
                if ui
                    .add(b)
                    .on_hover_text("Copy them to this computer")
                    .clicked()
                {
                    get_selected(d, st_ui, send);
                }
            }
        });
    });
    if !st_ui.files_path.is_empty() {
        let hint = if d.files_addable {
            "Drop files here to copy them into this folder."
        } else {
            "Dropped files go to that computer's download folder (adding files here is off there)."
        };
        ui.label(
            RichText::new(hint)
                .size(11.5)
                .color(p.muted.gamma_multiply(0.75)),
        );
    }
    notices(ui, p, st);
}

fn get_selected(d: &DeviceView, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    for name in std::mem::take(&mut st_ui.files_selected) {
        send(Command::Fetch(
            d.id.clone(),
            browse::join(&st_ui.files_path, &name),
        ));
    }
}

/// Enter gets the picked files, Backspace goes up a folder, Ctrl+A picks every file,
/// Esc lets go of the picks.
fn keys(ui: &egui::Ui, st: &Status, d: &DeviceView, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let (enter, back, all, esc) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Backspace),
            i.modifiers.command && i.key_pressed(egui::Key::A),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if enter && !st_ui.files_selected.is_empty() {
        get_selected(d, st_ui, send);
    }
    if back && !st_ui.files_path.is_empty() {
        let up = st_ui
            .files_path
            .rsplit_once('/')
            .map_or_else(String::new, |(parent, _)| parent.to_owned());
        st_ui.open_folder(&d.id.clone(), up);
    }
    if all {
        if let Some(l) = st
            .listings
            .get(&d.id)
            .filter(|l| l.path == st_ui.files_path)
        {
            st_ui.files_selected = l
                .entries
                .iter()
                .filter(|e| !e.dir)
                .map(|e| e.name.clone())
                .collect();
        }
    }
    if esc {
        if st_ui.files_selected.is_empty() {
            st_ui.view = View::List;
        } else {
            st_ui.files_selected.clear();
        }
    }
}

/// While files are dragged over the window: where they will go if dropped.
fn drop_overlay(
    ui: &egui::Ui,
    p: &Palette,
    rect: Rect,
    d: &DeviceView,
    st_ui: &UiState,
    files: usize,
) {
    ui.ctx().request_repaint_after(Duration::from_millis(50));
    let what = if files == 1 {
        "it".to_string()
    } else {
        format!("{files} files")
    };
    let folder = st_ui.files_path.rsplit('/').next().unwrap_or("");
    let text = if !d.connected {
        format!("{} is not connected", d.name)
    } else if d.files_addable && !folder.is_empty() {
        format!("⬇  Drop to copy {what} into {folder}")
    } else {
        format!("⬇  Drop to send {what} to {}'s download folder", d.name)
    };
    let area = rect.shrink(10.0);
    ui.painter()
        .rect_filled(area, CornerRadius::same(12), p.bg.gamma_multiply(0.85));
    dashed_outline(ui, p, area);
    ui.painter().text(
        area.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(17.0),
        p.text,
    );
}
