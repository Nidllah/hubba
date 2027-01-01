//! Safe deleting: a short "Undo" notice after anything is removed. Deleted tasks go to
//! the trash ([`trash`]), where they can be restored for [`TRASH_DAYS`] days, so they are
//! deleted without a question. The rest asks "Are you sure?" first.
//!
//! Ctrl+Z also moves cards back, newest move first (T-68). Moving back is an ordinary
//! new change (it syncs like any move), and only happens while the card is still where
//! it was moved to: if someone or something moved it since, it is left alone.

use std::collections::HashMap;

use hubba_core::egui::{self, Align2, CornerRadius, Frame, Key, Margin, RichText, Stroke};
use hubba_core::shortcuts::{self, Shortcut};
use hubba_core::theme::{self, FilledButton, Palette, ThemedText};
use hubba_core::time::{now_unix, relative};

use crate::model::{deleted_at, tag_key, Note, Priority, Status, Task, TRASH_DAYS};
use crate::TasksPlugin;

pub const UNDO: Shortcut = Shortcut {
    id: "tasks.undo",
    name: "Tasks: undo the last card change or delete",
    defaults: &["Ctrl+Z"],
    while_typing: false,
};

/// How long the "Undo" notice stays, in seconds.
const TOAST_SECS: f64 = 8.0;

/// How many card changes Ctrl+Z can take back.
const KEEP_MOVES: usize = 30;

/// A card changed by hand on the board, in this window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Move {
    id: u64,
    change: Change,
}

/// What it was, and what it was changed to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Column(Status, Status),
    Priority(Priority, Priority),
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
        /// The board it was taken off, and whether the board had it in its own list
        /// (T-143).
        board: (String, bool),
    },
    Picture(u64, String),
    /// Tasks put in the archive (T-159).
    Archive(Vec<u64>),
    /// A task moved to another board, and the board and key it had (T-184).
    Moved(u64, String, String),
    /// A board taken back to an older version (T-178).
    Restore(Box<crate::restore::Before>),
    /// An unfinished note, added when its task was left (T-172).
    Note(u64, Note),
    /// "Answered" pressed on a question from an AI (T-241).
    Answered(u64),
    /// A card moved or given another priority from the search bar (T-201).
    Card(Move),
    /// A step removed from a task (T-199).
    Step(u64, String),
    /// An AI note removed from a task (T-232).
    AiNote(u64, String),
    /// Esc put a task's old description (the first text) back instead of the second
    /// (T-259).
    Description(u64, String, String),
    /// "Keep this" or "Keep both" for a task changed on two devices (T-258).
    Settled(Box<crate::sync::Settled>),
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
    /// What was typed in "Type the board's name to confirm" (T-142).
    typed: String,
    toast: Option<Toast>,
    /// Asked for while drawing; taken up by [`show`].
    pending: Option<Removal>,
    /// The trash is open instead of the board.
    pub trash_open: bool,
    /// Card changes Ctrl+Z can take back, oldest first.
    moves: Vec<Move>,
}

impl Safety {
    /// Tasks got new numbers, old to new (see `UiState::renumbered`).
    pub(crate) fn renumbered(&mut self, moved: &HashMap<u64, u64>) {
        let to_new = |id: &mut u64| *id = moved.get(id).copied().unwrap_or(*id);
        self.moves.iter_mut().for_each(|m| to_new(&mut m.id));
        for r in [&mut self.asking, &mut self.pending] {
            match r {
                Some(Removal::Task(id) | Removal::Picture(id, _)) => to_new(id),
                Some(Removal::Board(_) | Removal::EmptyTrash) | None => {}
            }
        }
        match self.toast.as_mut().and_then(|t| t.undo.as_mut()) {
            Some(
                Undo::Task(id)
                | Undo::Picture(id, _)
                | Undo::Moved(id, ..)
                | Undo::Note(id, _)
                | Undo::Answered(id)
                | Undo::Step(id, _)
                | Undo::AiNote(id, _)
                | Undo::Description(id, ..),
            ) => to_new(id),
            Some(Undo::Tag { tasks: ids, .. } | Undo::Archive(ids)) => {
                ids.iter_mut().for_each(to_new);
            }
            Some(Undo::Card(m)) => to_new(&mut m.id),
            Some(Undo::Restore(before)) => before.renumbered(moved),
            Some(Undo::Settled(s)) => {
                to_new(&mut s.id);
                s.copy.iter_mut().for_each(to_new);
            }
            Some(Undo::Board(..)) | None => {}
        }
    }

    /// A card was moved by hand: Ctrl+Z can move it back (T-68).
    pub fn record_move(&mut self, id: u64, from: Status, to: Status) {
        if from != to {
            self.record(id, Change::Column(from, to));
        }
    }

    /// The same for its priority, from its right-click menu (T-198).
    pub fn record_priority(&mut self, id: u64, from: Priority, to: Priority) {
        self.record(id, Change::Priority(from, to));
    }

