//! Safe deleting: "Are you sure?" before anything is removed, then a short "Undo"
//! notice. Deleted tasks go to the trash ([`trash`]), where they can be restored for
//! [`TRASH_DAYS`] days.
//!
//! Ctrl+Z also moves cards back, newest move first (T-68). Moving back is an ordinary
//! new change (it syncs like any move), and only happens while the card is still where
//! it was moved to: if someone or something moved it since, it is left alone.

use hubba_core::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, RichText, Stroke,
};
use hubba_core::theme::{self, Palette};
use hubba_core::time::{now_unix, relative};

use crate::model::{deleted_at, tag_key, Status, TRASH_DAYS};
use crate::TasksPlugin;

/// How long the "Undo" notice stays, in seconds.
const TOAST_SECS: f64 = 8.0;

/// How many card moves Ctrl+Z can take back.
const KEEP_MOVES: usize = 30;

/// A card moved from one column to another here, in this window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Move {
    id: u64,
    from: Status,
    to: Status,
}

/// Something that removes data. Asked about first with [`ask`].
#[derive(Clone, Debug, PartialEq)]
pub enum Removal {
    Task(u64),
    Board(String),
    /// (task, picture id)
    Picture(u64, String),
    EmptyTrash,
}

/// How to take a removal back.
#[derive(Clone, Debug)]
enum Undo {
    Task(u64),
    /// The board, and whether it was the one open.
    Board(String, bool),
    Tag {
        tag: String,
        tasks: Vec<u64>,
        color: Option<u32>,
    },
    Picture(u64, String),
}

struct Toast {
    text: String,
    /// `None`: just a notice, no "Undo" button.
    undo: Option<Undo>,
    /// `ctx` time when it goes away.
    until: f64,
}

#[derive(Default)]
pub struct Safety {
    /// The removal waiting for "Are you sure?".
    asking: Option<Removal>,
    /// The "Don't ask again for Done tasks" box in that dialog.
    dont_ask: bool,
    toast: Option<Toast>,
    /// Asked for while drawing; taken up by [`show`].
    pending: Option<Removal>,
    /// The trash is open instead of the board.
    pub trash_open: bool,
    /// Card moves Ctrl+Z can take back, oldest first.
    moves: Vec<Move>,
}

impl Safety {
    /// A card was moved by hand: Ctrl+Z can move it back (T-68).
    pub fn record_move(&mut self, id: u64, from: Status, to: Status) {
        if from == to {
            return;
        }
        self.moves.push(Move { id, from, to });
        if self.moves.len() > KEEP_MOVES {
            self.moves.remove(0);
        }
    }

    /// Ask "Are you sure?" about this (from anywhere while drawing).
    pub fn request(&mut self, r: Removal) {
        self.pending = Some(r);
    }
}

/// Ask before removing; deleting a Done task skips the question if the person said so.
fn ask(plugin: &mut TasksPlugin, ctx: &egui::Context, r: Removal) {
    if let Removal::Task(id) = r {
        let done = plugin
            .board()
            .get(id)
            .is_some_and(|t| t.status == Status::Done);
        if done && plugin.view.get().no_confirm_done {
            run(plugin, ctx, r);
            return;
        }
    }
    plugin.ui.safety.asking = Some(r);
    plugin.ui.safety.dont_ask = false;
}

/// Remove for real and show the "Undo" notice.
fn run(plugin: &mut TasksPlugin, ctx: &egui::Context, r: Removal) {
    let undo = match r {
        Removal::Task(id) => plugin.store.update(|b| b.remove(id)).map(|t| {
            if plugin.ui.selected == Some(id) {
                plugin.ui.selected = None;
            }
            (format!("{} moved to trash", t.key()), Undo::Task(id))
        }),
        Removal::Board(name) => {
            let open = plugin
                .view
                .get()
                .board
                .as_deref()
                .is_some_and(|b| tag_key(b) == tag_key(&name));
            plugin.store.update(|b| b.remove_board(&name)).then(|| {
                if open {
                    plugin.view.update(|v| v.board = None);
                }
                (
                    format!("Board \"{name}\" removed"),
                    Undo::Board(name.clone(), open),
                )
            })
        }
        Removal::Picture(task, pic) => plugin
            .store
            .update(|b| b.get_mut(task).map(|t| t.remove_image(&pic)))
            .unwrap_or(false)
            .then(|| ("Picture removed".to_owned(), Undo::Picture(task, pic))),
        Removal::EmptyTrash => {
            plugin.store.update(|b| b.empty_trash());
            plugin.ui.safety.toast = None;
            None
        }
    };
    if let Some((text, undo)) = undo {
        show_toast(plugin, ctx, text, Some(undo));
    }
}

