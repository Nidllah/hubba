//! A task's steps (T-199): the checklist in the open task, and "3 of 5" with a bar on its
//! card.

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, pos2, vec2, Color32, CursorIcon, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit,
};
use hubba_core::theme::{self, soft, OpenCard, Palette, ThemedText};

use crate::links;
use crate::model::{Board, Status, Task};
use crate::steps::{Step, MAX_TEXT};
use crate::ui::status_color;

/// What is being typed: a new step, and the step whose text is being changed.
#[derive(Default)]
pub(crate) struct Typing {
    pub new: String,
    pub change: Option<(String, String)>,
}

/// What the person did to the steps.
pub(crate) enum Did {
    Add(String),
    Tick(String, bool),
    Rename(String, String),
    Remove(String),
}

impl Did {
    /// Returns the step that was removed, to offer "Undo".
    pub fn apply(self, t: &mut Task) -> Option<String> {
        match self {
            // The fields keep a step short enough; a full list just doesn't grow.
            Self::Add(text) => drop(t.add_steps(&[text])),
            Self::Tick(id, done) => drop(t.tick_step(&id, done)),
            Self::Rename(id, text) => drop(t.rename_step(&id, &text)),
            Self::Remove(id) => return t.remove_step(&id, true).then_some(id),
        }
        None
    }
}

const BOX: f32 = 16.0;
/// Between the box and its text.
const GAP: f32 = 10.0;
/// Around a row.
const PAD: egui::Vec2 = vec2(6.0, 6.0);
/// Room for ✎ and ✕ at the end of a row.
const ICON: f32 = 22.0;

/// The steps in the open task. Returns what was done, and the task whose key was clicked.
pub(crate) fn section(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    typing: &mut Typing,
) -> (Option<Did>, Option<u64>) {
    let title = match task.steps_done() {
        Some((done, all)) => format!("Steps ({done} of {all})"),
        None => "Steps".to_owned(),
    };
    theme::section_heading(ui, p, &title);
    let mut did = None;
    let mut follow = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for s in task.steps() {
            if typing.change.as_ref().is_some_and(|(id, _)| *id == s.id) {
                did = change_field(ui, typing).or(did.take());
                continue;
            }
            let (d, link) = row(ui, p, board, task, s, typing);
            did = d.or(did.take());
            follow = follow.or(link);
        }
    });
    if task.steps_done().is_some() {
        ui.add_space(4.0);
    }
    let field = ui.add(
        TextEdit::singleline(&mut typing.new)
            .id_salt(("new-step", task.id))
            .hint_text("Add a step…")
            .char_limit(MAX_TEXT)
            .desired_width(f32::INFINITY),
    );
    match edit::left(&field) {
        Some(Left::Esc) => typing.new.clear(),
        Some(how) => {
            let text = std::mem::take(&mut typing.new);
            if !text.trim().is_empty() {
                did = Some(Did::Add(text));
                // Steps come in a row: go on with the next one.
                if how == Left::Enter {
                    field.request_focus();
                }
            }
        }
        None => {}
    }
    (did, follow)
}

/// The field a step's text is changed in, where the step was.
fn change_field(ui: &mut egui::Ui, typing: &mut Typing) -> Option<Did> {
    let (id, text) = typing.change.as_mut()?;
    let field_id = egui::Id::unique(("change-step", &*id));
    let first = ui.data(|d| d.get_temp::<bool>(field_id)).is_none();
    let field = ui.add(
        // As many rows as it needs; Enter doesn't add one.
        TextEdit::multiline(text)
            .id(field_id)
            .desired_rows(1)
            .return_key(None)
            .char_limit(MAX_TEXT)
            .desired_width(f32::INFINITY),
    );
    if first {
        field.request_focus();
        ui.data_mut(|d| d.insert_temp(field_id, true));
        let end = egui::text::CCursor::new(text.chars().count());
        let mut state =
            egui::text_edit::TextEditState::load(ui.ctx(), field_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ui.ctx(), field_id);
        return None;
    }
    // A field with room for more rows doesn't leave itself on Enter.
    let enter = field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if enter {
        field.surrender_focus();
    }
    let left = edit::left(&field).or(enter.then_some(Left::Enter))?;
    ui.data_mut(|d| d.remove::<bool>(field_id));
    let (id, text) = typing.change.take()?;
    (left != Left::Esc && !text.trim().is_empty()).then_some(Did::Rename(id, text))
}