    fn record(&mut self, id: u64, change: Change) {
        self.moves.push(Move { id, change });
        if self.moves.len() > KEEP_MOVES {
            self.moves.remove(0);
        }
    }

    /// Ask "Are you sure?" about this (from anywhere while drawing).
    pub fn request(&mut self, r: Removal) {
        self.pending = Some(r);
    }
}

/// Ask before removing. A task goes straight to the trash: it can be undone, and restored
/// from there for [`TRASH_DAYS`] days (T-172).
fn ask(plugin: &mut TasksPlugin, ctx: &egui::Context, r: Removal) {
    if matches!(r, Removal::Task(_)) {
        run(plugin, ctx, r);
        return;
    }
    plugin.ui.safety.asking = Some(r);
    plugin.ui.safety.typed.clear();
}

/// Remove for real and show the "Undo" notice.
fn run(plugin: &mut TasksPlugin, ctx: &egui::Context, r: Removal) {
    // An unfinished note goes along to the trash, without a notice of its own. One in
    // another task that is open stays where it is.
    let goes_along = |id: &u64| match &r {
        Removal::Task(gone) => gone == id,
        Removal::Board(name) => {
            let b = plugin.board();
            b.get(*id).is_some_and(|t| b.on_board(t, &tag_key(name)))
        }
        _ => false,
    };
    if let Some(open) = plugin.ui.selected.filter(goes_along) {
        crate::ui::add_note_drafts(plugin, &[open]);
    }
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
            match plugin.store.update(|b| b.delete_board(&name)) {
                Ok(n) => {
                    if open {
                        plugin.view.update(|v| v.board = None);
                    }
                    plugin.ui.selected = None;
                    Some((
                        format!("Board \"{name}\" and {} moved to trash", tasks_word(n)),
                        Undo::Board(name.clone(), open),
                    ))
                }
                Err(e) => {
                    show_toast(plugin, ctx, e, None);
                    None
                }
            }
        }
        Removal::Picture(task, pic) => plugin
            .store
            .update(|b| b.get_mut(task).map(|t| t.remove_image(&pic)))
            .unwrap_or(false)
            .then(|| ("Picture removed".to_owned(), Undo::Picture(task, pic))),
        Removal::EmptyTrash => {
            plugin.store.update(super::model::Board::empty_trash);
            plugin.ui.safety.toast = None;
            None
        }
    };
    if let Some((text, undo)) = undo {
        show_toast(plugin, ctx, text, Some(undo));
    }
}

/// Put tasks in the archive, with "Undo" (T-159). No question first: nothing is
/// deleted.
pub fn archive(plugin: &mut TasksPlugin, ctx: &egui::Context, ids: Vec<u64>) {
    let text = match ids.as_slice() {
        [] => return,
        [id] => {
            let name = |t: &Task| {
                let title = crate::finished::few_words(&t.title, 24);
                format!("{} “{title}”", t.key())
            };
            let name = plugin.board().get(*id).map_or_default(name);
            format!("{name} archived")
        }
        _ => format!("{} archived", tasks_word(ids.len())),
    };
    plugin.store.update(|b| b.set_archived(&ids, true));
    show_toast(plugin, ctx, text, Some(Undo::Archive(ids)));
}

/// Ctrl+Z with no delete to take back: undo the newest card change (T-68).
fn undo_move(plugin: &mut TasksPlugin, ctx: &egui::Context) {
    if let Some(m) = plugin.ui.safety.moves.pop() {
        change_back(plugin, ctx, m);
    }
}

fn change_back(plugin: &mut TasksPlugin, ctx: &egui::Context, m: Move) {
    let mut back = false;
    let mut key = format!("T-{}", m.id);
    plugin.store.update(|b| {
        if let Some(t) = b.get_mut(m.id) {
            key = t.key();
            back = match m.change {
                Change::Column(from, to) if t.status == to => {
                    t.set_status(from);
                    true
                }
                Change::Priority(from, to) if t.priority == to => {
                    t.priority = from;
                    true
                }
                _ => false,
            };
            if back {
                t.touch();
            }
        }
    });
    let text = if back {
        match m.change {
            Change::Column(from, _) => format!("{key} moved back to {}", from.label()),
            Change::Priority(from, _) => format!("{key} is back to {} priority", from.label()),
        }
    } else {
        format!("{key} has changed since, so it was left where it is")
    };
    show_toast(plugin, ctx, text, None);
}

/// The newest card change was made from the search bar: say so, with "Undo" (T-201).
pub fn card_changed(plugin: &mut TasksPlugin, ctx: &egui::Context) {
    let Some(m) = plugin.ui.safety.moves.last().copied() else {
        return;
    };
    let key = plugin.board().get(m.id).map_or_default(Task::key);
    let text = match m.change {
        Change::Column(_, to) => format!("{key} moved to {}", to.label()),
        Change::Priority(_, to) => format!("{key} set to {} priority", to.label()),
    };
    show_toast(plugin, ctx, text, Some(Undo::Card(m)));
}