/// Ctrl+Z with no delete to take back: move the newest moved card back (T-68).
fn undo_move(plugin: &mut TasksPlugin, ctx: &egui::Context) {
    let Some(m) = plugin.ui.safety.moves.pop() else {
        return;
    };
    let mut back = false;
    let mut key = format!("T-{}", m.id);
    plugin.store.update(|b| {
        if let Some(t) = b.get_mut(m.id) {
            key = t.key();
            if t.status == m.to {
                t.status = m.from;
                t.touch();
                back = true;
            }
        }
    });
    let text = if back {
        format!("{key} moved back to {}", m.from.label())
    } else {
        format!("{key} has changed since, so it was left where it is")
    };
    show_toast(plugin, ctx, text, None);
}

/// A tag was removed (Settings asks first); offer to undo it.
pub fn tag_removed(plugin: &mut TasksPlugin, ctx: &egui::Context, tag: &str) {
    let key = tag_key(tag);
    let tasks: Vec<u64> = plugin
        .board()
        .tasks
        .iter()
        .filter(|t| t.tags.iter().any(|x| tag_key(x) == key))
        .map(|t| t.id)
        .collect();
    let color = plugin.board().tag_colors.get(&key).and_then(|c| c.color);
    let n = plugin.delete_tag(tag);
    let text = match n {
        1 => format!("Tag \"{tag}\" removed from 1 task"),
        n => format!("Tag \"{tag}\" removed from {n} tasks"),
    };
    let undo = Undo::Tag {
        tag: tag.to_owned(),
        tasks,
        color,
    };
    show_toast(plugin, ctx, text, Some(undo));
}

fn show_toast(plugin: &mut TasksPlugin, ctx: &egui::Context, text: String, undo: Option<Undo>) {
    let until = ctx.input(|i| i.time) + TOAST_SECS;
    plugin.ui.safety.toast = Some(Toast { text, undo, until });
}

fn undo(plugin: &mut TasksPlugin, u: Undo) {
    match u {
        Undo::Task(id) => {
            plugin.store.update(|b| b.restore(id).map(|_| ()));
        }
        Undo::Board(name, open) => {
            plugin.store.update(|b| b.restore_board(&name));
            if open {
                plugin.view.update(|v| v.board = Some(name));
            }
        }
        Undo::Tag { tag, tasks, color } => {
            plugin.store.update(|b| b.restore_tag(&tag, &tasks, color));
        }
        Undo::Picture(task, pic) => {
            plugin
                .store
                .update(|b| b.get_mut(task).map(|t| t.restore_image(&pic)));
        }
    }
}

/// The "Are you sure?" dialog and the "Undo" notice. Draw once per frame, last.
pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    if let Some(r) = plugin.ui.safety.pending.take() {
        ask(plugin, ui.ctx(), r);
    }
    dialog(plugin, ui, p);
    toast(plugin, ui, p);
    // Ctrl+Z that the "Undo" notice didn't take: move the last moved card back.
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    if !typing
        && plugin.ui.safety.asking.is_none()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Z))
    {
        undo_move(plugin, ui.ctx());
    }
}

