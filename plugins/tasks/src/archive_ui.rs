//! The archive in the window (T-159): finished tasks put away from the Done column, by
//! themselves after some days ([`crate::model::Board::to_archive`]) or with the box
//! button above Done. Every board has its own. Nothing is deleted: a click opens a task,
//! "Put back" returns it to its column, and the global search still finds it.

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, Align, Color32, CornerRadius, Label, Layout, Margin, Rect, RichText, Sense, Stroke,
    TextEdit, UiBuilder,
};
use hubba_core::search::Matcher;
use hubba_core::theme::{self, soft, Palette, ThemedText};
use hubba_core::time::{local_datetime, now_unix, relative};

use crate::model::{Status, Task};
use crate::TasksPlugin;

/// Height of a row on the archive page.
const ROW_H: f32 = 38.0;

/// The days a board can be set to (Board settings); 0 = never by itself.
pub const DAYS: [u32; 5] = [7, 14, 30, 90, 0];

/// "After 14 days" / "Never".
pub fn days_label(days: u32) -> String {
    match days {
        0 => "Never".to_owned(),
        1 => "After 1 day".to_owned(),
        n => format!("After {n} days"),
    }
}

/// The archive's icon, a box with a lid, painted `s` wide around `c`.
pub fn box_icon(painter: &egui::Painter, c: egui::Pos2, s: f32, color: Color32) {
    let stroke = Stroke::new(1.2, color);
    let u = s / 14.0;
    let at = |x: f32, y: f32| c + egui::vec2(x * u, y * u);
    painter.rect_stroke(
        Rect::from_min_max(at(-6.5, -5.5), at(6.5, -2.0)),
        CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Middle,
    );
    painter.line(
        vec![at(-5.3, -2.0), at(-5.3, 5.5), at(5.3, 5.5), at(5.3, -2.0)],
        stroke,
    );
    painter.line_segment([at(-1.8, 1.0), at(1.8, 1.0)], stroke);
}

/// "142 archived", small in the right end of `row` (the bottom of the Done column).
/// Returns true when clicked.
pub fn link(ui: &egui::Ui, p: &Palette, row: Rect, n: usize) -> bool {
    let font = egui::FontId::proportional(p.size.small);
    let text =
        ui.painter()
            .layout_no_wrap(format!("{n} archived"), font, soft(p.muted, p.detail.tools));
    let w = text.size().x + 18.0;
    let rect = Rect::from_min_max(egui::pos2(row.right() - w, row.top()), row.right_bottom());
    let resp = ui
        .interact(
            rect.expand2(egui::vec2(6.0, 3.0)),
            egui::Id::unique("hubba-tasks-archived-link"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Open this board's archive");
    let color = if resp.hovered() {
        ui.painter().rect_filled(
            resp.rect,
            p.corner.small,
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
        p.text
    } else {
        soft(p.muted, p.detail.tools)
    };
    let c = rect.left_center();
    box_icon(ui.painter(), c + egui::vec2(6.0, 0.0), 11.0, color);
    let at = egui::pos2(c.x + 18.0, c.y - text.size().y / 2.0);
    ui.painter()
        .galley_with_override_text_color(at, text, color);
    resp.clicked()
}

/// The archive's page header, on the right: search field and the way back.
pub fn header(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if theme::text_button(ui, "Back to the board", p.size.item, theme::Tone::Link).clicked() {
            plugin.ui.archive_open = false;
        }
        let find = ui.add(
            TextEdit::singleline(&mut plugin.ui.archive_search)
                .hint_text("Search the archive…")
                .desired_width(ui.available_width().min(240.0))
                .margin(Margin::symmetric(10, 6)),
        );
        if edit::left(&find) == Some(Left::Esc) {
            plugin.ui.archive_search.clear();
        }
    });
}

/// The open board's archived tasks, the latest first.
pub fn page(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(name) = plugin.view.get().board.clone() else {
        plugin.ui.archive_open = false;
        return;
    };
    let board = plugin.board();
    let days = board.archive_days(&name);
    let text = if days == 0 {
        "Finished tasks you put away. Nothing here is deleted, and the search at the top still finds them.".to_owned()
    } else {
        format!(
            "Tasks come here when they have been Done for {days} days. Nothing here is deleted, and the search at the top still finds them."
        )
    };
    ui.label(RichText::new(text).size(p.size.note).color(p.muted));
    ui.add_space(10.0);
    let mut list = board.archive(&name);
    if list.is_empty() {
        ui.label(RichText::new("Nothing is archived on this board yet.").color(p.muted));
        return;
    }
    let find = Matcher::new(&plugin.ui.archive_search);
    if !find.is_empty() {
        list.retain(|t| {
            let text = format!(
                "{} {} {}",
                t.key(),
                t.title,
                board.tags_text(&t.tags, &t.tags)
            );
            find.score_text(&text).is_some()
        });
        if list.is_empty() {
            ui.label(RichText::new("No archived task matches.").color(p.muted));
            return;
        }
    }
    let selected = plugin.ui.selected;
    let mut open = None;
    let mut back = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_H, list.len(), |ui, rows| {
            for t in &list[rows] {
                let (clicked, put_back) = row(ui, p, t, selected == Some(t.id));
                if put_back {
                    back = Some(t.id);
                } else if clicked {
                    open = Some(t.id);
                }
            }
        });
    if let Some(id) = open {
        plugin.ui.selected = if selected == Some(id) { None } else { Some(id) };
    }
    if let Some(id) = back {
        plugin
            .store
            .update(|b| b.get_mut(id).map(|t| t.set_archived(false)));
    }
}

/// One archived task. Returns (clicked, "Put back" clicked).
fn row(ui: &mut egui::Ui, p: &Palette, t: &Task, selected: bool) -> (bool, bool) {
    let size = egui::vec2(ui.available_width(), ROW_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = resp.contains_pointer();
    ui.painter().rect(
        rect,
        p.corner.button,
        if hot { p.panel } else { p.column },
        Stroke::new(1.0, if selected || hot { p.accent } else { p.line }),
        egui::StrokeKind::Inside,
    );
    let mut put_back = false;
    let inner = UiBuilder::new()
        .max_rect(rect.shrink2(egui::vec2(12.0, 0.0)))
        .layout(Layout::right_to_left(Align::Center));
    ui.scope_builder(inner, |ui| {
        put_back = theme::text_button(ui, "Put back", p.size.body, theme::Tone::Link)
            .on_hover_text(format!("Back to {}", t.status.label()))
            .clicked();
        let plain = |text: RichText| Label::new(text).selectable(false);
        let at = t.archive_time().min(now_unix());
        ui.add(plain(
            RichText::new(relative(at))
                .size(p.size.small)
                .color(p.muted),
        ));
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let key = RichText::new(t.key())
                .number(p)
                .size(p.size.label)
                .color(p.muted);
            ui.add(plain(key));
            ui.add(plain(RichText::new(&t.title).color(p.text)).truncate());
        });
    });
    let resp = resp.on_hover_text(format!(
        "{} {}",
        if t.status == Status::Done {
            "Done"
        } else {
            "Archived"
        },
        local_datetime(t.archive_time().min(now_unix()))
    ));
    (resp.clicked(), put_back)
}