/// A tag was taken off one board (Board settings); offer to undo it.
pub fn board_tag_removed(plugin: &mut TasksPlugin, ctx: &egui::Context, board: &str, tag: &str) {
    let key = tag_key(tag);
    let b = plugin.board();
    let bk = tag_key(board);
    let tasks: Vec<u64> = b
        .tasks
        .iter()
        .filter(|t| b.on_board(t, &bk) && t.tags.iter().any(|x| tag_key(x) == key))
        .map(|t| t.id)
        .collect();
    let listed = b
        .boards
        .get(&bk)
        .is_some_and(|d| d.tags.iter().any(|x| tag_key(x) == key));
    let n = plugin.delete_board_tag(board, tag);
    let text = match n {
        0 => format!("Tag \"{tag}\" taken off \"{board}\""),
        1 => format!("Tag \"{tag}\" removed from 1 task"),
        n => format!("Tag \"{tag}\" removed from {n} tasks"),
    };
    let undo = Undo::Tag {
        tag: tag.to_owned(),
        tasks,
        color: None,
        board: (board.to_owned(), listed),
    };
    show_toast(plugin, ctx, text, Some(undo));
}

/// A note was added because its task was left: say so, with "Undo" (T-172).
pub fn note_added(plugin: &mut TasksPlugin, ctx: &egui::Context, id: u64, note: Note) {
    show_toast(plugin, ctx, "Note added".into(), Some(Undo::Note(id, note)));
}

/// The person has answered what an AI asked on a task (T-241).
pub fn answered(plugin: &mut TasksPlugin, ctx: &egui::Context, id: u64) {
    if plugin.store.update(|b| b.answered(id)).is_some() {
        let text = "Marked as answered".to_owned();
        show_toast(plugin, ctx, text, Some(Undo::Answered(id)));
    }
}

/// A step was removed from a task: say so, with "Undo" (T-199).
pub fn step_removed(plugin: &mut TasksPlugin, ctx: &egui::Context, id: u64, step: String) {
    show_toast(
        plugin,
        ctx,
        "Step removed".into(),
        Some(Undo::Step(id, step)),
    );
}

/// An AI note was removed from a task: say so, with "Undo" (T-232).
pub fn ai_note_removed(plugin: &mut TasksPlugin, ctx: &egui::Context, id: u64, note: String) {
    show_toast(
        plugin,
        ctx,
        "AI note removed".into(),
        Some(Undo::AiNote(id, note)),
    );
}

/// Esc put the old description back: say so, with "Undo" for a long new one (T-259).
pub fn description_back(
    plugin: &mut TasksPlugin,
    ctx: &egui::Context,
    id: u64,
    old: String,
    new: String,
) {
    let undo = Undo::Description(id, old, new);
    show_toast(plugin, ctx, "Old text is back".into(), Some(undo));
}

/// A board was taken back to an older version: say so, with "Undo" (T-178).
pub fn restored(
    plugin: &mut TasksPlugin,
    ctx: &egui::Context,
    text: String,
    before: crate::restore::Before,
) {
    show_toast(plugin, ctx, text, Some(Undo::Restore(Box::new(before))));
}

/// Move a task to another board, with "Undo" (T-184). Its panel closes: the card isn't
/// on this board any more.
pub fn move_to_board(plugin: &mut TasksPlugin, ctx: &egui::Context, id: u64, board: &str) {
    let b = plugin.board();
    let Some(t) = b.get(id) else { return };
    let before = t.key();
    let from = b.boards_of(t).next().cloned();
    let Ok(key) = plugin.store.update(|b| b.move_to_board(id, board)) else {
        return;
    };
    if plugin.ui.selected == Some(id) {
        plugin.ui.selected = None;
    }
    let text = format!("{before} moved to “{board}”, now {key}");
    show_toast(plugin, ctx, text, from.map(|b| Undo::Moved(id, b, before)));
}

/// The person picked a version of a task that was changed on two devices: say what became
/// of it, with "Undo" (T-258).
pub fn settle(plugin: &mut TasksPlugin, ctx: &egui::Context, id: u64, keep: crate::sync::Keep) {
    let by = plugin.device_name();
    let done = plugin
        .store
        .update(|b| crate::sync::settle(b, id, keep, &by));
    match done {
        Ok((text, settled)) => {
            show_toast(plugin, ctx, text, Some(Undo::Settled(Box::new(settled))));
        }
        Err(e) => eprintln!("hubba: {e}"),
    }
}

/// A short notice with nothing to undo.
pub fn notice(plugin: &mut TasksPlugin, ctx: &egui::Context, text: impl Into<String>) {
    show_toast(plugin, ctx, text.into(), None);
}

fn show_toast(plugin: &mut TasksPlugin, ctx: &egui::Context, text: String, undo: Option<Undo>) {
    let until = ctx.input(|i| i.time) + TOAST_SECS;
    plugin.ui.safety.toast = Some(Toast { text, undo, until });
}