fn dialog(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(r) = plugin.ui.safety.asking.clone() else {
        return;
    };
    let (title, body, button, done) = match &r {
        Removal::Task(id) => match plugin.board().get(*id) {
            Some(t) => (
                format!("Delete {} \"{}\"?", t.key(), t.title),
                format!("It goes to the trash. You can restore it for {TRASH_DAYS} days."),
                "Delete",
                t.status == Status::Done,
            ),
            None => {
                plugin.ui.safety.asking = None;
                return;
            }
        },
        Removal::Board(name) => (
            format!("Remove board \"{name}\"?"),
            format!("The tasks stay. They keep the \"{name}\" tag."),
            "Remove",
            false,
        ),
        Removal::Picture(..) => (
            "Remove this picture?".to_owned(),
            "You can undo it right after.".to_owned(),
            "Remove",
            false,
        ),
        Removal::EmptyTrash => {
            let n = plugin.board().trash(now_unix()).len();
            (
                "Empty the trash?".to_owned(),
                match n {
                    1 => "The task in it can't be restored after this.".to_owned(),
                    n => format!("The {n} tasks in it can't be restored after this."),
                },
                "Empty trash",
                false,
            )
        }
    };
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("hubba-tasks-are-you-sure"))
        .frame(
            Frame::new()
                .fill(p.panel)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(18)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new(title).size(15.0).strong().color(p.text));
            ui.add_space(4.0);
            ui.label(RichText::new(body).size(12.5).color(p.muted));
            ui.add_space(10.0);
            if done {
                ui.checkbox(
                    &mut plugin.ui.safety.dont_ask,
                    RichText::new("Don't ask again for Done tasks").size(12.5),
                );
                ui.add_space(8.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let yes = egui::Button::new(RichText::new(button).color(Color32::WHITE))
                    .fill(p.warning)
                    .corner_radius(CornerRadius::same(8));
                if ui.add(yes).clicked() {
                    answer = Some(true);
                }
                if ui
                    .add(egui::Button::new("Cancel").corner_radius(CornerRadius::same(8)))
                    .clicked()
                {
                    answer = Some(false);
                }
            });
        });
    if modal.should_close() {
        answer.get_or_insert(false);
    }
    match answer {
        Some(true) => {
            if done && plugin.ui.safety.dont_ask {
                plugin.view.update(|v| v.no_confirm_done = true);
            }
            plugin.ui.safety.asking = None;
            run(plugin, ui.ctx(), r);
        }
        Some(false) => plugin.ui.safety.asking = None,
        None => {}
    }
}

fn toast(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let now = ui.input(|i| i.time);
    let Some(t) = &plugin.ui.safety.toast else {
        return;
    };
    if now >= t.until {
        plugin.ui.safety.toast = None;
        return;
    }
    let left = ((t.until - now) / TOAST_SECS) as f32;
    let mut take_back = false;
    let mut close = false;
    // Ctrl+Z while the notice is up (and no text field is being edited).
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    if t.undo.is_some()
        && !typing
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Z))
    {
        take_back = true;
    }
    egui::Area::new(egui::Id::unique("hubba-tasks-undo-toast"))
        .anchor(Align2::CENTER_BOTTOM, [0.0, -20.0])
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            let f = Frame::new()
                .fill(p.panel)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(14, 9))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&t.text).color(p.text));
                        ui.add_space(10.0);
                        if t.undo.is_some() {
                            let u = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Undo").strong().color(p.accent),
                                    )
                                    .frame_when_inactive(false),
                                )
                                .on_hover_text("Ctrl+Z")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if u.clicked() {
                                take_back = true;
                            }
                        }
                        if theme::text_button(ui, "✕", 11.0, theme::Tone::Remove)
                            .on_hover_text("Close")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            // Time left, as a thin line along the bottom.
            let r = f.response.rect;
            let line = egui::Rect::from_min_max(
                egui::pos2(r.left() + 6.0, r.bottom() - 3.0),
                egui::pos2(r.left() + 6.0 + (r.width() - 12.0) * left, r.bottom() - 1.0),
            );
            ui.painter()
                .rect_filled(line, CornerRadius::same(1), p.accent.gamma_multiply(0.8));
        });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(50));
    if take_back {
        if let Some(u) = plugin.ui.safety.toast.take().and_then(|t| t.undo) {
            undo(plugin, u);
        }
    } else if close {
        plugin.ui.safety.toast = None;
    }
}