/// One step. A click anywhere on it ticks it; under the mouse it shows ✎ and ✕.
fn row(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    s: &Step,
    typing: &mut Typing,
) -> (Option<Did>, Option<u64>) {
    let mut did = None;
    let id = egui::Id::unique(("task-step", task.id, &s.id));
    let color = if s.done { p.muted } else { p.text };
    let links = links::in_task(board, task.id, &s.text);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = links::job(&s.text, &links, &font, color, p);
    let width = ui.available_width();
    job.wrap.max_width = (width - 2.0 * PAD.x - BOX - GAP - 2.0 * ICON).max(40.0);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let first_row = galley.rows.first().map_or(BOX, |r| r.rect().height());
    let height = galley.size().y.max(BOX) + 2.0 * PAD.y;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, s.done, &s.text));
    let hovered = ui.rect_contains_pointer(rect);
    let painter = ui.painter();
    if hovered || resp.has_focus() {
        painter.rect_filled(rect, p.corner.small, p.chip.gamma_multiply(0.6));
    }

    let at = rect.min + PAD;
    let middle = at.y + first_row.max(BOX) / 2.0;
    let tick = Rect::from_center_size(pos2(at.x + BOX / 2.0, middle), vec2(BOX, BOX));
    paint_tick(painter, p, tick, s.done, hovered);
    let text_at = pos2(at.x + BOX + GAP, middle - first_row / 2.0);
    painter.galley(text_at, galley.clone(), color);

    if resp.clicked() {
        did = Some(Did::Tick(s.id.clone(), !s.done));
    }
    let drawn = (&*galley, text_at);
    let follow = links::follow(
        ui,
        p,
        board,
        id.with("links"),
        &s.text,
        &links,
        drawn,
        false,
    );
    if hovered {
        ui.set_cursor_icon(CursorIcon::PointingHand);
        let icon = |n: f32| {
            let x = rect.right() - PAD.x - ICON * (n + 0.5);
            Rect::from_center_size(pos2(x, middle), vec2(ICON, ICON))
        };
        if small_icon(
            ui,
            p,
            icon(1.0),
            id.with("change"),
            "✎",
            p.text,
            "Change the text",
        ) {
            typing.change = Some((s.id.clone(), s.text.clone()));
        }
        if small_icon(ui, p, icon(0.0), id.with("remove"), "✕", p.danger, "Remove") {
            did = Some(Did::Remove(s.id.clone()));
        }
    }
    (did, follow)
}

/// The box of a step, like the one in the approved sketch: filled when it is done.
fn paint_tick(painter: &egui::Painter, p: &Palette, r: Rect, done: bool, hovered: bool) {
    let green = status_color(p, Status::Done);
    if !done {
        let line = if hovered { p.text } else { p.muted };
        let stroke = Stroke::new(1.5, line);
        painter.rect_stroke(r, p.corner.tick, stroke, StrokeKind::Inside);
        return;
    }
    painter.rect_filled(r, p.corner.tick, green);
    let c = r.center();
    let mark = vec![
        c + vec2(-3.6, 0.2),
        c + vec2(-1.1, 2.8),
        c + vec2(3.8, -2.6),
    ];
    painter.line(mark, Stroke::new(2.0, p.on_fill));
}

/// ✎ or ✕ on the row under the mouse: grey, `hot` when the mouse is on it.
fn small_icon(
    ui: &egui::Ui,
    p: &Palette,
    r: Rect,
    id: egui::Id,
    icon: &str,
    hot: Color32,
    hint: &str,
) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let color = if resp.hovered() {
        ui.painter()
            .rect_filled(r.shrink(1.0), p.corner.icon, p.chip);
        hot
    } else {
        p.muted
    };
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(p.size.note),
        color,
    );
    resp.on_hover_text(hint).clicked()
}

/// What a card says about the task's steps. Nothing when it is finished with all of them:
/// then the column says it.
pub(crate) fn on_card(t: &Task) -> Option<(usize, usize)> {
    t.steps_done()
        .filter(|(done, all)| t.status != Status::Done || done < all)
}

/// "3 of 5" at the top of a card.
pub(crate) fn count(ui: &mut egui::Ui, p: &Palette, (done, all): (usize, usize)) {
    let text = RichText::new(format!("{done} of {all}")).size(p.size.small);
    ui.label(text.number(p).color(soft(p.muted, p.detail.numbers)));
}

/// Narrower parts than this are drawn as one bar.
const MIN_PART: f32 = 10.0;