fn undo(plugin: &mut TasksPlugin, ctx: &egui::Context, u: Undo) {
    match u {
        Undo::Card(m) => {
            // Not a second time with Ctrl+Z.
            let moves = &mut plugin.ui.safety.moves;
            if let Some(at) = moves.iter().rposition(|x| *x == m) {
                moves.remove(at);
            }
            change_back(plugin, ctx, m);
        }
        Undo::Task(id) => {
            plugin.store.update(|b| b.restore(id).map(|_| ()));
        }
        Undo::Board(name, open) => {
            if let Ok((name, _)) = plugin.store.update(|b| b.restore_deleted_board(&name)) {
                if open {
                    plugin.view.update(|v| v.board = Some(name));
                }
            }
        }
        Undo::Tag {
            tag,
            tasks,
            color,
            board,
        } => {
            plugin.store.update(|b| {
                b.restore_tag(&tag, &tasks, color);
                if let (board, true) = &board {
                    let _ = b.add_board_tag(board, &tag);
                }
            });
        }
        Undo::Note(id, note) => {
            if plugin.store.update(|b| b.take_back_note(id, &note)) {
                crate::ui::reopen_with_note(plugin, id, &note.text);
            }
        }
        Undo::Answered(id) => {
            plugin.store.update(|b| b.not_answered(id));
        }
        Undo::Step(id, step) => {
            plugin
                .store
                .update(|b| b.get_mut(id).map(|t| t.remove_step(&step, false)));
        }
        Undo::AiNote(id, note) => {
            plugin
                .store
                .update(|b| b.get_mut(id).map(|t| t.remove_ai_note(&note, false)));
        }
        Undo::Description(id, old, new) => {
            // Letters typed there since then count as a change too.
            crate::ui::save_typed(plugin);
            let done = plugin.store.update(|b| {
                let t = b.get_mut(id).filter(|t| t.description == old)?;
                t.description = new;
                t.touch();
                Some(())
            });
            if done.is_none() {
                notice(
                    plugin,
                    ctx,
                    "The text has changed since, so it was left as it is",
                );
            }
        }
        Undo::Settled(s) => {
            plugin.store.update(|b| crate::sync::undo_resolve(b, &s));
            plugin.ui.external_change = true;
            // To pick again.
            plugin.ui.conflict = Some(s.id);
        }
        Undo::Restore(before) => {
            plugin.store.update(|b| crate::restore::undo(b, &before));
            plugin.ui.external_change = true;
        }
        Undo::Moved(id, board, key) => {
            let _ = plugin
                .store
                .update(|b| b.undo_move_to_board(id, &board, &key));
        }
        Undo::Archive(ids) => plugin.store.update(|b| b.set_archived(&ids, false)),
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
    // Ctrl+Z that the "Undo" notice didn't take: undo the last card change.
    if plugin.ui.safety.asking.is_none() && shortcuts::pressed(ui.ctx(), &UNDO) {
        undo_move(plugin, ui.ctx());
    }
}

fn dialog(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(r) = plugin.ui.safety.asking.clone() else {
        return;
    };
    let (title, body, button) = match &r {
        // Never asked about (see [`ask`]).
        Removal::Task(_) => return,
        Removal::Board(name) => {
            board_dialog(plugin, ui, p, name.clone());
            return;
        }
        Removal::Picture(..) => (
            "Remove this picture?".to_owned(),
            "You can undo it right after.".to_owned(),
            "Remove",
        ),
        Removal::EmptyTrash => {
            let n = plugin.board().trash_len(now_unix());
            (
                "Empty the trash?".to_owned(),
                match n {
                    1 => "The task in it can't be restored after this.".to_owned(),
                    n => format!("The {n} tasks in it can't be restored after this."),
                },
                "Empty trash",
            )
        }
    };
    let mut answer = None;
    let modal = theme::Dialog::new("hubba-tasks-are-you-sure", 340.0).show(ui.ctx(), |ui| {
        ui.label(
            RichText::new(title)
                .size(p.size.group)
                .title(p)
                .color(p.text),
        );
        ui.add_space(4.0);
        ui.label(RichText::new(body).size(p.size.note).color(p.muted));
        ui.add_space(10.0);
        theme::answers(ui, |ui| {
            let yes = egui::Button::new(RichText::new(button).color(p.on_fill))
                .filled(p, p.danger)
                .corner_radius(p.corner.button);
            if ui.add(yes).clicked() {
                answer = Some(true);
            }
            if ui
                .add(egui::Button::new("Cancel").corner_radius(p.corner.button))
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
            plugin.ui.safety.asking = None;
            run(plugin, ui.ctx(), r);
        }
        Some(false) => plugin.ui.safety.asking = None,
        None => {}
    }
}

/// "1 task", "23 tasks".
fn tasks_word(n: usize) -> String {
    if n == 1 {
        "1 task".to_owned()
    } else {
        format!("{n} tasks")
    }
}

/// What deleting a board takes with it, for its warning: "5 To do · 2 In progress ·
/// 16 Done · 41 notes · 6 pictures". Empty parts are left out.
fn board_contents(plugin: &TasksPlugin, name: &str) -> (usize, String) {
    let b = plugin.board();
    let tasks: Vec<&crate::model::Task> = b
        .tasks
        .iter()
        .filter(|t| {
            let mut on = t.tags.iter().filter(|x| b.is_board(x));
            on.clone().any(|x| tag_key(x) == tag_key(name))
                && on.all(|x| tag_key(x) == tag_key(name))
        })
        .collect();
    let mut parts: Vec<String> = Status::ALL
        .iter()
        .map(|s| (s, tasks.iter().filter(|t| t.status == *s).count()))
        .filter(|(_, n)| *n > 0)
        .map(|(s, n)| format!("{n} {}", s.label()))
        .collect();
    let notes: usize = tasks.iter().map(|t| t.notes.len()).sum();
    let pics: usize = tasks.iter().map(|t| t.images().count()).sum();
    match notes {
        0 => {}
        1 => parts.push("1 note".into()),
        n => parts.push(format!("{n} notes")),
    }
    match pics {
        0 => {}
        1 => parts.push("1 picture".into()),
        n => parts.push(format!("{n} pictures")),
    }
    (tasks.len(), parts.join(" · "))
}

/// Deleting a board (T-142): a red warning that says what goes with it, and the
/// board's name must be typed before the button works. No "don't ask again".
fn board_dialog(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette, name: String) {
    let (n, parts) = board_contents(plugin, &name);
    let red = p.danger;
    let mut answer = None;
    let modal = theme::Dialog::new("hubba-tasks-delete-board", 420.0)
        .danger()
        .show(ui.ctx(), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("⚠").size(p.size.page).color(red));
                ui.label(
                    RichText::new(format!("Delete the board \"{name}\"?"))
                        .size(p.size.question)
                        .title(p)
                        .color(p.text),
                );
            });
            ui.add_space(6.0);
            if n == 0 {
                ui.label(RichText::new("The board is empty.").color(p.text));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new("This deletes the board ").color(p.text));
                    ui.label(
                        RichText::new(if n == 1 {
                            "and its task".to_owned()
                        } else {
                            format!("and all {n} of its tasks")
                        })
                        .bold(p)
                        .color(red),
                    );
                    ui.label(RichText::new(":").color(p.text));
                });
                ui.label(RichText::new(parts).size(p.size.note).color(p.muted));
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Everything goes to the trash. Restore it there within {TRASH_DAYS} days."
                ))
                .size(p.size.note)
                .color(p.muted),
            );
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Type ").color(p.text));
                ui.label(RichText::new(&name).bold(p).color(p.text));
                ui.label(RichText::new(" to confirm:").color(p.text));
            });
            let e = ui.add(
                egui::TextEdit::singleline(&mut plugin.ui.safety.typed)
                    .background_color(p.column)
                    .desired_width(f32::INFINITY)
                    .margin(egui::vec2(8.0, 5.0)),
            );
            if !e.has_focus() && !e.lost_focus() && plugin.ui.safety.typed.is_empty() {
                e.request_focus();
            }
            let ok = plugin.ui.safety.typed.trim() == name.trim();
            if ok && e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                answer = Some(true);
            }
            ui.add_space(14.0);
            theme::answers(ui, |ui| {
                let label = if n == 0 {
                    "Delete board".to_owned()
                } else {
                    format!("Delete board and {}", tasks_word(n))
                };
                let yes = egui::Button::new(RichText::new(label).color(if ok {
                    p.on_fill
                } else {
                    p.muted
                }))
                .fill(if ok { red } else { red.gamma_multiply(0.25) })
                .corner_radius(p.corner.button);
                if ui
                    .add_enabled(ok, yes)
                    .on_disabled_hover_text("Type the board's name first")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    answer = Some(true);
                }
                if ui
                    .add(egui::Button::new("Cancel").corner_radius(p.corner.button))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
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
            plugin.ui.safety.asking = None;
            plugin.ui.safety.typed.clear();
            run(plugin, ui.ctx(), Removal::Board(name));
        }
        Some(false) => {
            plugin.ui.safety.asking = None;
            plugin.ui.safety.typed.clear();
        }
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
    if t.undo.is_some() && shortcuts::pressed(ui.ctx(), &UNDO) {
        take_back = true;
    }
    egui::Area::new(egui::Id::unique("hubba-tasks-undo-toast"))
        .anchor(Align2::CENTER_BOTTOM, [0.0, -20.0])
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            let f = Frame::new()
                .fill(p.panel)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(p.corner.card)
                .inner_margin(Margin::symmetric(14, 9))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: p.shadow,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&t.text).color(p.text));
                        ui.add_space(10.0);
                        if t.undo.is_some() {
                            let u = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Undo").bold(p).color(p.accent),
                                    )
                                    .frame_when_inactive(false),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let u = match shortcuts::hint(ui.ctx(), &UNDO) {
                                Some(keys) => u.on_hover_text(keys),
                                None => u,
                            };
                            if u.clicked() {
                                take_back = true;
                            }
                        }
                        if theme::text_button(ui, "✕", p.size.label, theme::Tone::Remove)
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
            undo(plugin, ui.ctx(), u);
        }
    } else if close {
        plugin.ui.safety.toast = None;
    }
}