/// The trash: deleted tasks from the last [`TRASH_DAYS`] days, newest first.
pub fn trash(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let now = now_unix();
    let list: Vec<(u64, String, String, i64)> = plugin
        .board()
        .trash(now)
        .into_iter()
        .map(|t| (t.id, t.key(), t.title.clone(), deleted_at(t)))
        .collect();
    ui.label(
        RichText::new(format!(
            "Deleted tasks stay here for {TRASH_DAYS} days, then they are removed for good."
        ))
        .size(12.5)
        .color(p.muted),
    );
    ui.add_space(10.0);
    if list.is_empty() {
        ui.label(RichText::new("The trash is empty.").color(p.muted));
        return;
    }
    let mut restore = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (id, key, title, at) in &list {
            Frame::new()
                .fill(p.column)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(key).monospace().size(11.0).color(p.muted));
                        ui.label(RichText::new(title).color(p.text));
                        ui.label(RichText::new(relative(*at)).size(12.0).color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Restore").color(p.accent))
                                        .frame_when_inactive(false),
                                )
                                .on_hover_text("Put it back where it was")
                                .clicked()
                            {
                                restore = Some(*id);
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
    });
    if let Some(id) = restore {
        plugin.store.update(|b| b.restore(id).map(|_| ()));
    }
}

/// "Empty trash" in the header while the trash is open.
pub fn empty_button(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let empty = plugin.board().trash(now_unix()).is_empty();
    let b =
        egui::Button::new(RichText::new("Empty trash").color(if empty { p.muted } else { p.text }))
            .corner_radius(CornerRadius::same(8));
    if ui.add_enabled(!empty, b).clicked() {
        plugin.ui.safety.request(Removal::EmptyTrash);
    }
}

/// The dim red "Trash" row at the bottom of the board picker.
pub fn trash_row(ui: &mut egui::Ui, p: &Palette, n: usize, on: bool) -> egui::Response {
    let red = theme::hex(0xe5484d);
    let dim = red.gamma_multiply(0.55);
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let c = if hovered || on { red } else { dim };
    let mut text = RichText::new("🗑 Trash").size(12.5).color(c);
    if on {
        text = text.strong();
    }
    let right = RichText::new(if n == 0 { String::new() } else { n.to_string() })
        .size(12.0)
        .color(if hovered { p.muted } else { dim });
    ui.add(
        egui::Button::selectable(on, text)
            .right_text(right)
            .frame_when_inactive(false),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubba_core::PluginContext;

    #[test]
    fn ctrl_z_moves_cards_back_but_never_over_a_newer_change() {
        let dir = std::env::temp_dir().join(format!("hubba-undo-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        let ctx = egui::Context::default();
        let status = |p: &TasksPlugin, id| p.board().get(id).unwrap().status;
        let mv = |p: &mut TasksPlugin, id, to| {
            let from = status(p, id);
            p.store.update(|b| b.get_mut(id).map(|t| t.status = to));
            p.ui.safety.record_move(id, from, to);
        };
        use hubba_core::Plugin;
        for title in ["A", "B"] {
            p.call_tool("create_task", serde_json::json!({ "title": title }))
                .unwrap();
        }
        mv(&mut p, 1, Status::InProgress);
        mv(&mut p, 1, Status::Done);
        mv(&mut p, 2, Status::Done);
        // Newest first.
        undo_move(&mut p, &ctx);
        assert_eq!(status(&p, 2), Status::Todo);
        undo_move(&mut p, &ctx);
        assert_eq!(status(&p, 1), Status::InProgress);
        // Moved by someone else (an agent, another device) since: left alone.
        p.store
            .update(|b| b.get_mut(1).map(|t| t.status = Status::Done));
        undo_move(&mut p, &ctx);
        assert_eq!(status(&p, 1), Status::Done);
        // Nothing left to take back.
        undo_move(&mut p, &ctx);
        assert_eq!(status(&p, 1), Status::Done);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