/// The thin bar under a card's title: a part per step, green from the left.
pub(crate) fn bar(ui: &mut egui::Ui, p: &Palette, (done, all): (usize, usize), open: bool) {
    const GAP: f32 = 3.0;
    let size = vec2(ui.available_width(), 4.0);
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    // The theme that fills the open card with its accent has no room for a green.
    let on = if open && p.style.open_card == OpenCard::Solid {
        p.text
    } else {
        status_color(p, Status::Done)
    };
    let off = p.muted.gamma_multiply(0.3);
    let round = p.corner.tick.min(2);
    let painter = ui.painter();
    let part = (r.width() + GAP) / all as f32 - GAP;
    if part < MIN_PART {
        painter.rect_filled(r, round, off);
        let mut filled = r;
        filled.set_width(r.width() * done as f32 / all as f32);
        painter.rect_filled(filled, round, on);
        return;
    }
    for i in 0..all {
        let x = r.left() + i as f32 * (part + GAP);
        let part = Rect::from_min_size(pos2(x, r.top()), vec2(part, r.height()));
        painter.rect_filled(part, round, if i < done { on } else { off });
    }
}

#[cfg(test)]
mod tests {
    use hubba_core::egui::{Event, Key};

    use super::*;
    use crate::quick_ui::tests::Window;

    fn steps(w: &Window) -> Vec<(String, bool)> {
        let t = w.plugin.board().get(1).unwrap();
        t.steps().map(|s| (s.text.clone(), s.done)).collect()
    }

    fn place(w: &Window, id: egui::Id) -> Rect {
        w.ctx.read_response(id).expect("it is drawn").rect
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see hubba-core's edit.rs
    fn steps_are_written_ticked_changed_and_removed() {
        let mut w = Window::new("steps");
        w.plugin.ui.selected = Some(1);
        w.frame(vec![]);
        w.frame(vec![]);
        // The field is as wide as the panel, under the description.
        let field = w.ctx.viewport(|v| {
            let all = v.prev_pass.widgets.layers().flat_map(|(_, r)| r.iter());
            let wide = all.filter(|r| r.rect.left() > 800.0 && r.rect.width() > 200.0);
            wide.filter(|r| r.sense == Sense::click_and_drag() && r.rect.height() < 24.0)
                .map(|r| r.rect)
                .max_by(|a, b| a.top().total_cmp(&b.top()))
                .unwrap()
        });
        w.click(field.center());
        w.frame(vec![Event::Text("Read".into())]);
        w.key(Key::Enter);
        // Still in the field: the next one. Leaving it saves too.
        w.frame(vec![Event::Text("Save".into())]);
        w.click(pos2(field.left() - 300.0, 880.0));
        let list = |a: &str, x: bool, b: &str, y: bool| vec![(a.into(), x), (b.into(), y)];
        assert_eq!(steps(&w), list("Read", false, "Save", false));

        let ids: Vec<String> = {
            let t = w.plugin.board().get(1).unwrap();
            t.steps().map(|s| s.id.clone()).collect()
        };
        let row = |n: usize| egui::Id::unique(("task-step", 1_u64, &ids[n]));
        w.frame(vec![]);
        let r = place(&w, row(0));
        w.click(r.center());
        assert_eq!(steps(&w), list("Read", true, "Save", false));

        // The mouse is on the row, so its icons are there.
        let change = place(&w, row(0).with("change"));
        w.click(change.center());
        w.frame(vec![]);
        w.frame(vec![Event::Text(" it".into())]);
        w.key(Key::Enter);
        assert_eq!(steps(&w), list("Read it", true, "Save", false));
        w.frame(vec![Event::PointerMoved(r.center())]);
        w.frame(vec![]);
        let change = place(&w, row(0).with("change"));
        w.click(change.center());
        w.frame(vec![]);
        w.frame(vec![Event::Text(" not".into())]);
        w.key(Key::Escape);
        assert_eq!(steps(&w), list("Read it", true, "Save", false));
        assert_eq!(w.plugin.ui.selected, Some(1), "Esc only left the field");

        w.frame(vec![Event::PointerMoved(r.center())]);
        w.frame(vec![]);
        let remove = place(&w, row(0).with("remove"));
        w.click(remove.center());
        assert_eq!(steps(&w), [("Save".to_owned(), false)]);
        let t = w.plugin.store.update(|b| {
            let t = b.get_mut(1).unwrap();
            t.remove_step(&ids[0], false);
            t.clone()
        });
        assert_eq!(on_card(&t), Some((1, 2)));
    }

    #[test]
    fn a_finished_card_only_counts_steps_that_were_left() {
        let mut b = Board::default();
        let t = b.create("x");
        assert_eq!(on_card(t), None);
        t.add_steps(&["a", "b"]).unwrap();
        t.status = Status::Done;
        assert_eq!(on_card(t), Some((0, 2)));
        for id in t.steps().map(|s| s.id.clone()).collect::<Vec<_>>() {
            t.tick_step(&id, true);
        }
        assert_eq!(on_card(t), None);
    }
}