/// A row in the trash: what it is, when it was deleted and "Restore".
fn trash_item(
    ui: &mut egui::Ui,
    p: &Palette,
    add: impl FnOnce(&mut egui::Ui),
    at: i64,
    restore: &str,
    hint: &str,
) -> bool {
    let mut clicked = false;
    let frame = Frame::new()
        .fill(p.column)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(p.corner.button)
        .inner_margin(Margin::symmetric(12, 8));
    theme::pane(ui, p, frame, |ui| {
        ui.set_width(ui.available_width());
        // The button and the time have their place, however long the title is.
        egui::Sides::new()
            .shrink_left()
            .truncate()
            .show(ui, add, |ui| {
                clicked = theme::text_button(ui, restore, p.size.body, theme::Tone::Link)
                    .on_hover_text(hint)
                    .clicked();
                ui.label(
                    RichText::new(relative(at))
                        .size(p.size.small)
                        .color(p.muted),
                );
            });
    });
    ui.add_space(6.0);
    clicked
}

/// The trash: deleted boards (with their tasks) and deleted tasks from the last
/// [`TRASH_DAYS`] days, newest first.
pub fn trash(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let now = now_unix();
    let boards: Vec<(String, Vec<String>, i64)> = plugin
        .board()
        .deleted_boards(now)
        .into_iter()
        .map(|b| {
            let titles = b
                .tasks
                .iter()
                .map(|t| format!("{}  {}", t.key(), t.title))
                .collect();
            (b.name.to_owned(), titles, b.at)
        })
        .collect();
    let list: Vec<(u64, String, String, i64)> = plugin
        .board()
        .trash(now)
        .into_iter()
        .map(|t| (t.id, t.key(), t.title.clone(), deleted_at(t)))
        .collect();
    ui.label(
        RichText::new(format!(
            "Deleted tasks and boards stay here for {TRASH_DAYS} days, then they are removed for good."
        ))
        .size(p.size.note)
        .color(p.muted),
    );
    ui.add_space(10.0);
    if list.is_empty() && boards.is_empty() {
        ui.label(RichText::new("The trash is empty.").color(p.muted));
        return;
    }
    let mut restore = None;
    let mut restore_board = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (name, titles, at) in &boards {
            let shown = titles
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let more = titles.len().saturating_sub(12);
            let hover = if more > 0 {
                format!("{shown}\n… and {more} more")
            } else {
                shown
            };
            let add = |ui: &mut egui::Ui| {
                ui.label(RichText::new("Board").size(p.size.label).color(p.muted));
                ui.label(RichText::new(name).bold(p).color(p.text));
                let r = ui.label(
                    RichText::new(format!("with {}", tasks_word(titles.len()))).color(p.muted),
                );
                if !titles.is_empty() {
                    r.on_hover_text(hover);
                }
            };
            if trash_item(
                ui,
                p,
                add,
                *at,
                "Restore board",
                "Bring the board back with all its tasks",
            ) {
                restore_board = Some(name.clone());
            }
        }
        for (id, key, title, at) in &list {
            let add = |ui: &mut egui::Ui| {
                ui.label(
                    RichText::new(key)
                        .number(p)
                        .size(p.size.label)
                        .color(p.muted),
                );
                ui.label(RichText::new(title).color(p.text));
            };
            if trash_item(ui, p, add, *at, "Restore", "Put it back where it was") {
                restore = Some(*id);
            }
        }
    });
    if let Some(id) = restore {
        plugin.store.update(|b| b.restore(id).map(|_| ()));
        if let Some(text) = where_it_is(plugin.board(), id) {
            notice(plugin, ui.ctx(), text);
        }
    }
    if let Some(name) = restore_board {
        let done = plugin.store.update(|b| b.restore_deleted_board(&name));
        let text = match done {
            Ok((name, n)) => format!("Board “{name}” is back with {}", tasks_word(n)),
            Err(e) => e,
        };
        notice(plugin, ui.ctx(), text);
    }
}

/// "LARD-12 is back on Study, in Done": the row it had in the trash is gone.
fn where_it_is(b: &crate::model::Board, id: u64) -> Option<String> {
    let t = b.get(id)?;
    let place = if t.is_archived() {
        "the archive"
    } else {
        t.status.label()
    };
    Some(match b.boards_of(t).next() {
        Some(board) => format!("{} is back on {board}, in {place}", t.key()),
        None => format!("{} is back, in {place}", t.key()),
    })
}

/// "Empty trash" in the header while the trash is open.
pub fn empty_button(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let empty = plugin.board().trash_len(now_unix()) == 0;
    let b =
        egui::Button::new(RichText::new("Empty trash").color(if empty { p.muted } else { p.text }))
            .corner_radius(p.corner.button);
    if ui.add_enabled(!empty, b).clicked() {
        plugin.ui.safety.request(Removal::EmptyTrash);
    }
}

/// The bin under the boards in the sidebar: grey until the mouse is on it. It is there and
/// not in a board's menu, because it has the tasks of all boards.
pub fn trash_icon(ui: &mut egui::Ui, p: &Palette, n: usize, on: bool) -> egui::Response {
    let id = ui.next_auto_id();
    let r = ui.ctx().read_response(id);
    let hovered = r.is_some_and(|r| r.hovered() || r.has_focus());
    let c = if hovered || on { p.danger } else { p.muted };
    let icon = egui::Button::selectable(on, RichText::new("🗑").size(p.size.item).color(c));
    let r = ui.add(icon.frame_when_inactive(on).corner_radius(p.corner.button));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Trash"));
    let tip = match n {
        0 => "Trash: empty".to_owned(),
        1 => "Trash: 1 deleted task, kept for 30 days".to_owned(),
        n => format!("Trash: {n} deleted tasks, kept for 30 days"),
    };
    r.on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use hubba_core::{Plugin, PluginContext};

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

    #[test]
    fn ctrl_z_takes_back_a_priority_too() {
        let (dir, mut p) = plugin("undo-priority");
        let ctx = egui::Context::default();
        let set = |p: &mut TasksPlugin, to| {
            p.store.update(|b| b.get_mut(1).map(|t| t.priority = to));
        };
        set(&mut p, Priority::High);
        p.ui.safety
            .record_priority(1, Priority::Medium, Priority::High);
        undo_move(&mut p, &ctx);
        assert_eq!(p.board().get(1).unwrap().priority, Priority::Medium);
        // Changed by an agent since: left alone.
        p.ui.safety
            .record_priority(1, Priority::Medium, Priority::High);
        set(&mut p, Priority::Low);
        undo_move(&mut p, &ctx);
        assert_eq!(p.board().get(1).unwrap().priority, Priority::Low);
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(crate) fn plugin(name: &str) -> (std::path::PathBuf, TasksPlugin) {
        let dir = std::env::temp_dir().join(format!("hubba-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        for title in ["A", "B"] {
            p.call_tool("create_task", serde_json::json!({ "title": title }))
                .unwrap();
        }
        (dir, p)
    }

    /// Draw the page once, with these events.
    pub(crate) fn frame(p: &mut TasksPlugin, ctx: &egui::Context, events: Vec<egui::Event>) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1300.0, 900.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| {
            p.ui(ui);
            hubba_core::edit::end_frame(ui.ctx());
        });
        full.textures_delta.clear();
    }

    fn undo_toast(p: &mut TasksPlugin) {
        let u = p.ui.safety.toast.take().unwrap().undo.unwrap();
        undo(p, &egui::Context::default(), u);
    }

    fn notes(p: &TasksPlugin, id: u64) -> usize {
        p.board().get(id).unwrap().notes.len()
    }

    fn draft(p: &TasksPlugin, id: u64) -> Option<&str> {
        p.view.get().note_drafts.get(&id).map(String::as_str)
    }

    #[test]
    fn a_note_left_unfinished_is_added_and_undo_puts_it_back() {
        let (dir, mut p) = plugin("note-undo");
        let ctx = egui::Context::default();
        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        p.view.update(|v| v.set_draft(1, "half a thou"));
        // The ✕.
        p.ui.selected = None;
        frame(&mut p, &ctx, vec![]);
        assert_eq!(notes(&p, 1), 1);
        undo_toast(&mut p);
        assert_eq!((p.ui.selected, notes(&p, 1)), (Some(1), 0));
        frame(&mut p, &ctx, vec![]);
        assert_eq!(draft(&p, 1), Some("half a thou"));
        // Opening another task leaves the first one too.
        p.ui.selected = Some(2);
        frame(&mut p, &ctx, vec![]);
        assert_eq!((notes(&p, 1), notes(&p, 2)), (1, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-261: a half-written answer isn't sent when Esc closes the task. It waits, also
    /// over a restart, until the task is left in another way.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn esc_sends_nothing() {
        let (dir, mut p) = plugin("esc-draft");
        let ctx = egui::Context::default();
        let esc = || {
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        let ask = serde_json::json!({"id": 1, "question": "2 or 3 days?"});
        p.call_tool("ask_person", ask).unwrap();
        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        p.view.update(|v| v.set_draft(1, "Maybe"));
        frame(&mut p, &ctx, esc());
        let waits = |p: &TasksPlugin| {
            let asks = p.board().get(1).unwrap().waiting().is_some();
            (notes(p, 1), asks, draft(p, 1) == Some("Maybe")) == (1, true, true)
        };
        assert!(p.ui.selected.is_none() && p.ui.safety.toast.is_none());
        assert!(waits(&p));

        // Another task comes and goes, and hubba is started again, also with this one open.
        p.ui.selected = Some(2);
        frame(&mut p, &ctx, vec![]);
        p.ui.selected = None;
        frame(&mut p, &ctx, vec![]);
        assert!(waits(&p));
        for open in [None, Some(1)] {
            p.ui.selected = open;
            frame(&mut p, &ctx, vec![]);
            p = TasksPlugin::new(&PluginContext::new(&dir));
            frame(&mut p, &ctx, vec![]);
            assert!(waits(&p), "with {open:?} open");
            assert_eq!(p.view.get().kept_draft(1), Some("Maybe"));
        }

        // In the trash and back.
        run(&mut p, &ctx, Removal::Task(1));
        frame(&mut p, &ctx, vec![]);
        undo_toast(&mut p);
        frame(&mut p, &ctx, vec![]);
        assert!(waits(&p));

        // Left with the ✕: sent, like before.
        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        p.ui.selected = None;
        frame(&mut p, &ctx, vec![]);
        assert_eq!((notes(&p, 1), draft(&p, 1)), (2, None));
        assert!(p.view.get().kept_drafts.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_a_task_sends_nothing_from_the_open_one() {
        let (dir, mut p) = plugin("delete-other");
        let ctx = egui::Context::default();
        p.ui.selected = Some(2);
        p.view.update(|v| v.set_draft(2, "half"));
        frame(&mut p, &ctx, vec![]);
        run(&mut p, &ctx, Removal::Task(1));
        frame(&mut p, &ctx, vec![]);
        assert_eq!((notes(&p, 2), draft(&p, 2)), (0, Some("half")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_task_is_deleted_without_a_question_and_takes_its_draft_along() {
        let (dir, mut p) = plugin("delete-undo");
        let ctx = egui::Context::default();
        p.ui.selected = Some(1);
        p.view.update(|v| v.note_drafts.insert(1, "draft".into()));
        p.ui.safety.request(Removal::Task(1));
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, vec![]);
        assert!(p.board().get(1).is_none());
        // The notice is still the delete's, not "Note added".
        undo_toast(&mut p);
        assert_eq!(p.board().get(1).unwrap().notes[0].text, "draft");
        // What can't be restored is still asked about.
        p.ui.safety.request(Removal::EmptyTrash);
        frame(&mut p, &ctx, vec![]);
        assert_eq!(p.ui.safety.asking, Some(Removal::EmptyTrash));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The notices of T-258: which task it is about, and "Undo" where there is something
    /// to take back.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn notices_say_which_task_it_was() {
        let (dir, mut p) = plugin("which-task");
        p.settle_boards();
        let ctx = egui::Context::default();
        frame(&mut p, &ctx, vec![]);
        let text = |p: &TasksPlugin| p.ui.safety.toast.as_ref().unwrap().text.clone();

        p.store.update(|b| b.remove(1));
        p.store.update(|b| b.restore(1).map(|_| ()));
        assert_eq!(
            where_it_is(p.board(), 1).unwrap(),
            "T-1 is back on hubba, in To do"
        );

        let version = |v: &str| crate::model::Version {
            value: serde_json::json!(v),
            at: 1,
            name: "PC".into(),
        };
        p.store.update(|b| {
            b.get_mut(1).unwrap().uid = "u1".into();
            b.conflicts.push(crate::model::Conflict {
                id: "c".into(),
                task: "u1".into(),
                field: "title".into(),
                versions: [version("A"), version("Other")],
                resolved: false,
                outcome: None,
            });
        });
        settle(&mut p, &ctx, 1, crate::sync::Keep::Both);
        assert_eq!(text(&p), "Kept both, the copy is T-3");
        undo_toast(&mut p);
        assert_eq!((p.board().tasks.len(), p.ui.conflict), (2, Some(1)));
        assert_eq!(p.board().open_conflicts(None).count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_or_taken_board_name_changes_nothing() {
        let (dir, mut p) = plugin("board-name");
        let open = "hubba".to_owned();
        for name in [open.as_str(), "Web"] {
            p.store
                .update(|b| b.create_board_with(name, &[], false, None))
                .unwrap();
        }
        p.view.update(|v| v.board = Some(open.clone()));
        let rename = |p: &mut TasksPlugin, new| crate::board_ui::rename_board(p, &open, new);
        assert_eq!(rename(&mut p, "  "), Ok(open.clone()));
        assert!(rename(&mut p, "web").is_err());
        assert_eq!(p.view.get().board.as_ref(), Some(&open));
        assert_eq!(rename(&mut p, "Home"), Ok("Home".to_owned()));
        assert_eq!(p.view.get().board.as_deref(), Some("Home"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
