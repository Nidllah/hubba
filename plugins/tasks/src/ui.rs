//! The board: three columns of cards and a detail panel for the selected task.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke,
    TextEdit,
};
use hubba_core::shortcuts::{self, Shortcut};
use hubba_core::theme::{
    self, soft, BoardColors, ColumnHead, Count, FilledButton, OpenCard, OpenNumber, Palette,
    SideEdge, Statuses, Tag, ThemedText,
};
use hubba_core::time::{now_unix, relative};

use crate::conflict_ui::Choice;
use crate::find::Place;
use crate::finished::{self, Finished};
use crate::glide::{Glide, Way};
use crate::links;
use crate::model::{
    claude_prompt, parse_tags, tag_key, Board, Kind, Note, Priority, Sort, Status, TagInfo, Task,
    Version, DAYS_LONG, DAYS_SHOWN, DEFAULT_BOARD, TAG_COLORS,
};
use crate::sync;
use crate::view::{can_fold, place, share_room, View, FOLD_RANGE, PANEL_RANGE};
use crate::TasksPlugin;
use crate::{notes_ui, pictures_ui, steps_ui};

pub const ADD_NOTE: Shortcut = Shortcut {
    id: "tasks.add_note",
    name: "Tasks: add the note you are writing",
    defaults: &["Ctrl+Enter"],
    while_typing: true,
};

#[derive(Default)]
pub struct UiState {
    pub selected: Option<u64>,
    /// Picked in the search bar (Ctrl+K), done when the page is drawn (T-201).
    pub(crate) asked: Option<String>,
    /// The open task was searched for: its words are marked (T-251).
    pub(crate) opened: Option<crate::find::Opened>,
    /// Set when another process changed the data, so text drafts get refreshed.
    pub external_change: bool,
    pub(crate) new_title: String,
    /// What is under the "New task" field (T-200).
    pub(crate) quick: crate::quick_ui::Quick,
    draft: Draft,
    /// What had the focus when the open task was opened: Tab goes from there into the
    /// task (T-263).
    opened_from: Option<egui::Id>,
    /// The task that was open when the page was last drawn, unless Esc closed it.
    open_before: Option<u64>,
    /// "Answer" was pressed on this task: on to its note field (T-267).
    answer: Option<u64>,
    pub safety: crate::safety_ui::Safety,
    /// The task whose "changed on two devices" dialog is open.
    pub(crate) conflict: Option<u64>,
    pictures: crate::pictures_ui::Pictures,
    /// The task panel's "?" box is open.
    /// The "?" whose box is open: its name in [`View::help_seen`].
    help: Option<&'static str>,
    /// The open board's archive is shown instead of its columns (T-159), with the text
    /// in its search field and the only column whose tasks are shown (T-186).
    pub archive_open: bool,
    pub archive_search: String,
    pub archive_only: Option<Status>,
    /// The open board's older versions are shown instead of its columns (T-178).
    pub versions: Option<crate::versions_ui::Versions>,
    /// A board being renamed, in the title or in the sidebar.
    pub(crate) renaming: Option<Renaming>,
    /// What is written in "Find a board…" under "more" in the sidebar.
    pub(crate) board_search: String,
    /// The "New board" and "Board settings" windows (T-144), when open.
    pub new_board: Option<crate::board_ui::NewBoard>,
    pub board_settings: Option<crate::board_ui::BoardSettings>,
    /// The "Tag presets" window is open (T-174). In it: the preset unfolded, the one being
    /// renamed (old, new), the one whose ✕ was pressed, the "+ Add" and "+ New preset"
    /// fields, and an error.
    pub presets_open: bool,
    pub preset_open: Option<String>,
    pub preset_rename: Option<(String, String)>,
    pub confirm_preset_delete: Option<String>,
    pub preset_new_tag: String,
    pub new_preset: String,
    pub preset_error: Option<String>,
    /// Narrow window: the board shows one column at a time (T-57), this one.
    one_column: bool,
    column: Status,
    /// A column edge being dragged (T-176): shown right away, saved on release.
    resize: Option<Resize>,
    /// The task panel's width while its edge is being dragged, saved on release (T-239).
    panel: Option<f32>,
    /// Cards on their way to a new place (T-197).
    glide: Glide,
    /// What is new in Done, and the last card of an empty column (T-255, T-257).
    finished: Finished,
}

impl UiState {
    #[cfg(test)]
    pub(crate) fn show_ai_notes(&mut self) {
        self.draft.notes.ai = true;
    }

    /// Sync gave tasks new numbers (two devices had made one with the same number), old
    /// to new: keep pointing at the same tasks. Otherwise what is typed in the open task
    /// would go on in another one.
    pub(crate) fn renumbered(&mut self, moved: &HashMap<u64, u64>) {
        let ids = [
            &mut self.selected,
            &mut self.draft.id,
            &mut self.conflict,
            &mut self.open_before,
            &mut self.answer,
        ];
        for id in ids.into_iter().flatten() {
            *id = moved.get(id).copied().unwrap_or(*id);
        }
        self.safety.renumbered(moved);
        self.finished.renumbered(moved);
    }

    /// The column a narrow window shows (T-57).
    pub(crate) fn shown_column(&mut self) -> &mut Status {
        &mut self.column
    }
}

/// A size on the board while its edge is being dragged.
#[derive(Clone, Copy)]
pub(crate) enum Resize {
    /// All three columns' [`View::width`].
    Widths([f32; 3]),
    /// A folded column's [`View::fold_height`].
    Fold(Status, f32),
}

/// Text being edited in the detail panel. The board shows it at once; it is saved when the
/// person pauses or leaves the field (see [`Typed`]).
#[derive(Default)]
struct Draft {
    id: Option<u64>,
    title: String,
    /// The title before it was edited: Esc and an empty title go back to it.
    title_before: String,
    description: String,
    /// The same for the description, for Esc (T-259).
    description_before: String,
    /// The person is in this field right now.
    title_focused: bool,
    description_focused: bool,
    /// The title and the description as this person last saw or wrote them. Something else
    /// on the board: someone changed it while they were in the field.
    known: [String; 2],
    /// The title or the description has letters that aren't in the file yet.
    typed: Option<Typed>,
    /// The "new tag" field in the tag picker's "+ Add" list.
    new_tag: NewTag,
    steps: steps_ui::Typing,
    notes: notes_ui::Shown,
    new_note: String,
}

/// The "new tag" field.
#[derive(Default)]
struct NewTag {
    text: String,
    /// Enter was pressed on this board's name: it says so, and offers to move the task.
    board: Option<String>,
}

/// What was picked in the tag picker.
enum Picked {
    /// The task's new tags, board tag included.
    Tags(Vec<String>),
    /// Move the task to this board.
    Move(String),
}

/// Letters typed since the last save. Each save writes the whole board and sends it to the
/// other devices, so one per letter would be a lot of work for nothing.
struct Typed {
    /// The title and the description before that, when letters were typed there.
    before: [Option<String>; 2],
    /// What someone else wrote in the same field meanwhile: the field, the text and who
    /// ([`sync::writer`]). Both are kept, and the person picks one.
    others: Vec<(usize, Version)>,
    first: Instant,
    last: Instant,
}

impl Typed {
    /// Saved after a pause this long...
    const PAUSE: Duration = Duration::from_millis(250);
    /// ...or this long after the first letter, when there is no pause.
    const LONGEST: Duration = Duration::from_secs(1);

    /// How long until it is time to save.
    fn wait(&self) -> Duration {
        let pause = Self::PAUSE.saturating_sub(self.last.elapsed());
        pause.min(Self::LONGEST.saturating_sub(self.first.elapsed()))
    }
}

/// The two fields that are typed in. Their place here is that in [`Draft::known`] and
/// [`Typed::before`].
const WRITTEN: [&str; 2] = ["title", "description"];
const TITLE: usize = 0;
const DESCRIPTION: usize = 1;

impl Draft {
    /// The person made `new` of a field of task `t` (as it was before that). `me`: this
    /// device's replica id.
    fn typed(&mut self, field: usize, t: &Task, new: &str, me: &str) {
        let now = [&t.title, &t.description][field];
        let at = Instant::now();
        let typed = self.typed.get_or_insert_with(|| Typed {
            before: [None, None],
            others: Vec::new(),
            first: at,
            last: at,
        });
        typed.last = at;
        typed.before[field].get_or_insert_with(|| now.clone());
        if self.known[field] != *now {
            let theirs = sync::written(t, WRITTEN[field], me);
            typed.others.push((field, theirs));
        }
        new.clone_into(&mut self.known[field]);
    }

    /// The title as it is saved: one line. `None`: a task can't be without one.
    fn clean_title(&self) -> Option<String> {
        let title = self.title.replace('\n', " ").trim().to_owned();
        (!title.is_empty()).then_some(title)
    }

    /// Show what is saved in the fields the person isn't in. While they write a note, an
    /// agent may change the description; an old one left in its field would be saved over
    /// it with the next letter typed there (T-204).
    fn follow(&mut self, t: &Task) {
        let [title, description] = &mut self.known;
        if !self.title_focused && (self.title != t.title || *title != t.title) {
            self.title.clone_from(&t.title);
            title.clone_from(&t.title);
        }
        if !self.description_focused
            && (self.description != t.description || *description != t.description)
        {
            self.description.clone_from(&t.description);
            description.clone_from(&t.description);
        }
    }

    /// Show task `t`. `saved_note` is its unfinished note from [`View::note_drafts`],
    /// used when another task was shown before; the same task keeps what is typed.
    fn load(&mut self, t: &Task, saved_note: Option<&String>) {
        let (keep_note, steps, notes) = if self.id == Some(t.id) {
            (
                std::mem::take(&mut self.new_note),
                std::mem::take(&mut self.steps),
                std::mem::take(&mut self.notes),
            )
        } else {
            (
                saved_note.cloned().unwrap_or_default(),
                steps_ui::Typing::default(),
                notes_ui::Shown::default(),
            )
        };
        *self = Draft {
            id: Some(t.id),
            title: t.title.clone(),
            title_before: t.title.clone(),
            description: t.description.clone(),
            description_before: t.description.clone(),
            title_focused: false,
            description_focused: false,
            known: [t.title.clone(), t.description.clone()],
            typed: None,
            new_tag: NewTag::default(),
            steps,
            notes,
            new_note: keep_note,
        };
    }
}

/// How long until what was typed should be saved ([`save_typed`]), if there is something.
pub(crate) fn typed_wait(plugin: &TasksPlugin) -> Option<Duration> {
    plugin.ui.draft.typed.as_ref().map(Typed::wait)
}

/// Save the letters typed in the open task's title and description, if any are left.
pub(crate) fn save_typed(plugin: &mut TasksPlugin) {
    let draft = &mut plugin.ui.draft;
    let (Some(typed), Some(id)) = (draft.typed.take(), draft.id) else {
        return;
    };
    let (me, name) = plugin.sync.as_ref().map_or_default(crate::SyncState::me);
    plugin.store.update(|b| {
        // An AI may have deleted it in the meantime: then it is in the trash as written.
        let here = b.tasks.iter_mut().chain(&mut b.deleted);
        let Some(t) = here.into_iter().find(|t| t.id == id) else {
            return;
        };
        let mut found = Vec::new();
        for (i, field) in WRITTEN.into_iter().enumerate() {
            let Some(before) = &typed.before[i] else {
                continue;
            };
            let mut others: Vec<_> = typed.others.iter().filter(|o| o.0 == i).collect();
            let saved = (i, sync::written(t, field, &me));
            // There already, unless someone else saved the board in the meantime.
            if saved.1.value != draft.known[i] {
                [&mut t.title, &mut t.description][i].clone_from(&draft.known[i]);
                t.touch();
                if saved.1.value != *before {
                    others.push(&saved);
                }
            }
            for (_, theirs) in others {
                found.extend(sync::overlap(t, field, &name, theirs.clone()));
            }
        }
        for c in found {
            if b.conflicts.iter().all(|x| x.id != c.id) {
                b.conflicts.push(c);
            }
        }
    });
}

/// Unfinished notes of tasks that are no longer open become real notes (T-92): when the
/// panel is closed, another task is opened, or at start after hubba was closed (or
/// crashed) mid-note. Nothing typed is ever lost. A short notice says so, with "Undo".
/// Esc is the exception: it closes the task, and the text waits there (T-261).
fn flush_note_drafts(plugin: &mut TasksPlugin, ctx: &egui::Context) {
    let open = plugin.ui.selected;
    let before = std::mem::replace(&mut plugin.ui.open_before, open);
    if let Some(left) = before.filter(|b| Some(*b) != open) {
        // (In the trash: what waited there still does if it is restored.)
        if plugin.view.get().kept_drafts.contains(&left) && plugin.board().get(left).is_some() {
            plugin.view.update(|v| v.kept_drafts.remove(&left));
        }
    }
    let mut added = add_left_drafts(plugin, open);
    added.retain(|(id, _)| plugin.board().get(*id).is_some());
    match added.len() {
        0 => {}
        1 => {
            let (id, note) = added.remove(0);
            crate::safety_ui::note_added(plugin, ctx, id, note);
        }
        n => crate::safety_ui::notice(plugin, ctx, format!("{n} notes added")),
    }
}

/// Esc closes the open task: what is written in its note field isn't sent (T-261).
fn close_with_esc(plugin: &mut TasksPlugin) {
    let Some(id) = plugin.ui.selected.take() else {
        return;
    };
    plugin.ui.open_before = None;
    let view = plugin.view.get();
    if view.note_drafts.contains_key(&id) && !view.kept_drafts.contains(&id) {
        plugin.view.update(|v| v.kept_drafts.insert(id));
    }
}

/// Make real notes of the unfinished ones, except the one on task `open` and those Esc
/// left on their card. Returns them.
pub(crate) fn add_left_drafts(plugin: &mut TasksPlugin, open: Option<u64>) -> Vec<(u64, Note)> {
    let (view, b) = (plugin.view.get(), plugin.board());
    let waits = |id: &u64| {
        view.kept_drafts.contains(id) && b.tasks.iter().chain(&b.deleted).any(|t| t.id == *id)
    };
    let left = view.note_drafts.keys().copied();
    let left: Vec<u64> = left.filter(|id| Some(*id) != open && !waits(id)).collect();
    add_note_drafts(plugin, &left)
}

/// Make real notes of the unfinished ones on these tasks. Returns them.
pub(crate) fn add_note_drafts(plugin: &mut TasksPlugin, tasks: &[u64]) -> Vec<(u64, Note)> {
    let drafts = &plugin.view.get().note_drafts;
    let left: Vec<(u64, String)> = (tasks.iter())
        .filter_map(|id| Some((*id, drafts.get(id)?.clone())))
        .collect();
    if left.is_empty() {
        return Vec::new();
    }
    let at = now_unix();
    let added = plugin.store.update(|b| {
        left.iter()
            .filter_map(|(id, text)| Some((*id, b.add_my_note(*id, text, at)?)))
            .collect()
    });
    plugin.view.update(|v| {
        for (id, _) in &left {
            v.drop_draft(*id);
        }
    });
    let draft = &mut plugin.ui.draft;
    if left.iter().any(|(id, _)| draft.id == Some(*id)) {
        draft.new_note.clear();
    }
    added
}

/// "Undo" on "Note added": open the task with the text back in its note field, before
/// anything typed there since.
pub(crate) fn reopen_with_note(plugin: &mut TasksPlugin, id: u64, text: &str) {
    save_typed(plugin);
    plugin.view.update(|v| {
        let draft = v.note_drafts.entry(id).or_default();
        *draft = if draft.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{text}\n{draft}")
        };
    });
    plugin.ui.draft.id = None;
    plugin.ui.selected = Some(id);
}

pub(crate) fn status_color(p: &Palette, s: Status) -> Color32 {
    p.board.status[place(s)]
}

/// Lower priority = a slightly tighter card: (top/bottom padding, title size).
/// High stays as cards always were (T-64).
fn card_size(p: &Palette, pr: Priority) -> (i8, f32) {
    let [high, medium, low] = p.size.card;
    match pr {
        Priority::High => (10, high),
        Priority::Medium => (8, medium),
        Priority::Low => (6, low),
    }
}

fn priority_color(p: &Palette, pr: Priority) -> Color32 {
    match pr {
        Priority::High => p.high,
        _ => soft(p.muted, p.detail.priority),
    }
}

pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());

    // Esc closes what is on top of the board, like everywhere else (T-172).
    if plugin.ui.help.is_none() && edit::esc_closes(ui.ctx()) {
        if plugin.ui.selected.is_some() {
            close_with_esc(plugin);
        } else {
            plugin.ui.safety.trash_open = false;
            plugin.ui.archive_open = false;
            plugin.ui.versions = None;
        }
    }

    crate::actions::run(plugin, ui.ctx());

    // Pictures saved in the background: attach them to their task.
    for (task, img) in plugin.ui.pictures.poll(ui.ctx()) {
        plugin
            .store
            .update(|b| b.get_mut(task).map(|t| t.add_image(img)));
    }
    if plugin.ui.external_change {
        plugin.ui.pictures.retry_missing();
    }
    if plugin.ui.selected.is_none() {
        plugin.ui.pictures.forget();
    }

    // Another task was opened, or this one closed.
    if plugin.ui.selected != plugin.ui.draft.id {
        save_typed(plugin);
    }

    // Forget a selection whose task was deleted (maybe by an agent).
    if let Some(id) = plugin.ui.selected {
        if plugin.board().get(id).is_none() {
            plugin.ui.selected = None;
        }
    }
    flush_note_drafts(plugin, ui.ctx());
    if plugin.ui.selected.is_none() && crate::pictures_ui::picture_arrives(ui.ctx()) {
        crate::safety_ui::notice(plugin, ui.ctx(), "Open a task first to add a picture to it");
    }
    if plugin.ui.pictures.nothing_to_paste(ui.ctx()) {
        crate::safety_ui::notice(plugin, ui.ctx(), "There is no picture on the clipboard");
    }

    // Narrow page: one column at a time, and the task panel slides in over the board
    // instead of taking room from it (T-57). Decided from the whole page width, so
    // opening the panel never flips the layout.
    let full = ui.available_width();
    plugin.ui.one_column = full < ONE_COLUMN_BELOW;
    let overlay = full < OVERLAY_PANEL_BELOW;
    let page = ui.max_rect();

    let dragged = plugin.ui.panel.take();
    if plugin.ui.selected.is_some() && !overlay {
        // Never more than about half the page, so the board keeps room (T-57). A page that
        // is small for a while doesn't change what is remembered.
        let most = (full * 0.45).clamp(*PANEL_RANGE.start(), *PANEL_RANGE.end());
        let wanted = dragged.unwrap_or(plugin.view.get().panel_width());
        let width = wanted.min(most);
        let panel = egui::Panel::right("tasks-detail")
            .resizable(false)
            .exact_size(width)
            .frame(
                Frame::new()
                    .corner_radius(theme::side_corners(&p))
                    .inner_margin(Margin::same(20))
                    .stroke(p.panel_edge()),
            )
            .show_separator_line(p.style.side == SideEdge::Line)
            .show(ui, |ui| {
                let whole = ui.max_rect().expand(20.0);
                let corners = theme::side_corners(&p);
                ui.painter().add(p.panel_back(whole, corners, p.side));
                theme::side_edge(ui.painter(), &p, whole);
                detail_panel(plugin, ui, &p);
            })
            .response
            .rect;
        hubba_core::plugin::side_panel(ui.ctx(), panel.width());
        size_panel(plugin, ui, &p, panel, dragged, most);
    }

    Frame::new()
        .inner_margin(Margin::symmetric(24, 20))
        .show(ui, |ui| {
            header(plugin, ui, &p);
            ui.add_space(12.0);
            if plugin.ui.safety.trash_open {
                crate::safety_ui::trash(plugin, ui, &p);
            } else if plugin.ui.archive_open {
                crate::archive_ui::page(plugin, ui, &p);
            } else if plugin.ui.versions.is_some() {
                crate::versions_ui::page(plugin, ui, &p);
            } else {
                board(plugin, ui, &p);
            }
        });

    // The task panel over the board, sliding in from the right.
    let shown = ui.ctx().animate_bool(
        egui::Id::unique("tasks-detail-slide"),
        overlay && plugin.ui.selected.is_some(),
    );
    if overlay && shown > 0.0 && plugin.ui.selected.is_some() {
        // It takes no room from the board here, so it is a bit wider until someone drags it.
        let wanted = dragged.or(plugin.view.get().panel_width);
        let most = (page.width() * 0.9).clamp(280.0, *PANEL_RANGE.end());
        let w = wanted.unwrap_or(OVERLAY_PANEL).min(most);
        let x = page.right() - w * shown;
        hubba_core::plugin::side_panel(ui.ctx(), w * shown);
        let rect =
            egui::Rect::from_min_size(egui::pos2(x, page.top()), egui::vec2(w, page.height()));
        egui::Area::new(egui::Id::unique("tasks-detail-overlay"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                let frame = Frame::new()
                    .fill(p.side)
                    .corner_radius(theme::side_corners(&p))
                    .inner_margin(Margin::same(20))
                    .stroke(Stroke::new(1.0, p.line))
                    .shadow(egui::Shadow {
                        offset: [-6, 0],
                        blur: 18,
                        spread: 0,
                        color: p.shadow,
                    });
                theme::pane(ui, &p, frame, |ui| {
                    theme::side_edge(ui.painter(), &p, rect);
                    ui.set_width(w - 40.0);
                    ui.set_height(page.height() - 40.0);
                    detail_panel(plugin, ui, &p);
                });
                size_panel(plugin, ui, &p, rect, dragged, most);
            });
    }

    if let Some(id) = plugin.ui.conflict {
        let choice = match plugin.board().get(id) {
            Some(task) => crate::conflict_ui::dialog(ui, &p, plugin.board(), task),
            None => Some(Choice::Close),
        };
        match choice {
            Some(Choice::Keep(keep)) => {
                crate::safety_ui::settle(plugin, ui.ctx(), id, keep);
                plugin.ui.conflict = None;
                plugin.ui.external_change = true;
            }
            Some(Choice::Close) => plugin.ui.conflict = None,
            None => {}
        }
    }
    crate::board_ui::show(plugin, ui, &p);
    crate::safety_ui::show(plugin, ui, &p);
}

fn new_task_id() -> egui::Id {
    egui::Id::unique("hubba-tasks-start-new")
}

/// Show the board with the cursor in the "New task" field, next time it is drawn.
pub fn start_new_task(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(new_task_id(), true));
}

/// A task was made with Enter in the "New task" field: it isn't opened, so see to it that
/// it is in view, or say where it went. `elsewhere`: the other board it is on.
pub(crate) fn made(
    plugin: &mut TasksPlugin,
    ctx: &egui::Context,
    id: u64,
    elsewhere: Option<String>,
) {
    let key = plugin.board().get(id).map_or_default(Task::key);
    let view = plugin.view.get();
    let hidden = {
        let column = plugin
            .board()
            .column(Status::Todo, Sort::Recent, &view.shown_tags());
        !column.iter().any(|t| t.id == id)
    };
    if let Some(board) = elsewhere {
        crate::safety_ui::notice(plugin, ctx, format!("{key} added to the board {board}"));
    } else if hidden {
        let text = format!("{key} added, but hidden by the filter");
        crate::safety_ui::notice(plugin, ctx, text);
    } else {
        // A narrow page may show another column.
        plugin.ui.column = Status::Todo;
        plugin.ui.glide.reveal(id);
    }
}

fn header(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let start_new = ui.data_mut(|d| d.remove_temp::<bool>(new_task_id())) == Some(true);
    if start_new {
        // The task panel, the trash or the archive may be in place of the field.
        plugin.ui.selected = None;
        plugin.ui.safety.trash_open = false;
        plugin.ui.archive_open = false;
        plugin.ui.versions = None;
    }
    let conflicts: Vec<u64> = (plugin.board().tasks.iter())
        .filter(|t| plugin.board().has_conflict(t))
        .map(|t| t.id)
        .collect();
    // What stands to the right of the title, at its narrowest.
    let mut need = if plugin.ui.safety.trash_open {
        250.0
    } else if plugin.ui.archive_open {
        330.0
    } else if plugin.ui.versions.is_some() {
        0.0
    } else {
        240.0
    };
    if !conflicts.is_empty() {
        need += 60.0;
    }
    let beside = ui.horizontal(|ui| {
        let renaming = plugin.ui.renaming.as_ref();
        if renaming.is_some_and(|r| !r.listed) && !plugin.ui.safety.trash_open {
            rename_field(plugin, ui, p, None);
        } else {
            title(plugin, ui, p);
        }
        let beside = ui.available_width() >= need;
        if beside {
            header_end(plugin, ui, p, &conflicts, start_new);
        }
        beside
    });
    if !beside.inner {
        // A narrow window or a long name: under the title.
        ui.horizontal(|ui| header_end(plugin, ui, p, &conflicts, start_new));
    }
}

/// The page's header after its title: tasks with conflicts, and what belongs to the open
/// page (the field for a new task on the board).
fn header_end(
    plugin: &mut TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    conflicts: &[u64],
    start_new: bool,
) {
    if let Some(&first) = conflicts.first() {
        // What comes after it needs its room too.
        let after = if plugin.ui.versions.is_some() {
            0.0
        } else {
            310.0
        };
        if conflict_button(ui, p, conflicts.len(), after) {
            plugin.ui.conflict = Some(first);
        }
    }
    if plugin.ui.versions.is_some() {
        return;
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if plugin.ui.safety.trash_open {
            if back_link(ui, p) {
                plugin.ui.safety.trash_open = false;
            }
            crate::safety_ui::empty_button(plugin, ui, p);
        } else if plugin.ui.archive_open {
            crate::archive_ui::header(plugin, ui, p);
        } else {
            let add = theme::main_button(ui, p, "+ New task");
            crate::quick_ui::field(plugin, ui, p, add.clicked(), start_new);
        }
    });
}

/// "⚠ 1 task changed on two devices", or only "⚠ 1" where that leaves less than `after`
/// for what stands to the right of it. Returns `true` when it was clicked.
fn conflict_button(ui: &mut egui::Ui, p: &Palette, n: usize, after: f32) -> bool {
    let what = match n {
        1 => "1 task changed on two devices".to_owned(),
        n => format!("{n} tasks changed on two devices"),
    };
    let button = |text: String| {
        egui::Button::new(RichText::new(text).color(p.on_warning()))
            .filled(p, p.warning)
            .corner_radius(p.corner.pill)
    };
    let font = egui::TextStyle::Button.resolve(ui.style());
    let long = format!("⚠ {what}");
    let text = ui.painter().layout_no_wrap(long.clone(), font, p.on_fill);
    let width = text.size().x + 2.0 * ui.spacing().button_padding.x;
    let r = if width + after <= ui.available_width() {
        ui.add(button(long))
            .on_hover_text("Compare the versions and choose")
    } else {
        ui.add(button(format!("⚠ {n}")))
            .on_hover_text(format!("{what}: compare the versions and choose"))
    };
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The page's title and the board, for [`crate::ExampleBoard`]. `new_task`: with the field
/// for a new task beside the title.
pub(crate) fn example(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette, new_task: bool) {
    if new_task {
        header(plugin, ui, p);
    } else {
        ui.horizontal(|ui| title(plugin, ui, p));
    }
    ui.add_space(12.0);
    board(plugin, ui, p);
}

/// The way back from the trash, the archive and older versions.
pub(crate) fn back_link(ui: &mut egui::Ui, p: &Palette) -> bool {
    theme::text_button(ui, "Back to the board", p.size.item, theme::Tone::Link).clicked()
}

/// The page's title: the open board's name, which is clicked to rename it, and the button
/// with what else can be done to the board (T-273). The boards are in the sidebar.
fn title(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let text = |s: &str| RichText::new(s).size(p.size.page).title(p).color(p.bold);
    // As high as the button, and its text where the button's is.
    let plain = |ui: &mut egui::Ui, text: RichText| {
        ui.add(
            egui::Button::new(text)
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .sense(Sense::hover()),
        )
    };
    if plugin.ui.safety.trash_open {
        plain(ui, text("Trash"));
        return;
    }
    let Some(name) = plugin.view.get().board.clone() else {
        // No board yet (no tasks either): the first task makes this one.
        plain(ui, text(DEFAULT_BOARD));
        return;
    };
    let page = if plugin.ui.archive_open {
        "· Archive"
    } else if plugin.ui.versions.is_some() {
        "· Older versions"
    } else {
        ""
    };
    let after = RichText::new(page).size(p.size.page).title(p);
    let after = after.color(theme::soft(p.muted, p.detail.nav));
    let wide = |t: &RichText| {
        let wrap = Some(egui::TextWrapMode::Extend);
        let style = egui::TextStyle::Button;
        let galley = egui::WidgetText::from(t.clone()).into_galley(ui, wrap, f32::INFINITY, style);
        galley.size().x
    };
    // A name too long for the window is cut short. Room for the button and around the name:
    let mut room = ui.available_width() - 70.0;
    if !page.is_empty() {
        room -= wide(&after) + 30.0;
    }
    let mut short = name.clone();
    while wide(&text(&short)) > room && short.chars().count() > 4 {
        short.truncate(short.trim_end_matches('…').trim_end().len());
        short.pop();
        short.push('…');
    }
    let button = egui::Button::new(text(&short))
        .frame_when_inactive(false)
        .corner_radius(p.corner.button);
    let r = ui
        .add(button)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let tip = if short == name {
        "Click to rename".to_owned()
    } else {
        format!("{name}\nClick to rename")
    };
    let r = r.on_hover_text(tip);
    if r.clicked() {
        start_renaming(plugin, &name, false);
    }
    let mut picked = None;
    r.context_menu(|ui| picked = board_menu(plugin, ui, p, &name, false));
    if !page.is_empty() {
        // The room inside the name's button is space enough between them.
        ui.add_space(-ui.spacing().item_spacing.x - ui.spacing().button_padding.x);
        plain(ui, after);
    }
    let size = egui::vec2(30.0, 30.0);
    let b = theme::sign_button(ui, p, size, "Board menu", theme::sliders)
        .on_hover_text("Rename the board, its settings, older versions, or delete it");
    egui::Popup::menu(&b).show(|ui| {
        picked = board_menu(plugin, ui, p, &name, false).or(picked);
    });
    if let Some(picked) = picked {
        picked.run(plugin, &name, false);
    }
}

impl TasksPlugin {
    /// Show a board, whatever the page shows now.
    pub(crate) fn go_to_board(&mut self, board: String) {
        self.ui.safety.trash_open = false;
        self.ui.archive_open = false;
        self.ui.versions = None;
        if self.view.get().board.as_ref() != Some(&board) {
            self.view.update(|v| v.board = Some(board));
        }
    }
}

/// What can be done to a board, in the menu of its name ([`board_menu`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoardPick {
    Rename,
    /// Put it under "more" in the sidebar.
    Hide,
    Settings,
    Versions,
    Delete,
}

impl BoardPick {
    /// Do it to `board`. `listed`: picked in the sidebar's list, where there is room to
    /// write a new name.
    pub(crate) fn run(self, plugin: &mut TasksPlugin, board: &str, listed: bool) {
        match self {
            Self::Rename => start_renaming(plugin, board, listed),
            Self::Hide => plugin.view.update(|v| v.menu.hide(&tag_key(board))),
            Self::Settings => {
                plugin.ui.board_settings = Some(crate::board_ui::BoardSettings::new(board));
            }
            Self::Versions => {
                plugin.go_to_board(board.to_owned());
                crate::versions_ui::open(plugin);
            }
            Self::Delete => {
                let board = crate::safety_ui::Removal::Board(board.to_owned());
                plugin.ui.safety.request(board);
            }
        }
    }
}

/// The rows of a board's menu: behind the button beside its name, and a right-click on the
/// name there or in the sidebar (`listed`). Returns what was picked.
pub(crate) fn board_menu(
    plugin: &TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    name: &str,
    listed: bool,
) -> Option<BoardPick> {
    ui.set_min_width(190.0);
    ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
    let last = plugin.board().board_list().len() < 2;
    let mut picked = None;
    let mut row = |ui: &mut egui::Ui, icon: &str, text: &str, tip: &str, pick| {
        let r = ui.add(theme::icon_row(icon, text));
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        let r = if tip.is_empty() {
            r
        } else {
            r.on_hover_text(tip)
        };
        if r.clicked() {
            picked = Some(pick);
        }
    };
    row(ui, "✎", "Rename board", "", BoardPick::Rename);
    if listed && !last {
        let tip = format!("{name} moves to the boards under \"more\"");
        row(ui, "⏷", "Hide under More", &tip, BoardPick::Hide);
    }
    let tip = "Its name, its tags, and whether your AI can see it";
    row(ui, "⚙", "Board settings…", tip, BoardPick::Settings);
    let tip = "See the board as it was before, and take it back if something went wrong";
    row(ui, "⟲", "Older versions…", tip, BoardPick::Versions);
    ui.separator();
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let color = p.danger.gamma_multiply(if hovered { 1.0 } else { 0.8 });
    let del = ui
        .add_enabled(
            !last,
            theme::icon_row(
                RichText::new("🗑").color(color),
                RichText::new("Delete board…").color(color),
            ),
        )
        .on_hover_text("The board and all its tasks go to the trash")
        .on_disabled_hover_text("The last board can't be deleted (make another one first)")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if del.clicked() {
        picked = Some(BoardPick::Delete);
    }
    if picked.is_some() {
        ui.close();
    }
    picked
}

/// A board's name while it is being written anew.
pub(crate) struct Renaming {
    old: String,
    new: String,
    /// In the sidebar's list, not in the title.
    listed: bool,
    error: Option<String>,
}

impl Renaming {
    /// Is this board's row in the sidebar the field?
    pub(crate) fn in_list(&self, board: &str) -> bool {
        self.listed && self.old == board
    }
}

fn start_renaming(plugin: &mut TasksPlugin, board: &str, listed: bool) {
    if !listed {
        plugin.go_to_board(board.to_owned());
    }
    plugin.ui.renaming = Some(Renaming {
        old: board.to_owned(),
        new: board.to_owned(),
        listed,
        error: None,
    });
}

/// The board's name as a text field while it is renamed: saved on Enter or a click
/// elsewhere, Esc or an empty name keeps the old one. In the sidebar's list it fills `row`.
pub(crate) fn rename_field(
    plugin: &mut TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    row: Option<egui::Rect>,
) {
    let Some(mut st) = plugin.ui.renaming.take() else {
        return;
    };
    let id = egui::Id::unique("hubba-tasks-rename-board");
    let text = st.new.clone();
    let field = TextEdit::singleline(&mut st.new).id(id);
    let e = if let Some(row) = row {
        let font = egui::FontId::proportional(p.size.nav);
        let high = ui.fonts_mut(|f| f.row_height(&font));
        let pad = egui::vec2(crate::nav_ui::TEXT, ((row.height() - high) / 2.0).floor());
        ui.put(row, field.font(font).margin(pad).min_size(row.size()))
    } else {
        // Its text is where the name was, and it grows with what is written.
        let font = p.title_font(p.size.page);
        let pad = ui.spacing().button_padding;
        let text = ui.painter().layout_no_wrap(text, font.clone(), p.text);
        let most = (ui.available_width() - 110.0).max(160.0);
        let width = (text.size().x + 40.0).clamp(260.0_f32.min(most), most);
        ui.add(field.font(font).margin(pad).desired_width(width))
    };
    if e.changed() {
        st.error = None;
    }
    let small = |s: &str, color| RichText::new(s).size(p.size.small).color(color);
    match (&st.error, row) {
        (Some(err), None) => _ = ui.label(small(err, p.warning)),
        (None, None) => _ = ui.label(small("Esc to undo", p.muted)),
        // No room beside it there.
        (Some(err), Some(_)) => e.show_tooltip_ui(|ui| _ = ui.label(small(err, p.warning))),
        (None, Some(_)) => {}
    }
    match edit::left(&e) {
        None => {
            if !e.has_focus() {
                e.request_focus();
                // All of it is marked: a new name can be written at once.
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(st.new.chars().count()),
                );
                if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
                    state.cursor.set_char_range(Some(all));
                    state.store(ui.ctx(), id);
                }
            }
            plugin.ui.renaming = Some(st);
        }
        Some(Left::Esc) => {}
        Some(how) => match crate::board_ui::rename_board(plugin, &st.old, &st.new) {
            Ok(_) => {}
            Err(err) if how == Left::Enter => {
                st.error = Some(err);
                plugin.ui.renaming = Some(st);
                e.request_focus();
            }
            Err(err) => {
                crate::safety_ui::notice(plugin, ui.ctx(), format!("Not renamed: {err}"));
            }
        },
    }
}

/// Something the person did on the board this frame, applied after drawing.
pub(crate) enum Action {
    /// A card was clicked: open its task, or close it again.
    Select(u64),
    /// Open this task (it stays open if it is).
    Open(u64),
    /// Show Done in a narrow window, with this card in sight (T-255).
    SeeDone(u64),
    Move(u64, Status),
    /// Moved by dragging it to another column.
    Drop(u64, Status),
    Priority(u64, Priority),
    /// A tag was clicked; `true` = with Ctrl (add to the filter).
    Tag(String, bool),
    TagColor(String, Option<u32>),
    Sort(Status, Sort),
    /// A column was folded (`true`) or opened (T-60).
    Fold(Status, bool),
    /// A column was set aside as a slim strip (`true`) or brought back.
    Aside(Status, bool),
    /// An edge was let go after dragging it: remember the new size (T-176).
    Resized(Resize),
    /// Double-click on an edge between columns: all as wide again.
    ResetWidths,
    /// Double-click on a folded column's bottom edge.
    ResetFold(Status),
    /// Put these tasks in the archive (T-159).
    Archive(Vec<u64>),
    /// To the trash, with "Undo" (T-269).
    Delete(u64),
    /// Open the task with the cursor in its note field, to answer an AI (T-267).
    Answer(u64),
    /// The person has answered what an AI asks on this task (T-241).
    Answered(u64),
    /// Take only this task back to the older version shown (T-253).
    Restore(u64),
    /// Move this task to another board (T-184).
    ToBoard(u64, String),
    /// Show the open board's archive.
    OpenArchive,
    ClearFilter,
}

pub(crate) fn rgb(c: u32) -> Color32 {
    theme::hex(c)
}

/// A coloured tag. `active` = part of the filter (gets a ring). Returns its rect.
pub(crate) fn tag_chip(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    color: u32,
    active: bool,
) -> egui::Rect {
    let c = rgb(color);
    // A tag you filter by is what you are looking at: never toned down.
    let seen = if active { 1.0 } else { p.detail.tags };
    let look = p.tag_look(c, false, seen);
    let stroke = if active {
        Stroke::new(1.5, look.text)
    } else {
        look.stroke
    };
    let rect = pill(
        ui,
        p,
        text,
        p.size.tag,
        TAG_MARGIN,
        look.fill,
        stroke,
        look.text,
        Sense::hover(),
    )
    .rect;
    theme::tag_line(ui.painter(), rect, look.under);
    rect
}

const TAG_MARGIN: egui::Vec2 = egui::vec2(8.0, 2.0);
const TAG_GAP: f32 = 6.0;
/// Rows of tags a board card shows before the rest become "+N".
const TAG_ROWS: usize = 2;

/// How wide [`tag_chip`] draws `text`.
fn tag_chip_width(ui: &egui::Ui, p: &Palette, text: &str) -> f32 {
    let height = ui.spacing().interact_size.y;
    let w = ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), p.label_font(p.size.tag), Color32::WHITE)
            .size()
            .x
    });
    pill_width(w, TAG_MARGIN, height)
}

/// A pill's width for text `text_w` wide (see [`pill`]).
fn pill_width(text_w: f32, margin: egui::Vec2, height: f32) -> f32 {
    (text_w + 2.0 * margin.x).max(height + 6.0)
}

/// How many of the chips (`widths`, in order) fit in `rows` rows of `row_w`, keeping
/// room for a "+N" chip `plus_w` wide when not all of them fit. Asks for no more widths once
/// the rows are full: each one is a text to measure, for every card in every frame.
fn tags_that_fit(
    widths: impl IntoIterator<Item = f32>,
    row_w: f32,
    gap: f32,
    rows: usize,
    plus_w: f32,
) -> usize {
    // The row the last chip is in and where it ends (one too wide for any row gets its own).
    let (mut row, mut x) = (1, 0.0_f32);
    let (mut count, mut with_plus) = (0, 0);
    for w in widths {
        if x > 0.0 && x + gap + w > row_w {
            row += 1;
            x = w;
        } else {
            x += if x > 0.0 { gap + w } else { w };
        }
        if row > rows {
            return with_plus;
        }
        count += 1;
        if row < rows || x + gap + plus_w <= row_w {
            with_plus = count;
        }
    }
    count
}

/// A rounded tag shape that never breaks its text over two lines: in a wrapping row it
/// moves to the next line as a whole, and a tag wider than the whole row is cut with "…"
/// (the full name shows on hover). T-54: narrow columns used to squeeze "Future_plans"
/// into one letter per line.
#[allow(clippy::too_many_arguments)]
fn pill(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    size: f32,
    margin: egui::Vec2,
    fill: Color32,
    stroke: Stroke,
    fg: Color32,
    sense: Sense,
) -> egui::Response {
    // The widest the text may be: a whole row of this layout, minus the padding.
    let max_text = (ui.max_rect().width() - 2.0 * margin.x).max(8.0);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), p.label_font(size), fg);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_text);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let cut = galley.elided;
    // As tall as other controls on the row (like the label-in-a-frame it replaced).
    let height = (galley.size().y + 2.0 * margin.y).max(ui.spacing().interact_size.y);
    // At least a little wider than tall, so even "ui" is a real pill. A chip about as
    // wide as it is tall gave the rounded shape zero-length sides, and with the
    // see-through fill the overlapping edges showed as thin lines on Windows (T-49).
    let width = pill_width(galley.size().x, margin, height);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let corners = p.corner.tag(height);
        let rect = if p.style.tag == Tag::Fill {
            rect
        } else {
            // A line is stronger than a fill: smaller, so the tags don't take over.
            rect.shrink2(egui::vec2(0.0, 3.0))
        };
        painter.rect(rect, corners, fill, stroke, egui::StrokeKind::Inside);
        let text_pos = rect.center() - galley.size() / 2.0;
        painter.galley(text_pos, galley, fg);
    }
    if cut {
        resp.on_hover_text(text)
    } else {
        resp
    }
}

/// The tag colours as dots, plus "Automatic". Returns the choice when one is clicked:
/// `Some(None)` = Automatic, `Some(Some(rgb))` = a colour.
#[expect(
    clippy::option_option,
    reason = "outer = clicked, inner = colour or Automatic"
)]
pub(crate) fn color_picker(
    ui: &mut egui::Ui,
    p: &Palette,
    current: u32,
    custom: bool,
) -> Option<Option<u32>> {
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (name, c) in TAG_COLORS {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
            let on = custom && c == current;
            ui.painter().circle_filled(
                r.center(),
                if resp.hovered() || on { 9.0 } else { 7.5 },
                rgb(c),
            );
            if on {
                ui.painter()
                    .circle_stroke(r.center(), 9.5, Stroke::new(1.5, p.text));
            }
            if resp.on_hover_text(name).clicked() {
                pick = Some(Some(c));
            }
        }
        let tone = if custom {
            theme::Tone::Quiet
        } else {
            theme::Tone::Link
        };
        if theme::text_button(ui, "Automatic", p.size.small, tone)
            .on_hover_text("Go back to the automatic colour")
            .clicked()
        {
            pick = Some(None);
        }
    });
    pick
}

/// Above the board while a tag filter is on, quietly: which tags it is. What it hides is
/// said where the tasks are missed, in the columns ([`hidden_note`]).
fn filter_line(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    view: &View,
    actions: &mut Vec<Action>,
) {
    if view.filter.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new("Showing only").color(p.muted));
        for tag in &view.filter {
            let r = tag_chip(ui, p, tag, board.tag_color(tag), true);
            let resp = ui
                .interact(
                    r,
                    egui::Id::unique(("hubba-filter-tag", tag)),
                    Sense::click(),
                )
                .on_hover_text("Click to remove from the filter");
            if resp.clicked() {
                actions.push(Action::Tag(tag.clone(), true));
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if theme::text_button(ui, "Clear filter", p.size.item, theme::Tone::Link).clicked() {
            actions.push(Action::ClearFilter);
        }
    });
    ui.add_space(8.0);
}

/// On top of a column's cards: how many of its tasks the filter hides, and a button that
/// shows them. A filter left on looked like lost tasks (T-243), also with a notice above
/// the board: people look for a task in its column.
fn hidden_note(ui: &mut egui::Ui, p: &Palette, hidden: usize, actions: &mut Vec<Action>) {
    if hidden == 0 {
        return;
    }
    let frame = Frame::new()
        .fill(p.accent.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, p.accent.gamma_multiply(0.6)))
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(12, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        // In a narrow column the button moves to the next line.
        ui.horizontal_wrapped(|ui| {
            let text = RichText::new(format!("{hidden} hidden by filter")).bold(p);
            ui.add(egui::Label::new(text.color(p.text)).extend());
            if theme::main_button(ui, p, "Clear filter")
                .on_hover_text("Show all tasks on this board")
                .clicked()
            {
                actions.push(Action::ClearFilter);
            }
        });
    });
    ui.add_space(4.0);
}

fn board(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let mut actions: Vec<Action> = Vec::new();
    let selected = plugin.ui.selected;
    let mut glide = std::mem::take(&mut plugin.ui.glide);
    let mut latest = std::mem::take(&mut plugin.ui.finished);
    let board = plugin.board();
    let view = plugin.view.get();
    let (data_nr, view_nr) = (plugin.store.generation(), plugin.view.generation());
    glide.begin(ui.ctx(), board, data_nr, view, view_nr);
    let shown = view.shown_tags();
    let lk = p.board;
    let archived = view.board.as_deref().map_or(0, |b| board.board_counts(b).1);
    let mut column = plugin.ui.column;

    let key = view.board.as_deref().map_or_default(tag_key);
    let done_shown = if plugin.ui.one_column {
        column == Status::Done
    } else {
        !view.is_aside(Status::Done)
    };
    let (seen, look_again) = {
        let newest = latest.newest((data_nr, view_nr), || {
            let done = board.column(Status::Done, Sort::Finished, &shown);
            done.first().map(|t| t.status_changed_at())
        });
        let now = finished::Now {
            pass: ui.ctx().cumulative_pass_nr(),
            time: ui.input(|i| i.time),
            unix: now_unix(),
            board: &key,
            looking: done_shown && ui.input(|i| i.focused),
            newest,
        };
        latest.begin(&now, &view.done_seen)
    };
    if let Some(wait) = look_again {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(wait));
    }

    filter_line(ui, p, board, view, &mut actions);

    // T-57: in narrow windows cards, headers and tags drew over each other. Now a
    // narrow page shows one column at a time, with a switch above it.
    let statuses: Vec<Status> = if plugin.ui.one_column {
        let cards = Status::ALL.map(|s| board.column(s, view.sort(s), &shown));
        let waiting = cards.each_ref().map(|c| waiting_in(c));
        column_switch(ui, p, &mut column, cards.map(|c| c.len()), waiting);
        ui.add_space(8.0);
        vec![column]
    } else {
        Status::ALL.to_vec()
    };
    let one_column = plugin.ui.one_column;
    let gap = ui.spacing().item_spacing.x;
    // Columns set aside are slim strips (T-60); the others share the rest, each as wide
    // as someone dragged it (T-176).
    let aside = |s: Status| !one_column && view.is_aside(s);
    let n_aside = statuses.iter().filter(|s| aside(**s)).count();
    let open: Vec<Status> = statuses.iter().copied().filter(|s| !aside(*s)).collect();
    let dragged = plugin.ui.resize;
    let mut resize = None;
    let shares: Vec<f32> = open
        .iter()
        .map(|s| match dragged {
            Some(Resize::Widths(w)) => w[place(*s)],
            _ => view.width(*s),
        })
        .collect();
    let room =
        ui.available_width() - gap * (statuses.len() as f32 - 1.0) - STRIP_W * n_aside as f32;
    // Narrow pages show one column (see ONE_COLUMN_BELOW), so columns stay usable.
    let widths = share_room(&shares, room, MIN_DRAGGED);
    // Where each column (or strip) ended up, for the edges between them.
    let mut placed: Vec<egui::Rect> = Vec::with_capacity(statuses.len());
    // How far down each one is drawn: a column with few cards is shorter than its place.
    let mut bottoms: Vec<f32> = Vec::with_capacity(statuses.len());
    let col_h = ui.available_height();
    ui.horizontal_top(|ui| {
        for &status in &statuses {
            if aside(status) {
                let cards = board.column(status, view.sort(status), &shown);
                let rect = strip(ui, p, &lk, status, &cards, col_h, &mut actions);
                for t in cards {
                    glide.in_strip(t.id, rect);
                }
                placed.push(rect);
                bottoms.push(rect.bottom());
                continue;
            }
            let col_w = open
                .iter()
                .position(|s| *s == status)
                .map_or(MIN_DRAGGED, |i| widths[i]);
            let column = ui.allocate_ui_with_layout(
                egui::vec2(col_w, col_h),
                Layout::top_down_justified(Align::Min),
                |col| {
                    col.set_width(col_w);
                    let frame = Frame::new()
                        .fill(lk.columns[place(status)])
                        .stroke(Stroke::new(1.0, lk.line))
                        .corner_radius(p.corner.column)
                        .inner_margin(Margin::symmetric(p.style.column_pad, 12));
                    let sort = view.sort(status);
                    let folded = view.collapsed(status);
                    let cards = board.column(status, sort, &shown);
                    // Like egui's dnd_drop_zone, but keeps the board's colours while dragging.
                    let mut back_of = theme::Back::new(col, frame);
                    let mut prepared = back_of.frame().begin(col);
                    // Folded: how much of its cards shows, and how much there is.
                    let mut fold_sizes: Option<(f32, f32)> = None;
                    let (back, head);
                    {
                        let ui = &mut prepared.content_ui;
                        back = ui.painter().add(egui::Shape::Noop);
                        // Done opened fills the page. Folded it is only as tall as its few
                        // cards (T-60), and the others always follow their cards (T-191).
                        if can_fold(status) && !folded {
                            ui.set_min_height(ui.available_height().max(200.0));
                        }
                        // Below its buttons, so they get their own clicks.
                        if !one_column && top_bar(ui, p, status) {
                            actions.push(Action::Aside(status, true));
                        }
                        let row = ui.horizontal(|ui| {
                            // A column with a bar in its colour needs no dot of it.
                            if !matches!(p.style.column, ColumnHead::Bar { .. }) {
                                let size = egui::vec2(8.0, 8.0);
                                let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                                ui.painter().circle_filled(
                                    r.center(),
                                    4.0,
                                    status_color(p, status),
                                );
                            }
                            let label = |text| egui::Label::new(text).selectable(false);
                            let name = RichText::new(status.label());
                            ui.add(label(match p.style.column_title {
                                Some(size) => name.size(size).title(p),
                                None => name.bold(p),
                            }));
                            count_label(ui, p, status, cards.len());
                            if let Some(id) = waiting_badge(ui, p, status, &cards, selected) {
                                actions.push(Action::Open(id));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // ⌃/⌄ folds Done to its first cards (T-60).
                                if can_fold(status) {
                                    let dir = if folded { Dir::Down } else { Dir::Up };
                                    let b = icon_button(ui, p, dir).on_hover_text(if folded {
                                        "Show all cards in this column"
                                    } else {
                                        "Fold this column: show only the first cards"
                                    });
                                    if b.clicked() {
                                        actions.push(Action::Fold(status, !folded));
                                    }
                                }
                                // A small text button, so it fits narrow columns too.
                                // Done has one more button (archive), so it runs out sooner.
                                let can_archive = status == Status::Done && !cards.is_empty();
                                let room = match (can_archive, p.style.column_title) {
                                    (true, None) => 172.0,
                                    (true, Some(_)) => 200.0,
                                    (false, _) => 120.0,
                                };
                                let text = if ui.available_width() < room {
                                    "⇅".to_owned()
                                } else {
                                    format!("{} ⏷", sort.label(status))
                                };
                                let btn =
                                    small_button(ui, p, &text).on_hover_text("Sort this column");
                                let mut s = sort;
                                egui::Popup::menu(&btn).show(|ui| {
                                    for x in Sort::ALL {
                                        ui.selectable_value(&mut s, x, x.label(status));
                                    }
                                });
                                if s != sort {
                                    actions.push(Action::Sort(status, s));
                                }
                                if !cards.is_empty() {
                                    let key = egui::Id::unique(("tasks-copy-col", status));
                                    let text = if just_copied(ui, key) { "✓" } else { "⧉" };
                                    let all = match cards.len() {
                                        1 => "the card".to_owned(),
                                        n => format!("all {n} cards"),
                                    };
                                    let b = small_button(ui, p, text).on_hover_text(format!(
                                        "Copy {all} in this column for Claude, ready to paste"
                                    ));
                                    if b.clicked() {
                                        copy(ui, key, claude_prompt(&cards));
                                    }
                                    if can_archive {
                                        // Closer to its neighbour, away from the count.
                                        ui.add_space(-6.0);
                                        let b = painted_button(ui, p, |painter, c, color| {
                                            crate::archive_ui::box_icon(painter, c, 13.0, color);
                                        })
                                        .on_hover_text(format!("Archive {all} in this column"));
                                        if b.clicked() {
                                            let ids = cards.iter().map(|t| t.id).collect();
                                            actions.push(Action::Archive(ids));
                                        }
                                    }
                                }
                            });
                        });
                        head = row.response.rect.bottom() + 6.0;
                        if p.style.column != ColumnHead::Plain {
                            ui.add_space(8.0);
                        }
                        ui.add_space(2.0);
                        let on = view.board.as_deref().filter(|_| !view.filter.is_empty());
                        let hidden = on.map_or(0, |b| board.hidden_by(b, status, &view.filter));
                        hidden_note(ui, p, hidden, &mut actions);
                        // "142 archived" in Done's bottom right corner (T-159).
                        let archived = if status == Status::Done { archived } else { 0 };
                        // In a wide window the card is seen in Done, right beside.
                        let last = latest.last_of(board, &key, status, &cards);
                        let last = last.filter(|_| one_column && hidden == 0);
                        let no_cards = |ui: &mut egui::Ui, actions: &mut Vec<Action>| {
                            if let Some(t) = last {
                                if finished::last_card(ui, p, t) {
                                    actions.push(Action::SeeDone(t.id));
                                }
                            } else if let Some(text) = why_no_cards(board, view, status, &cards) {
                                ui.label(RichText::new(text).color(p.muted));
                            }
                        };
                        let line = (status == Status::Done && sort == Sort::Finished)
                            .then(|| latest.line(&cards))
                            .flatten();
                        if folded {
                            no_cards(ui, &mut actions);
                            if cards.is_empty() && archived > 0 {
                                let row = egui::vec2(ui.available_width(), ARCHIVED_H);
                                let (row, _) = ui.allocate_exact_size(row, Sense::hover());
                                if crate::archive_ui::link(ui, p, row, archived) {
                                    actions.push(Action::OpenArchive);
                                }
                            }
                            if !cards.is_empty() {
                                let h = match dragged {
                                    Some(Resize::Fold(s, h)) if s == status => h,
                                    _ => view.fold_height(status),
                                };
                                // Room for the row with the arrow below.
                                let room = ui.available_height()
                                    - ARCHIVED_H
                                    - ui.spacing().item_spacing.y;
                                let out = ScrollArea::vertical()
                                    .id_salt(("tasks-fold-col", status))
                                    .max_height(h.min(room).max(*FOLD_RANGE.start()))
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        card_list(
                                            ui,
                                            p,
                                            &lk,
                                            board,
                                            view,
                                            &cards,
                                            selected,
                                            Kept::Now(status, &mut glide, line),
                                            &mut actions,
                                        );
                                    });
                                fold_sizes = Some((out.inner_rect.height(), out.content_size.y));
                                let (row, open) = fold_footer(ui, p, &lk, status, &out);
                                if open {
                                    actions.push(Action::Fold(status, false));
                                }
                                if archived > 0 && crate::archive_ui::link(ui, p, row, archived) {
                                    actions.push(Action::OpenArchive);
                                }
                            }
                        } else {
                            let mut room = ui.available_height();
                            if archived > 0 {
                                room -= ARCHIVED_H + ui.spacing().item_spacing.y;
                            }
                            ScrollArea::vertical()
                                .id_salt(("tasks-col", status))
                                .max_height(room)
                                .auto_shrink([false, !can_fold(status)])
                                .show(ui, |ui| {
                                    if cards.is_empty() {
                                        ui.set_min_height(EMPTY_H);
                                    }
                                    card_list(
                                        ui,
                                        p,
                                        &lk,
                                        board,
                                        view,
                                        &cards,
                                        selected,
                                        Kept::Now(status, &mut glide, line),
                                        &mut actions,
                                    );
                                    no_cards(ui, &mut actions);
                                });
                            if archived > 0 {
                                let row = egui::vec2(ui.available_width(), ARCHIVED_H);
                                let (row, _) = ui.allocate_exact_size(row, Sense::hover());
                                if crate::archive_ui::link(ui, p, row, archived) {
                                    actions.push(Action::OpenArchive);
                                }
                            }
                        }
                    }
                    let response = prepared.allocate_space(col);
                    // A card can be let go anywhere below a short column too (T-191).
                    let drop =
                        egui::DragAndDrop::has_payload_of_type::<u64>(col.ctx()).then(|| {
                            let lane = egui::vec2(col_w, col_h.max(response.rect.height()));
                            col.interact(
                                egui::Rect::from_min_size(response.rect.min, lane),
                                egui::Id::unique(("tasks-column-drop", status)),
                                Sense::hover(),
                            )
                        });
                    if drop.as_ref().is_some_and(egui::Response::contains_pointer) {
                        back_of.stroke(Stroke::new(1.5, p.accent));
                    }
                    back_of.paint(col, p, response.rect);
                    let band = theme::column_back(p, response.rect, head, status_color(p, status));
                    col.painter().set(back, band);
                    if let Some(id) = drop.and_then(|d| d.dnd_release_payload::<u64>()) {
                        actions.push(Action::Drop(*id, status));
                    }
                    if let Some((h, all)) = fold_sizes {
                        let change = fold_edge(col, p, status, response.rect, h, all);
                        match change {
                            Edge::Moved(h) => resize = Some(Resize::Fold(status, h)),
                            Edge::LetGo => actions.extend(dragged.map(Action::Resized)),
                            Edge::Reset => actions.push(Action::ResetFold(status)),
                            Edge::Still => {}
                        }
                    }
                    response.rect.bottom()
                },
            );
            bottoms.push(column.inner);
            placed.push(egui::Rect::from_min_size(
                column.response.rect.min,
                egui::vec2(col_w, col_h),
            ));
        }
    });

    // The edges between columns: each one moves room between the nearest open columns
    // on its left and right (a slim strip keeps its width).
    for i in 1..placed.len() {
        let left = statuses[..i].iter().rev().find(|s| !aside(**s));
        let right = statuses[i..].iter().find(|s| !aside(**s));
        let (Some(left), Some(right)) = (left, right) else {
            continue;
        };
        // As tall as the taller of its two columns, not the whole page (T-225).
        let between = egui::Rect::from_min_max(
            placed[i - 1].right_top(),
            egui::pos2(placed[i].left(), bottoms[i - 1].max(bottoms[i])),
        );
        match column_edge(ui, p, i, between) {
            Edge::Moved(by) => {
                let at = |s: &Status| open.iter().position(|o| o == s).unwrap_or(0);
                let (l, r) = (at(left), at(right));
                let mut px = widths.clone();
                let both = px[l] + px[r];
                let min = MIN_DRAGGED.min(both / 2.0);
                let new = (px[l] + by).clamp(min, both - min);
                if (new - px[l]).abs() < 0.5 {
                    // Not moved, or no room to move: don't touch what is remembered.
                    resize = dragged;
                    continue;
                }
                px[l] = new;
                px[r] = both - px[l];
                // Back to shares of the same total, so columns set aside keep theirs.
                let scale = shares.iter().sum::<f32>() / px.iter().sum::<f32>().max(1.0);
                let mut all = Status::ALL.map(|s| view.width(s));
                for (s, px) in open.iter().zip(&px) {
                    all[place(*s)] = px * scale;
                }
                resize = Some(Resize::Widths(all));
            }
            Edge::LetGo => actions.extend(dragged.map(Action::Resized)),
            Edge::Reset => actions.push(Action::ResetWidths),
            Edge::Still => {}
        }
    }
    if resize.is_some() {
        // The new size shows in the next frame, also when the mouse stops here.
        ui.ctx().request_repaint();
    }

    // Moved cards on their way, above the columns they pass.
    let page = placed.iter().fold(egui::Rect::NOTHING, |a, r| a.union(*r));
    for f in glide.flights() {
        let Some(t) = board.get(f.id) else { continue };
        let c = CardInfo {
            selected: selected == Some(t.id),
            conflict: board.has_conflict(t),
            old: false,
            mark: None,
            glow: glide.glow(t.id),
            struck: glide.struck(t.id),
        };
        let open = p.on_open_card();
        let p = if c.selected { &open } else { p };
        let room = egui::Rect::from_min_size(f.at, egui::vec2(f.width, f32::INFINITY));
        let mut fly = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("tasks-card-flies", t.id))
                .max_rect(room)
                .layout(Layout::top_down_justified(Align::Min)),
        );
        fly.set_clip_rect(
            ui.clip_rect()
                .intersect(page.expand2(egui::vec2(24.0, 4.0))),
        );
        card_face(&mut fly, p, &lk, board, view, t, c, false, f.opacity);
    }

    if let Some(at) = seen {
        plugin.view.update(|v| v.done_seen.insert(key, at));
        glide.same_view(plugin.view.generation());
    }
    plugin.ui.finished = latest;
    plugin.ui.glide = glide;
    plugin.ui.resize = resize;
    plugin.ui.column = column;
    for a in actions {
        match a {
            Action::Select(id) => {
                plugin.ui.selected = if selected == Some(id) { None } else { Some(id) };
            }
            Action::Open(id) => plugin.ui.selected = Some(id),
            Action::SeeDone(id) => {
                plugin.ui.column = Status::Done;
                plugin.ui.glide.reveal(id);
            }
            Action::Drop(id, status) => {
                let lifted = card_key(id).with("lifted");
                if let Some(rect) = ui.ctx().data(|d| d.get_temp(lifted)) {
                    plugin.ui.glide.let_go(id, rect);
                }
                if move_card(plugin, id, status)
                    && status == Status::Done
                    && plugin.view.get().done_sound
                {
                    crate::sound::click();
                }
                // Not one frame with the card back where it was taken.
                ui.ctx().request_discard("a card was dropped");
            }
            Action::Move(id, status) => {
                move_card(plugin, id, status);
            }
            Action::Priority(id, to) => {
                set_priority(plugin, id, to);
            }
            Action::Tag(tag, add) => plugin.view.update(|v| {
                if add {
                    v.toggle_tag(&tag);
                } else {
                    v.click_tag(&tag);
                }
            }),
            Action::ClearFilter => plugin.view.update(|v| v.filter.clear()),
            // Only on the Older versions page, which does it itself.
            Action::Restore(_) => {}
            Action::Sort(s, sort) => plugin.view.update(|v| v.set_sort(s, sort)),
            Action::Fold(s, c) => plugin.view.update(|v| v.set_collapsed(s, c)),
            Action::Aside(s, c) => plugin.view.update(|v| v.set_aside(s, c)),
            Action::Resized(Resize::Widths(w)) => plugin.view.update(|v| {
                for s in Status::ALL {
                    v.set_width(s, Some(w[place(s)]));
                }
            }),
            Action::Resized(Resize::Fold(s, h)) => {
                plugin.view.update(|v| v.set_fold_height(s, Some(h)));
            }
            Action::ResetWidths => plugin.view.update(|v| v.widths = [None; 3]),
            Action::ResetFold(s) => plugin.view.update(|v| v.set_fold_height(s, None)),
            Action::OpenArchive => {
                plugin.ui.archive_open = true;
                plugin.ui.archive_search.clear();
                plugin.ui.archive_only = None;
            }
            Action::Archive(ids) => crate::safety_ui::archive(plugin, ui.ctx(), ids),
            Action::Delete(id) => {
                let r = crate::safety_ui::Removal::Task(id);
                plugin.ui.safety.request(r);
            }
            Action::Answer(id) => {
                plugin.ui.selected = Some(id);
                plugin.ui.answer = Some(id);
            }
            Action::Answered(id) => crate::safety_ui::answered(plugin, ui.ctx(), id),
            Action::ToBoard(id, to) => crate::safety_ui::move_to_board(plugin, ui.ctx(), id, &to),
            Action::TagColor(tag, c) => plugin.store.update(|b| b.set_tag_color(&tag, c)),
        }
    }
}

/// Returns whether it was somewhere else. Ctrl+Z takes it back.
pub(crate) fn move_card(plugin: &mut TasksPlugin, id: u64, to: Status) -> bool {
    let from = plugin.store.update(|b| {
        let t = b.get_mut(id).filter(|t| t.status != to)?;
        let from = t.status;
        t.set_status(to);
        t.touch();
        Some(from)
    });
    if let Some(from) = from {
        plugin.ui.safety.record_move(id, from, to);
    }
    from.is_some()
}

/// Returns whether it had another one. Ctrl+Z takes it back.
pub(crate) fn set_priority(plugin: &mut TasksPlugin, id: u64, to: Priority) -> bool {
    let from = plugin.store.update(|b| {
        let t = b.get_mut(id).filter(|t| t.priority != to)?;
        let from = std::mem::replace(&mut t.priority, to);
        t.touch();
        Some(from)
    });
    if let Some(from) = from {
        plugin.ui.safety.record_priority(id, from, to);
    }
    from.is_some()
}

#[derive(Clone, Copy)]
pub(crate) struct CardInfo<'a> {
    pub selected: bool,
    pub conflict: bool,
    /// Not a task on the board: in an older version of it (T-178), or a task being
    /// typed (T-200).
    pub old: bool,
    pub mark: Option<&'a Mark>,
    /// Just moved: how strongly it glows, from 0 to 1 (T-197).
    pub glow: f32,
    /// How much of the line through a finished task's title is drawn, from 0 to 1 (T-257).
    pub struck: f32,
}

/// What restoring an older version does to a task, shown on its card (T-178). Such a card
/// can be chosen, and restored alone (T-253).
pub(crate) struct Mark {
    pub text: &'static str,
    /// What changes, in full.
    pub details: String,
    /// The same, short enough for the card.
    pub brief: String,
    /// The task's number in the older version.
    pub was: u64,
}

/// Which board a list of cards is from.
pub(crate) enum Kept<'a> {
    /// The open one: this column, with cards that glide when they are moved.
    /// Above the card with that number is the line between new and seen (T-257).
    Now(Status, &'a mut Glide, Option<u64>),
    /// An older version, with these marks. Only marked cards can be clicked.
    Old(&'a HashMap<u64, Mark>),
}

/// The cards of a column, inside its scroll area. Cards scrolled out of sight only take
/// up their room, so a column with hundreds of cards costs no more than a short one.
#[allow(clippy::too_many_arguments)]
pub(crate) fn card_list(
    ui: &mut egui::Ui,
    p: &Palette,
    lk: &BoardColors,
    board: &Board,
    view: &View,
    cards: &[&Task],
    selected: Option<u64>,
    mut kept: Kept,
    actions: &mut Vec<Action>,
) {
    let seen = ui.clip_rect();
    let width = ui.available_width();
    let gap = ui.spacing().item_spacing.y;
    let start = ui.cursor().top();
    // A guess for cards that were never drawn: as tall as the one above.
    let mut height = 84.0;
    for t in cards {
        if matches!(kept, Kept::Now(_, _, line) if line == Some(t.id)) {
            finished::seen_line(ui, p);
        }
        let id = card_id(t);
        let size_id = id.with("size");
        let known = ui.ctx().data(|d| d.get_temp::<egui::Vec2>(size_id));
        let top = ui.cursor().top();
        let guess = known.map_or(height, |k| k.y);
        let slot = egui::pos2(ui.cursor().left(), top);
        if let Kept::Now(_, glide, _) = &mut kept {
            if glide.revealed(t.id) {
                let card = egui::Rect::from_min_size(slot, egui::vec2(width, guess));
                ui.scroll_to_rect(card.expand(8.0), None);
            }
        }
        let (way, glow, struck) = match &mut kept {
            Kept::Now(_, glide, _) => {
                let slot = egui::Rect::from_min_size(slot, egui::vec2(width, guess));
                let way = glide.card(t.id, slot, seen.y_range());
                (way, glide.glow(t.id), glide.struck(t.id))
            }
            Kept::Old(_) => (Way::Still, 0.0, 1.0),
        };
        let off = match way {
            Way::Off(by) => by,
            Way::Still | Way::Flies => egui::Vec2::ZERO,
        };
        // Above the visible part only a size that is certain will do, or the cards on
        // screen would jump when it turns out wrong.
        let certain = known.is_some_and(|k| (k.x - width).abs() < 0.5);
        let drawn = top + off.y;
        let hidden = drawn > seen.bottom() || (certain && drawn + guess < seen.top());
        if hidden && !ui.ctx().is_being_dragged(id) {
            ui.allocate_space(egui::vec2(width, guess));
            continue;
        }
        let c = CardInfo {
            selected: selected == Some(t.id),
            conflict: board.has_conflict(t),
            old: matches!(kept, Kept::Old(_)),
            mark: match kept {
                Kept::Old(marks) => marks.get(&t.id),
                Kept::Now(..) => None,
            },
            glow,
            struck,
        };
        if way == Way::Still {
            card(ui, p, lk, board, view, t, c, actions);
            height = ui.cursor().top() - top - gap;
        } else {
            // Its room is where it will be; it is drawn on its way there.
            let mut at =
                egui::UiBuilder::new().max_rect(ui.available_rect_before_wrap().translate(off));
            if way == Way::Flies {
                at = at.invisible();
            }
            let mut moving = ui.new_child(at);
            card(&mut moving, p, lk, board, view, t, c, actions);
            height = moving.cursor().top() - drawn - gap;
            ui.allocate_space(egui::vec2(width, height));
        }
        ui.ctx()
            .data_mut(|d| d.insert_temp(size_id, egui::vec2(width, height)));
    }
    if let Kept::Now(status, glide, _) = kept {
        let extra = glide.column(status, ui.cursor().top() - start) - gap;
        if extra > 0.0 {
            ui.allocate_space(egui::vec2(width, extra));
        }
    }
    hubba_core::focus::follow(ui);
}

/// What happened to an edge that can be dragged.
enum Edge {
    Still,
    /// Dragged: for an edge between columns how far, for a folded column its new height,
    /// for the task panel its new width.
    Moved(f32),
    LetGo,
    /// Double-clicked.
    Reset,
}

/// Paints an edge while it is pointed at or dragged, and tells what the person did.
fn edge(
    ui: &egui::Ui,
    p: &Palette,
    r: &egui::Response,
    line: egui::Rect,
    cursor: egui::CursorIcon,
    moved: impl FnOnce(egui::Pos2) -> f32,
) -> Edge {
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(cursor);
        ui.painter()
            .rect_filled(line, CornerRadius::same(1), p.accent);
    }
    if r.double_clicked() {
        Edge::Reset
    } else if r.drag_stopped() {
        Edge::LetGo
    } else if let (true, Some(pos)) = (r.dragged(), r.interact_pointer_pos()) {
        Edge::Moved(moved(pos))
    } else {
        Edge::Still
    }
}

/// The edge between two columns (`between` = the gap, as tall as they are): drag it to
/// give one of them more room (T-176).
fn column_edge(ui: &egui::Ui, p: &Palette, i: usize, between: egui::Rect) -> Edge {
    let r = ui
        .interact(
            between.expand2(egui::vec2(3.0, 0.0)),
            egui::Id::unique(("tasks-column-edge", i)),
            Sense::click_and_drag(),
        )
        .on_hover_text("Drag to resize · double-click: all columns as wide");
    let x = between.center().x;
    let line = egui::Rect::from_center_size(between.center(), egui::vec2(3.0, between.height()));
    edge(ui, p, &r, line, egui::CursorIcon::ResizeHorizontal, |pos| {
        pos.x - x
    })
}

/// The left edge of the open task's panel: drag it to choose how wide it is (T-239).
fn panel_edge(ui: &egui::Ui, p: &Palette, panel: egui::Rect) -> Edge {
    let x = panel.left();
    let r = ui
        .interact(
            egui::Rect::from_x_y_ranges(x - 5.0..=x + 5.0, panel.y_range()),
            egui::Id::unique("tasks-panel-edge"),
            Sense::click_and_drag(),
        )
        .on_hover_text("Drag to resize · double-click: the usual width");
    let line = egui::Rect::from_x_y_ranges(x - 1.5..=x + 1.5, panel.y_range());
    edge(ui, p, &r, line, egui::CursorIcon::ResizeHorizontal, |pos| {
        panel.right() - pos.x
    })
}

/// Lets the person drag the task panel's edge. `dragged` is what the last frame said, and
/// `most` what there is room for.
fn size_panel(
    plugin: &mut TasksPlugin,
    ui: &egui::Ui,
    p: &Palette,
    panel: egui::Rect,
    dragged: Option<f32>,
    most: f32,
) {
    match panel_edge(ui, p, panel) {
        Edge::Moved(to) => {
            let to = to.clamp(PANEL_RANGE.start().min(most), most);
            // Not moved, or no room to move: don't touch what is remembered.
            plugin.ui.panel = if (to - panel.width()).abs() < 0.5 {
                dragged
            } else {
                ui.ctx().request_repaint();
                Some(to)
            };
        }
        Edge::LetGo if dragged.is_some() => {
            plugin.view.update(|v| v.set_panel_width(dragged));
        }
        Edge::Reset => plugin.view.update(|v| v.set_panel_width(None)),
        Edge::LetGo | Edge::Still => {}
    }
}

/// The bottom edge of a folded column: drag it to choose how much shows (T-176). Its
/// cards take up `shown` now and would need `all`.
fn fold_edge(
    ui: &egui::Ui,
    p: &Palette,
    status: Status,
    column: egui::Rect,
    shown: f32,
    all: f32,
) -> Edge {
    let min = *FOLD_RANGE.start();
    let bottom = column.bottom();
    let r = ui
        .interact(
            egui::Rect::from_x_y_ranges(column.x_range(), bottom - 5.0..=bottom + 5.0),
            egui::Id::unique(("tasks-fold-edge", status)),
            Sense::click_and_drag(),
        )
        .on_hover_text("Drag to show more or fewer cards · double-click: the usual height");
    let line =
        egui::Rect::from_x_y_ranges(column.x_range().shrink(10.0), bottom - 1.5..=bottom + 1.5);
    edge(ui, p, &r, line, egui::CursorIcon::ResizeVertical, |pos| {
        (shown + pos.y - bottom).clamp(min, all.max(min))
    })
}

/// A column's top bar: a click makes the column a slim strip (T-176). Call it before
/// drawing what is in the bar. Returns true when clicked.
fn top_bar(ui: &egui::Ui, p: &Palette, status: Status) -> bool {
    let inside = ui.max_rect();
    let bar = egui::Rect::from_min_max(
        inside.min - egui::vec2(12.0, 12.0),
        egui::pos2(
            inside.right() + 12.0,
            inside.top() + ui.spacing().interact_size.y + 12.0,
        ),
    );
    let r = ui
        .interact(
            bar,
            egui::Id::unique(("tasks-column-bar", status)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Click to make this column a slim strip");
    if r.hovered() {
        ui.painter().rect_filled(
            bar.shrink(4.0),
            p.corner.button,
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    r.clicked()
}

/// Height of the row with "142 archived" under Done's cards.
const ARCHIVED_H: f32 = 16.0;

/// Room for cards in a column without any: about one card, so it still looks like a place
/// to drop one.
const EMPTY_H: f32 = 84.0;

/// Width of a column set aside as a slim strip.
const STRIP_W: f32 = 40.0;

#[derive(Clone, Copy)]
enum Dir {
    Up,
    Down,
    Left,
}

/// A thin painted chevron (crisp at any scale, needs no font glyph).
fn chevron(painter: &egui::Painter, c: egui::Pos2, dir: Dir, s: f32, color: Color32) {
    use egui::vec2;
    let h = s * 0.5;
    let pts = match dir {
        Dir::Down => [vec2(-s, -h), vec2(0.0, h), vec2(s, -h)],
        Dir::Up => [vec2(-s, h), vec2(0.0, -h), vec2(s, h)],
        Dir::Left => [vec2(h, -s), vec2(-h, 0.0), vec2(h, s)],
    };
    let pts = pts.iter().map(|v| c + *v).collect();
    painter.add(egui::Shape::line(pts, Stroke::new(1.5, color)));
}

/// A small chevron button for column headers, plain until hovered.
fn icon_button(ui: &mut egui::Ui, p: &Palette, dir: Dir) -> egui::Response {
    painted_button(ui, p, |painter, c, color| {
        chevron(painter, c, dir, 3.5, color);
    })
}

/// A small button with a painted icon, plain until hovered.
fn painted_button(
    ui: &mut egui::Ui,
    p: &Palette,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter()
            .rect_filled(r, p.corner.small, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let c = if resp.hovered() {
        p.text
    } else {
        soft(p.muted, p.detail.tools)
    };
    paint(ui.painter(), r.center(), c);
    resp
}

/// A column set aside (T-60): a slim strip with its dot, name and count written
/// downwards. A click brings the column back; cards can still be dropped on it.
/// Returns where it is.
fn strip(
    ui: &mut egui::Ui,
    p: &Palette,
    lk: &BoardColors,
    status: Status,
    cards: &[&Task],
    h: f32,
    actions: &mut Vec<Action>,
) -> egui::Rect {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(STRIP_W, h), Sense::click());
    let (count, waiting) = (cards.len(), waiting_in(cards));
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if waiting > 0 {
            format!("{}. Show this column again", waiting_text(waiting))
        } else {
            "Show this column again".to_owned()
        });
    let dropping =
        egui::DragAndDrop::has_payload_of_type::<u64>(ui.ctx()) && resp.contains_pointer();
    let stroke = if dropping {
        Stroke::new(1.5, p.accent)
    } else if resp.hovered() {
        Stroke::new(1.0, p.muted)
    } else {
        Stroke::new(1.0, p.line)
    };
    let painter = ui.painter();
    let fill = if resp.hovered() {
        lk.card
    } else {
        lk.columns[place(status)]
    };
    let frame = Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(p.corner.column);
    painter.add(p.pane(&frame, rect));
    let cx = rect.center().x;
    painter.circle_filled(
        egui::pos2(cx, rect.top() + 22.0),
        4.0,
        status_color(p, status),
    );
    let font = egui::FontId::proportional(p.size.item);
    let galley = painter.layout_no_wrap(format!("{}   {count}", status.label()), font, p.text);
    // Turned a quarter clockwise around its top-left corner: the text runs down and
    // its height lies to the left of that corner.
    let corner = egui::pos2(cx + galley.size().y / 2.0, rect.top() + 40.0);
    painter.add(
        egui::epaint::TextShape::new(corner, galley, p.text)
            .with_angle(std::f32::consts::FRAC_PI_2),
    );
    if waiting > 0 {
        painter.circle_filled(egui::pos2(cx, rect.bottom() - 42.0), 5.0, p.warning);
    }
    let c = if resp.hovered() {
        p.text
    } else {
        soft(p.muted, p.detail.tools)
    };
    chevron(
        painter,
        egui::pos2(cx, rect.bottom() - 20.0),
        Dir::Left,
        3.5,
        c,
    );
    if resp.clicked() {
        actions.push(Action::Aside(status, false));
    }
    if let Some(id) = resp.dnd_release_payload::<u64>() {
        actions.push(Action::Drop(*id, status));
    }
    rect
}

/// Under a folded column's cards: the cards fade into the column, then a small ⌄.
/// Clicking the faded part or the arrow opens the column. Returns the arrow's row and
/// true on a click.
fn fold_footer(
    ui: &mut egui::Ui,
    p: &Palette,
    lk: &BoardColors,
    status: Status,
    out: &egui::scroll_area::ScrollAreaOutput<()>,
) -> (egui::Rect, bool) {
    let shown = out.inner_rect;
    // Scrolled to the end nothing is hidden below, so the last card is not faded.
    let cut = out.content_size.y - out.state.clamped_offset().y > shown.height() + 1.0;
    let mut clicked = false;
    if cut {
        let fade = egui::Rect::from_min_max(
            egui::pos2(shown.min.x, shown.max.y - (shown.height() * 0.4).min(80.0)),
            shown.max,
        );
        ui.painter().add(p.fade(fade, lk.columns[place(status)]));
        clicked |= ui
            .interact(
                fade,
                egui::Id::unique(("tasks-fold-fade", status)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
    }
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Show all cards in this column");
    let c = if resp.hovered() {
        p.text
    } else {
        soft(p.muted, p.detail.tools)
    };
    chevron(ui.painter(), r.center(), Dir::Down, 5.0, c);
    (r, clicked || resp.clicked())
}

/// The narrowest a board column should get.
const MIN_COLUMN: f32 = 240.0;
/// The narrowest it can be dragged: its name and buttons still fit.
const MIN_DRAGGED: f32 = 228.0;
/// Page narrower than this: one column at a time, with ‹ › to switch.
/// The app's sidebar turns into icons above this width (T-62).
pub const ONE_COLUMN_BELOW: f32 = 3.0 * MIN_COLUMN + 100.0;
/// Page narrower than this: the task panel slides in over the board.
const OVERLAY_PANEL_BELOW: f32 = ONE_COLUMN_BELOW + 320.0;
/// How wide the panel over the board is until someone drags its edge.
const OVERLAY_PANEL: f32 = 420.0;

const COPY_HINT: &str = "Copy for Claude: the task number, title and description with \
                         \"Lös …, hör av dig om du behöver input\", ready to paste";

/// Name of the task panel's help in [`View::help_seen`].
const HELP_TASK: &str = "task";

/// A small text button for column headers: plain until the mouse is over it, then a
/// soft background, brighter text and a hand cursor, so it's clear it can be pressed.
fn small_button(ui: &mut egui::Ui, p: &Palette, text: &str) -> egui::Response {
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let color = if hovered {
        p.text
    } else {
        soft(p.muted, p.detail.tools)
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(p.size.note).color(color))
            .frame_when_inactive(false)
            .corner_radius(p.corner.small),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Put `text` on the clipboard and remember when, so the button can say "Copied".
pub(crate) fn copy(ui: &egui::Ui, key: egui::Id, text: String) {
    ui.ctx().copy_text(text);
    let now = ui.input(|i| i.time);
    ui.ctx().data_mut(|d| d.insert_temp(key, now));
}

/// True for 1.5 s after [`copy`] with the same key.
fn just_copied(ui: &egui::Ui, key: egui::Id) -> bool {
    just_copied_for(ui, key, 1.5)
}

/// True for `secs` seconds after [`copy`] with the same key. Asks for one redraw when
/// that time is up, so the "Copied" goes away by itself.
pub(crate) fn just_copied_for(ui: &egui::Ui, key: egui::Id, secs: f64) -> bool {
    let now = ui.input(|i| i.time);
    match ui.ctx().data(|d| d.get_temp::<f64>(key)) {
        Some(t) if now - t < secs => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(secs - (now - t)));
            true
        }
        _ => false,
    }
}

fn card_id(t: &Task) -> egui::Id {
    card_key(t.id)
}

pub(crate) fn card_key(task: u64) -> egui::Id {
    egui::Id::unique(("hubba-task-card", task))
}

/// Where the clickable parts of a card ended up.
pub(crate) struct CardParts {
    /// The task number ("T-12"): click copies the task for Claude.
    key: egui::Rect,
    /// Each tag chip.
    chips: Vec<(egui::Rect, String)>,
    /// "Answer" and "Already answered", under an AI's question (T-241, T-267).
    answer: Option<[egui::Rect; 2]>,
    /// "Restore only this", on the chosen card of an older version (T-253).
    restore: Option<egui::Rect>,
}

/// The number of the open task, on its card and in the panel, as the theme shows it.
fn open_number(ui: &mut egui::Ui, p: &Palette, number: RichText) {
    ui.spacing_mut().item_spacing.x = 5.0;
    let number = number.number(p);
    let mark = |ui: &mut egui::Ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
        (ui.painter().clone(), r.center())
    };
    match p.style.open_number {
        OpenNumber::Plain => {
            ui.label(number.color(p.muted));
        }
        OpenNumber::Accent => {
            ui.label(number.color(p.accent));
        }
        OpenNumber::Dot => {
            let (painter, at) = mark(ui);
            painter.circle_filled(at, 3.0, p.accent);
            ui.label(number.color(p.accent));
        }
        OpenNumber::Diamond => {
            ui.label(number.color(p.accent));
            let (painter, at) = mark(ui);
            theme::diamond(&painter, at, 4.0, p.accent);
        }
        OpenNumber::Label => {
            theme::badge(ui, p, number.color(p.on_fill), p.accent);
        }
    }
}

/// How many cards a column has, beside its name.
fn count_label(ui: &mut egui::Ui, p: &Palette, status: Status, n: usize) {
    let text = RichText::new(n.to_string());
    let color = status_color(p, status);
    let seen = p.detail.counts;
    let fill = match p.style.count {
        Count::Plain | Count::Italic => {
            let text = if p.style.count == Count::Italic {
                let text = text.size(p.size.group).italic(p);
                text.color(soft(color, seen))
            } else {
                text.color(soft(p.muted, seen))
            };
            ui.add(egui::Label::new(text).selectable(false));
            return;
        }
        Count::Badge => color.gamma_multiply(0.14 * seen),
        Count::Light => Color32::from_white_alpha(168),
        Count::Disc => soft(color, seen),
    };
    let text = text.size(p.size.small).bold(p);
    if p.style.count == Count::Disc && n < 100 {
        let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 10.0, fill);
        let font = p.bold_font(p.size.small);
        let middle = egui::Align2::CENTER_CENTER;
        ui.painter()
            .text(r.center(), middle, n.to_string(), font, p.on_fill);
        return;
    }
    let text = text.color(if p.style.count == Count::Disc {
        p.on_fill
    } else {
        soft(color, seen)
    });
    theme::badge(ui, p, text, fill);
}

/// How many of these cards wait for the person (T-196).
fn waiting_in(cards: &[&Task]) -> usize {
    cards.iter().filter(|t| t.waiting().is_some()).count()
}

fn waiting_text(n: usize) -> String {
    format!("{n} waiting for you")
}

/// The task a click on "2 waiting for you" opens: the first that waits, or the one after
/// the open task, so clicking again goes through them all.
fn next_waiting(cards: &[&Task], open: Option<u64>) -> Option<u64> {
    let ids: Vec<u64> = cards
        .iter()
        .filter(|t| t.waiting().is_some())
        .map(|t| t.id)
        .collect();
    let at = ids.iter().position(|id| Some(*id) == open);
    ids.get(at.map_or(0, |i| (i + 1) % ids.len())).copied()
}

/// "1 waiting for you" in a column's header, shorter where there is no room for all of it
/// beside the column's buttons. Returns the task to open when it was clicked.
fn waiting_badge(
    ui: &mut egui::Ui,
    p: &Palette,
    status: Status,
    cards: &[&Task],
    open: Option<u64>,
) -> Option<u64> {
    /// The narrowest the buttons to its right get: sort and copy.
    const BUTTONS: f32 = 76.0;
    let n = waiting_in(cards);
    if n == 0 {
        return None;
    }
    let id = egui::Id::unique(("tasks-waiting", status));
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let font = p.bold_font(p.size.small);
    let room = ui.available_width() - BUTTONS;
    let fits = |text: &String| {
        let text = ui
            .painter()
            .layout_no_wrap(text.clone(), font.clone(), p.text);
        text.size().x + 12.0 <= room
    };
    let text = [waiting_text(n), format!("{n} waiting")]
        .into_iter()
        .find(fits)
        .unwrap_or_else(|| n.to_string());
    let fill = if hovered {
        p.warning.lerp_to_gamma(p.text, 0.25)
    } else {
        p.warning
    };
    let text = RichText::new(text).size(p.size.small).bold(p);
    let badge = theme::badge(ui, p, text.color(p.on_warning()), fill);
    let click = ui
        .interact(badge.rect.expand2(egui::vec2(0.0, 4.0)), id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if n == 1 {
            "An AI needs your answer. Click to open the task"
        } else {
            "AIs need your answer. Click to open the tasks one by one"
        });
    click.clicked().then(|| next_waiting(cards, open)).flatten()
}

/// What an empty column says: how a new board gets its first task.
fn why_no_cards(
    board: &Board,
    view: &View,
    status: Status,
    cards: &[&Task],
) -> Option<&'static str> {
    if !cards.is_empty() {
        return None;
    }
    let name = view.board.as_deref();
    if status != Status::Todo || board.has_tasks(name) {
        return None;
    }
    // An AI can't see a private board.
    let private = name.is_some_and(|n| board.find_board(n).is_some_and(|b| b.private));
    Some(if private {
        "Nothing here yet. Write your first task at the top."
    } else {
        "Nothing here yet. Write your first task at the top, or ask your AI to add some."
    })
}

/// Under a card's tags: what an AI asks the person (T-196), and how long the task has been
/// In progress once that is long (T-202). `draft`: the answer or note that isn't sent yet.
/// Returns where "Answer" and "Already answered" are.
fn card_state(
    ui: &mut egui::Ui,
    p: &Palette,
    t: &Task,
    draft: Option<&str>,
) -> Option<[egui::Rect; 2]> {
    /// Longer questions end with "…"; the whole one is in the task's notes.
    const ROWS: usize = 3;
    let bold = |text: String, color| {
        let text = RichText::new(text).size(p.size.small).bold(p).color(color);
        egui::Label::new(text).wrap()
    };
    let mut buttons = None;
    if let Some(w) = t.waiting() {
        ui.add_space(2.0);
        ui.add(bold(who_waits(&w), p.warning));
        if !w.question.is_empty() {
            let font = egui::FontId::proportional(p.size.note);
            let text = w.question.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = capital(text);
            let mut job = egui::text::LayoutJob::simple(text, font, p.text, ui.available_width());
            job.wrap.max_rows = ROWS;
            ui.add(egui::Label::new(job).wrap());
        }
        if let Some(text) = draft {
            draft_line(ui, p, "Not sent yet", text);
        }
        let hover = ANSWERS.map(|b| card_id(t).with((b, "hover")));
        let hover = ui.data(|d| hover.map(|id| d.get_temp::<bool>(id).unwrap_or(false)));
        ui.add_space(3.0);
        buttons = Some(answer_buttons(ui, p, hover));
        ui.add_space(2.0);
    } else if let Some(text) = draft {
        draft_line(ui, p, "Not added yet", text);
    }
    let days = t.days_in_progress(now_unix()).unwrap_or(0);
    if days >= DAYS_SHOWN {
        let color = if days >= DAYS_LONG {
            p.warning
        } else {
            p.muted
        };
        ui.add_space(2.0);
        ui.add(bold(format!("{days} days in progress"), color));
    }
    buttons
}

/// What Esc left in a task's note field, on its card (T-261).
fn draft_line(ui: &mut egui::Ui, p: &Palette, state: &str, text: &str) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = RichText::new(format!("✎ {state}: “{text}”"));
    // (One line, however long it is.)
    ui.add(egui::Label::new(text.size(p.size.note).color(p.muted)).truncate());
}

/// A question followed a colon in its note; here it starts a line.
fn capital(mut text: String) -> String {
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

pub(crate) fn who_waits(w: &crate::model::Waiting<'_>) -> String {
    let who = match w.note.author.trim() {
        "" | "agent" => "An AI",
        name => name,
    };
    format!("{who} is waiting for you")
}

/// The two buttons under a question, in the names of their ids.
const ANSWERS: [&str; 2] = ["answer", "answered"];
const ANSWER_HINTS: [&str; 2] = [
    "Write your answer in the task",
    "For when you have answered in the chat. Takes this mark away, and your AI looks for the \
     answer in the notes and in your chat",
];

/// Draws "Answer" and "✓ Already answered" (T-241, T-267), under each other where they don't
/// fit side by side, and returns where. A card isn't made of widgets, so whoever draws them
/// takes the click.
fn answer_buttons(ui: &mut egui::Ui, p: &Palette, hover: [bool; 2]) -> [egui::Rect; 2] {
    const MARGIN: Margin = Margin::symmetric(10, 4);
    const GAP: f32 = 8.0;
    let words = ["Answer", "✓ Already answered"];
    let answer = accent_fill(p, hover[0]);
    let strong = |on| if on { 1.0 } else { 0.6 };
    let looks = [
        (answer, answer, p.on_accent(true)),
        (
            p.warning.gamma_multiply(if hover[1] { 0.3 } else { 0.1 }),
            p.warning.gamma_multiply(strong(hover[1])),
            p.text,
        ),
    ];
    let button = |ui: &mut egui::Ui, i: usize| {
        let (fill, line, color) = looks[i];
        let frame = Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, line))
            .corner_radius(p.corner.button)
            .inner_margin(MARGIN);
        let text = RichText::new(words[i]).size(p.size.small).bold(p);
        let text = egui::Label::new(text.color(color)).extend();
        frame.show(ui, |ui| ui.add(text)).response.rect
    };
    let wide: f32 = words
        .iter()
        .map(|w| {
            let text = egui::WidgetText::from(RichText::new(*w).size(p.size.small).bold(p));
            let wrap = Some(egui::TextWrapMode::Extend);
            let text = text.into_galley(ui, wrap, f32::INFINITY, egui::TextStyle::Body);
            text.size().x + MARGIN.sum().x + 2.0
        })
        .sum();
    if wide + GAP <= ui.available_width() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            [0, 1].map(|i| button(ui, i))
        })
        .inner
    } else {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            [0, 1].map(|i| button(ui, i))
        })
        .inner
    }
}

/// Behind a button that is the thing to do.
fn accent_fill(p: &Palette, hover: bool) -> Color32 {
    if hover {
        p.accent.lerp_to_gamma(p.on_accent(true), 0.2)
    } else {
        p.accent
    }
}

/// On top of the open task: what an AI asks, all of it, and the two buttons. Returns which
/// of [`ANSWERS`] was clicked.
fn question_box(ui: &mut egui::Ui, p: &Palette, t: &Task) -> Option<usize> {
    let w = t.waiting()?;
    let frame = Frame::new()
        .stroke(Stroke::new(1.0, p.warning))
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(12, 10));
    let clicked = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(who_waits(&w)).color(p.warning).bold(p));
        if !w.question.is_empty() {
            ui.label(capital(w.question.to_owned()));
        }
        ui.add_space(4.0);
        let ids = ANSWERS.map(|b| egui::Id::unique(("question", t.id, b)));
        let hover = ids.map(|id| ui.read_response(id).is_some_and(|r| r.hovered()));
        let rects = answer_buttons(ui, p, hover);
        let clicks = [0, 1].map(|i| {
            ui.interact(rects[i], ids[i], Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(ANSWER_HINTS[i])
                .clicked()
        });
        clicks.iter().position(|c| *c)
    });
    ui.add_space(8.0);
    clicked.inner
}

/// The latest note's sentence on a card (T-232). Once the task is done and an AI had asked
/// something: what the person answered and what came of it (T-252).
fn card_news(ui: &mut egui::Ui, p: &Palette, t: &Task, selected: bool) {
    /// A longer sentence ends with "…"; the whole note is in the task.
    const ROWS: usize = 2;
    let color = if selected {
        p.board.open_text.gamma_multiply(0.8)
    } else {
        p.muted
    };
    let font = egui::FontId::proportional(p.size.note);
    let line = |ui: &mut egui::Ui, who: Option<(&str, Color32)>, text: &str| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_rows = ROWS;
        let format = |color| egui::TextFormat::simple(font.clone(), color);
        if let Some((name, color)) = who {
            job.append(&format!("{name}: "), 0.0, format(color));
        }
        job.append(text, 0.0, format(color));
        ui.add(egui::Label::new(job).wrap()).rect
    };
    let Some(choice) = t.choice() else {
        if let Some(news) = t.news() {
            line(ui, None, &news);
        }
        return;
    };
    let result = choice
        .result
        .as_ref()
        .map(|(who, text)| (false, *who, text));
    for (mine, who, text) in [(true, "You", &choice.answer)].into_iter().chain(result) {
        let edge = p.note.edge[usize::from(mine)];
        // The edge's colour, easier to read: a card in Done is faint.
        let name = edge.lerp_to_gamma(p.text, 0.35);
        let text = Frame::new()
            .inner_margin(Margin {
                left: 10,
                ..Margin::ZERO
            })
            .show(ui, |ui| line(ui, Some((who, name)), text));
        let bar = text
            .response
            .rect
            .with_max_x(text.response.rect.left() + 2.0);
        ui.painter().rect_filled(bar, 0, edge);
    }
}

/// A card's priority. "High" may have a label of its own colour behind it.
fn priority_label(ui: &mut egui::Ui, p: &Palette, t: &Task) {
    let loud = p.style.loud_high && t.priority == Priority::High;
    let text = if loud {
        RichText::new(t.priority.label().to_uppercase())
    } else {
        RichText::new(t.priority.label())
    };
    let text = text.size(p.size.small).family(p.label_font(1.0).family);
    let done = t.status == Status::Done && p.style.coloured;
    if t.priority != Priority::High || done {
        let color = if done {
            p.muted
        } else {
            priority_color(p, t.priority)
        };
        ui.label(text.color(color));
        return;
    }
    let text = text.color(p.high);
    if p.high_fill == Color32::TRANSPARENT {
        ui.label(if p.style.coloured {
            text.bold(p).color(p.high)
        } else {
            text
        });
        return;
    }
    theme::badge(ui, p, text.bold(p), p.high_fill);
}

/// The id under which "Copy for Claude" remembers it just copied this task.
fn copy_key(t: &Task) -> egui::Id {
    egui::Id::unique(("tasks-copy", t.id))
}

/// Draws the inside of a card; returns where its clickable parts went.
fn card_body(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    view: &View,
    t: &Task,
    c: CardInfo,
) -> CardParts {
    let mut chips = Vec::new();
    let mut key = egui::Rect::NOTHING;
    ui.horizontal(|ui| {
        // The task number; under the mouse it lights up with a copy icon (T-34).
        let hover = !c.old
            && ui
                .ctx()
                .data(|d| d.get_temp::<bool>(card_id(t).with("key-hover")))
                .unwrap_or(false);
        let copied = just_copied(ui, copy_key(t));
        let (icon, color) = match (copied, hover) {
            (true, _) => (Some("✓"), p.accent),
            (false, true) => (Some("⧉"), p.accent),
            _ => (None, soft(p.muted, p.detail.numbers)),
        };
        key = Frame::new()
            .fill(if hover {
                p.accent.gamma_multiply(0.18)
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(p.corner.small)
            .inner_margin(Margin::symmetric(5, 1))
            // Stay where the number always was.
            .outer_margin(Margin {
                left: -5,
                right: 0,
                top: -1,
                bottom: -1,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let number = RichText::new(t.key()).size(p.size.small);
                if c.selected && icon.is_none() && p.style.open_number != OpenNumber::Plain {
                    open_number(ui, p, number);
                    return;
                }
                ui.label(number.number(p).color(color));
                if let Some(icon) = icon {
                    // Not monospace: that font has no ⧉.
                    ui.label(RichText::new(icon).size(p.size.small).color(color));
                }
            })
            .response
            .rect;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(m) = c.mark {
                let fill = p.accent.gamma_multiply(0.25);
                let (none, look) = (Stroke::NONE, Sense::hover());
                pill(
                    ui, p, m.text, p.size.tag, TAG_MARGIN, fill, none, p.text, look,
                );
            } else {
                priority_label(ui, p, t);
            }
            if c.conflict {
                ui.label(RichText::new("⚠").color(p.warning))
                    .on_hover_text("Changed on two devices: open the task to choose");
            }
            // Beside a mark there is no room for both counts.
            if !t.notes.is_empty() && c.mark.is_none() {
                ui.label(
                    RichText::new(format!("💬 {}", t.notes.len()))
                        .size(p.size.small)
                        .color(soft(p.muted, p.detail.numbers)),
                );
            }
            if let Some(n) = steps_ui::on_card(t) {
                steps_ui::count(ui, p, n);
            }
        });
    });
    // Columns use a "justified" layout; switch to a plain one so wrapped text isn't stretched.
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        let mut title = RichText::new(&t.title)
            .size(card_size(p, t.priority).1)
            .card_title(p);
        if c.selected {
            title = title.color(p.board.open_text);
        }
        if t.status != Status::Done || c.struck >= 1.0 {
            if t.status == Status::Done {
                title = title.strikethrough();
            }
            ui.add(egui::Label::new(title).wrap());
        } else {
            strike(ui, title, c.struck);
        }
        if let Some(n) = steps_ui::on_card(t) {
            ui.add_space(2.0);
            steps_ui::bar(ui, p, n, c.selected);
        }
        if !view.hide_card_notes {
            card_news(ui, p, t, c.selected);
        }
    });
    // Not the open board's own tag: every card here has it (T-172).
    let own = view.board.as_deref().map(tag_key);
    let tags: Vec<&String> = t
        .tags
        .iter()
        .filter(|tag| own.as_ref().is_none_or(|b| tag_key(tag) != *b))
        .collect();
    if !tags.is_empty() {
        if let Some(line) = p.style.tear_line {
            tear_line(ui, p, t, line, c.selected);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = TAG_GAP;
            // At most two rows of tags; the rest become a "+N" chip (T-57).
            let shown = if tags.len() <= TAG_ROWS {
                tags.len() // no need to measure: each has a row of its own at worst
            } else {
                let plus = tag_chip_width(ui, p, &format!("+{}", tags.len()));
                let widths = tags.iter().map(|tag| tag_chip_width(ui, p, tag));
                tags_that_fit(widths, ui.available_width(), TAG_GAP, TAG_ROWS, plus)
            };
            for tag in &tags[..shown] {
                let r = tag_chip(ui, p, tag, board.tag_color(tag), view.is_filtered_by(tag));
                chips.push((r, (*tag).clone()));
            }
            if shown < tags.len() {
                let hidden: Vec<&str> = tags[shown..].iter().map(|x| x.as_str()).collect();
                let r = pill(
                    ui,
                    p,
                    &format!("+{}", hidden.len()),
                    p.size.tag,
                    TAG_MARGIN,
                    soft(p.chip, p.detail.tags),
                    Stroke::NONE,
                    soft(p.muted, p.detail.tags),
                    Sense::hover(),
                );
                r.on_hover_text(hidden.join(", "));
            }
        });
    }
    let draft = view.kept_draft(t.id);
    let state = |ui: &mut egui::Ui| card_state(ui, p, t, draft);
    let answer = (!c.old)
        .then(|| ui.with_layout(Layout::top_down(Align::Min), state))
        .and_then(|state| state.inner);
    let restore = c.mark.and_then(|m| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| card_mark(ui, p, t, c, m))
            .inner
    });
    CardParts {
        key,
        chips,
        answer,
        restore,
    }
}

/// A title with a part of the line through it, drawn from its first word to its last. Looks
/// the same as `strikethrough` when it is all there.
fn strike(ui: &mut egui::Ui, title: RichText, part: f32) {
    let (at, galley, _) = egui::Label::new(title).wrap().layout_in_ui(ui);
    let color = ui.visuals().text_color();
    ui.painter().galley(at, galley.clone(), color);
    let sections = &galley.job.sections;
    let color = match sections.first().map(|s| s.format.color) {
        Some(own) if own != Color32::PLACEHOLDER => own,
        _ => color,
    };
    let ends = |row: &egui::epaint::text::PlacedRow| {
        let (first, last) = (row.glyphs.first()?, row.glyphs.last()?);
        let from = at + row.pos.to_vec2() + egui::vec2(first.pos.x, first.font_rect().center().y);
        Some((from, last.max_x() - first.pos.x))
    };
    let rows: Vec<_> = galley.rows.iter().filter_map(ends).collect();
    let mut left = part * rows.iter().map(|(_, long)| long).sum::<f32>();
    for (from, long) in rows {
        if left <= 0.0 {
            break;
        }
        let y = ui.painter().round_to_pixel_center(from.y);
        let to = from.x + long.min(left);
        ui.painter().hline(from.x..=to, y, Stroke::new(1.0, color));
        left -= long;
    }
}

/// Under a marked card's tags: what would change on the task, and on the chosen card
/// "Restore only this" (T-253). Returns where that is.
fn card_mark(
    ui: &mut egui::Ui,
    p: &Palette,
    t: &Task,
    c: CardInfo,
    m: &Mark,
) -> Option<egui::Rect> {
    /// More than this ends with "…"; all of it shows when the mouse rests on the card.
    const ROWS: usize = 3;
    ui.add_space(2.0);
    let color = if c.selected {
        p.board.open_text.gamma_multiply(0.8)
    } else {
        p.muted
    };
    let font = egui::FontId::proportional(p.size.note);
    let mut job = egui::text::LayoutJob::simple(m.brief.clone(), font, color, ui.available_width());
    job.wrap.max_rows = ROWS;
    let text = egui::Label::new(job).wrap();
    ui.add(text.show_tooltip_when_elided(false)); // the card has one
    if !c.selected {
        return None;
    }
    let hover = card_id(t).with("restore-hover");
    let hover = ui.data(|d| d.get_temp::<bool>(hover)).unwrap_or(false);
    let text = p.on_accent(true);
    ui.add_space(4.0);
    let button = Frame::new()
        .fill(accent_fill(p, hover))
        .corner_radius(p.corner.button)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            let label = RichText::new("Restore only this").size(p.size.note).bold(p);
            ui.add(egui::Label::new(label.color(text)).extend());
        });
    ui.add_space(2.0);
    Some(button.response.rect)
}

/// "‹  In progress 7  ›" above the board when it shows one column at a time: the
/// arrows (or a click on a dot) switch column.
pub(crate) fn column_switch(
    ui: &mut egui::Ui,
    p: &Palette,
    column: &mut Status,
    counts: [usize; 3],
    waiting: [usize; 3],
) {
    let i = Status::ALL.iter().position(|s| s == column).unwrap_or(0);
    let n = Status::ALL.len();
    ui.horizontal(|ui| {
        let arrow = |ui: &mut egui::Ui, text: &str, enabled: bool, tip: &str| {
            ui.add_enabled(
                enabled,
                egui::Button::new(RichText::new(text).size(p.size.icon))
                    .min_size(egui::vec2(40.0, 34.0))
                    .corner_radius(p.corner.button),
            )
            .on_hover_text(tip)
            .clicked()
        };
        if arrow(ui, "◀", i > 0, "Previous column") {
            *column = Status::ALL[i - 1];
        }
        ui.add_space(6.0);
        for (k, s) in Status::ALL.iter().enumerate() {
            let on = k == i;
            let text = RichText::new(format!("{} {}", s.label(), counts[k]))
                .size(p.size.body)
                .color(if on { p.text } else { p.muted });
            let text = if on { text.bold(p) } else { text };
            let mut b = ui.add(egui::Button::selectable(on, text).corner_radius(p.corner.button));
            if waiting[k] > 0 {
                // In the corner, so nothing moves when an AI starts or stops waiting.
                let at = b.rect.right_top() + egui::vec2(-3.0, 3.0);
                ui.painter().circle_filled(at, 4.0, p.warning);
                b = b.on_hover_text(waiting_text(waiting[k]));
            }
            if b.clicked() {
                *column = *s;
            }
        }
        ui.add_space(6.0);
        if arrow(ui, "▶", i + 1 < n, "Next column") {
            *column = Status::ALL[i + 1];
        }
    });
}

/// The card's frame: lighter than the column, with an edge, a shadow and (only for
/// issues) a red stripe on the left.
fn card_frame(
    p: &Palette,
    lk: &BoardColors,
    t: &Task,
    c: CardInfo,
    hovered: bool,
    lifted: bool,
) -> Frame {
    let selected = !lifted && c.selected;
    let waiting = !c.old && t.waiting().is_some();
    let pad = card_size(p, t.priority).0;
    let done = t.status == Status::Done && !lifted;
    let unboxed = done && p.style.done_unboxed && !hovered;
    let fill = match (hovered, selected) {
        (true, true) => lk.card_selected_hover,
        (true, false) => lk.card_hover,
        (false, true) => lk.card_selected,
        (false, false) if done => lk.card_done,
        (false, false) => lk.card,
    };
    let fill = if waiting && !selected {
        fill.lerp_to_gamma(p.warning, 0.08)
    } else {
        fill
    };
    let stroke = match (lifted, selected) {
        (true, _) => Stroke::new(1.5, p.accent),
        (false, true) => {
            let width = match p.style.open_card {
                OpenCard::Line => 1.5,
                OpenCard::Ring(width) => width,
                OpenCard::Solid => 2.0,
                OpenCard::Edge | OpenCard::Brackets | OpenCard::Double => 1.0,
            };
            Stroke::new(width, lk.card_selected_line)
        }
        (false, false) if waiting => Stroke::new(2.0, p.warning),
        (false, false) if unboxed => Stroke::new(1.0, Color32::TRANSPARENT),
        (false, false) => Stroke::new(1.0, lk.card_line),
    };
    Frame::new()
        .fill(fill.lerp_to_gamma(p.accent, 0.3 * c.glow))
        .stroke(Stroke::new(
            stroke.width,
            stroke.color.lerp_to_gamma(p.accent, c.glow),
        ))
        .corner_radius(p.corner.card)
        .inner_margin(Margin {
            left: 14,
            right: 12,
            top: pad,
            bottom: pad,
        })
        .shadow(if lifted {
            egui::Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 0,
                color: lk.card_shadow.color.gamma_multiply(1.6),
            }
        } else if done && p.style.coloured {
            egui::Shadow::NONE
        } else {
            lk.card_shadow
        })
}

/// What a theme draws on the card of the open task, and under a done card without a box.
fn paint_card_marks(ui: &egui::Ui, p: &Palette, t: &Task, rect: egui::Rect, selected: bool) {
    let painter = ui.painter();
    let line = p.board.card_selected_line;
    if !selected {
        if t.status == Status::Done && p.style.done_unboxed {
            painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.muted));
        }
        return;
    }
    match p.style.open_card {
        OpenCard::Line | OpenCard::Ring(_) | OpenCard::Solid => {}
        OpenCard::Edge => {
            let edge = egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height()));
            painter.rect_filled(edge, p.corner.card, line);
        }
        OpenCard::Brackets => {
            let (long, thick) = (15.0, 3.0);
            for (corner, x, y) in [(rect.min, 1.0, 1.0), (rect.max, -1.0, -1.0)] {
                for size in [egui::vec2(long, thick), egui::vec2(thick, long)] {
                    let to = corner + egui::vec2(size.x * x, size.y * y);
                    painter.rect_filled(egui::Rect::from_two_pos(corner, to), 0, line);
                }
            }
        }
        OpenCard::Double => {
            painter.rect_stroke(
                rect.shrink(4.0),
                p.corner.card.saturating_sub(3),
                Stroke::new(1.0, line.gamma_multiply(0.35)),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// Across a card, above its tags: a dashed line between two notches, like on a ticket.
fn tear_line(ui: &mut egui::Ui, p: &Palette, t: &Task, line: Color32, selected: bool) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    let y = r.center().y;
    let painter = ui.painter();
    let ends = [egui::pos2(r.left(), y), egui::pos2(r.right(), y)];
    painter.extend(egui::Shape::dashed_line(
        &ends,
        Stroke::new(1.0, line),
        3.0,
        3.0,
    ));
    if p.glass.is_some() {
        // A notch shows the column behind the card, which glass does already.
        return;
    }
    // Out to the card's edges: its margins (see `card_frame`) and its line.
    let (left, right) = (r.left() - 15.0, r.right() + 13.0);
    let hole = p.board.columns[place(t.status)];
    let edge = if selected {
        p.board.card_selected_line
    } else {
        p.board.card_line
    };
    for x in [left, right] {
        let card = egui::Rect::from_x_y_ranges(left..=right, r.y_range().expand(20.0));
        let painter = ui.painter_at(card.intersect(ui.clip_rect()));
        painter.circle(egui::pos2(x, y), 5.5, hole, Stroke::new(1.0, edge));
    }
}

fn paint_stripe(ui: &egui::Ui, p: &Palette, board: &Board, t: &Task, rect: egui::Rect) {
    if let Some(kind @ Kind::Issue) = t.kind() {
        let color = p.stripe(rgb(board.tag_color(kind.tag())));
        let stripe = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 4.0, rect.max.y));
        if p.style.coloured {
            // Follows a corner that is rounder than the edge is wide.
            let clip = ui.clip_rect().intersect(stripe);
            ui.painter_at(clip).rect_filled(rect, p.corner.card, color);
            return;
        }
        let r = CornerRadius {
            nw: p.corner.card,
            sw: p.corner.card,
            ne: 0,
            se: 0,
        };
        ui.painter().rect_filled(stripe, r, color);
    }
}

/// Draws one card where the next widget goes, only to look at. Returns its clickable parts
/// and where it is.
#[allow(clippy::too_many_arguments)]
pub(crate) fn card_face(
    ui: &mut egui::Ui,
    p: &Palette,
    lk: &BoardColors,
    board: &Board,
    view: &View,
    t: &Task,
    c: CardInfo,
    hovered: bool,
    opacity: f32,
) -> (CardParts, egui::Rect) {
    ui.scope(|ui| {
        ui.multiply_opacity(opacity);
        let shadow = ui.painter().add(egui::Shape::Noop);
        let frame = card_frame(p, lk, t, c, hovered, false);
        let inner = theme::pane(ui, p, frame, |ui| {
            ui.set_width(ui.available_width());
            card_body(ui, p, board, view, t, c)
        });
        let rect = inner.response.rect;
        if c.selected {
            ui.painter().set(shadow, theme::hard_shadow(p, rect));
        }
        paint_stripe(ui, p, board, t, rect);
        paint_card_marks(ui, p, t, rect, c.selected);
        (inner.inner, rect)
    })
    .inner
}

/// Draws one card and records clicks, tag clicks, tag colour changes and drags.
#[allow(clippy::too_many_arguments)]
fn card(
    ui: &mut egui::Ui,
    p: &Palette,
    lk: &BoardColors,
    board: &Board,
    view: &View,
    t: &Task,
    c: CardInfo,
    actions: &mut Vec<Action>,
) {
    let id = card_id(t);
    let dragging = ui.ctx().is_being_dragged(id);
    let hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(id.with("hover")))
        .unwrap_or(false)
        && (!c.old || c.mark.is_some());
    // Under the mouse everything on the card is in full colour.
    let clear = p.clear();
    let p = if hovered { &clear } else { p };
    let open = p.on_open_card();
    let p = if c.selected { &open } else { p };
    let opacity = if dragging {
        // The card is "lifted" and follows the mouse; a faint copy marks where it was.
        0.3
    } else if t.status == Status::Done && c.mark.is_none() {
        // Clear while it glows.
        0.6 + 0.4 * c.glow
    } else {
        1.0
    };
    let (parts, rect) = card_face(ui, p, lk, board, view, t, c, hovered, opacity);
    if c.old {
        if let Some(m) = c.mark {
            old_card_clicks(ui, t, m, rect, parts.restore, actions);
        }
        ui.add_space(2.0);
        return;
    }

    let resp = ui.interact(rect, id, Sense::click_and_drag());
    // The task number sits on top of the card: click copies the task for Claude.
    let kr = ui.interact(parts.key, id.with("key"), Sense::click());
    let buttons = parts.answer.map(|rects| {
        let button = |i| ui.interact(rects[i], id.with(ANSWERS[i]), Sense::click());
        [0, 1].map(button)
    });
    let on_button = |i: usize| buttons.as_ref().is_some_and(|b| b[i].hovered());
    let on_buttons = [0, 1].map(on_button);
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id.with("hover"),
            resp.hovered() || kr.hovered() || on_buttons.contains(&true),
        );
        for (name, on) in ANSWERS.into_iter().zip(on_buttons) {
            d.insert_temp(id.with((name, "hover")), on);
        }
        d.insert_temp(id.with("key-hover"), kr.hovered());
    });
    if kr.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if kr.on_hover_text(COPY_HINT).clicked() {
        copy(ui, copy_key(t), claude_prompt(&[t]));
    }
    for (i, b) in buttons.into_iter().flatten().enumerate() {
        let b = b.on_hover_cursor(egui::CursorIcon::PointingHand);
        if b.on_hover_text(ANSWER_HINTS[i]).clicked() {
            let answer = [Action::Answer, Action::Answered][i];
            actions.push(answer(t.id));
        }
    }
    resp.dnd_set_drag_payload(t.id);
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(id.with("grab"), pos - rect.min));
        }
    }
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // The whole card follows the mouse, held where it was grabbed.
        if let Some(pos) = ui.ctx().pointer_interact_pos() {
            let grab = ui
                .ctx()
                .data(|d| d.get_temp::<egui::Vec2>(id.with("grab")))
                .unwrap_or(egui::vec2(20.0, 12.0));
            let width = rect.width();
            egui::Area::new(egui::Id::unique("hubba-task-drag-card"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos - grab)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    let frame = card_frame(p, lk, t, c, false, true);
                    let inner = theme::pane(ui, p, frame, |ui| {
                        // Frame margins: 14 + 12 and the 1.5 stroke on both sides.
                        ui.set_width(width - 29.0);
                        if t.status == Status::Done {
                            ui.multiply_opacity(0.85);
                        }
                        card_body(ui, p, board, view, t, c);
                    });
                    let rect = inner.response.rect;
                    paint_stripe(ui, p, board, t, rect);
                    // Let go, it glides from here.
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(id.with("lifted"), rect));
                });
        }
    } else if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        actions.push(Action::Select(t.id));
    }
    resp.context_menu(|ui| {
        for s in Status::ALL {
            if menu_choice(ui, p, s.label(), s == t.status) {
                actions.push(Action::Move(t.id, s));
            }
        }
        ui.separator();
        for x in Priority::ALL {
            if menu_choice(ui, p, x.label(), x == t.priority) {
                actions.push(Action::Priority(t.id, x));
            }
        }
        ui.separator();
        if ui
            .button("Copy for Claude")
            .on_hover_text(COPY_HINT)
            .clicked()
        {
            copy(ui, copy_key(t), claude_prompt(&[t]));
            ui.close();
        }
        if ui
            .button("Archive")
            .on_hover_text("Put it away from the board. Nothing is deleted")
            .clicked()
        {
            actions.push(Action::Archive(vec![t.id]));
            ui.close();
        }
        let open = view.board.as_deref().map(tag_key);
        let others: Vec<_> = board
            .board_list()
            .into_iter()
            .filter(|d| open.as_ref().is_none_or(|b| tag_key(&d.name) != *b))
            .collect();
        if !others.is_empty() {
            ui.menu_button("Move to board", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for d in others {
                            let lock = if d.private { "  🔒" } else { "" };
                            if ui.button(format!("{}{lock}", d.name)).clicked() {
                                actions.push(Action::ToBoard(t.id, d.name.clone()));
                                ui.close();
                            }
                        }
                    });
            });
        }
        ui.separator();
        if delete_row(ui, p) {
            actions.push(Action::Delete(t.id));
            ui.close();
        }
    });

    // Tags sit on top of the card: click filters, right-click picks a colour.
    for (r, tag) in parts.chips {
        let tr = ui.interact(r, id.with(("tag", &tag)), Sense::click());
        if tr.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if tr.clicked() {
            let add = ui.input(|i| i.modifiers.command);
            actions.push(Action::Tag(tag.clone(), add));
        }
        let tr = tr.on_hover_text(
            "Click: show only this tag · Ctrl+click: add to filter · Right-click: colour",
        );
        tr.context_menu(|ui| {
            ui.label(RichText::new(format!("Colour of “{tag}”")).color(p.muted));
            let custom = board
                .tag_colors
                .get(&crate::model::tag_key(&tag))
                .is_some_and(|x| x.color.is_some());
            if let Some(choice) = color_picker(ui, p, board.tag_color(&tag), custom) {
                actions.push(Action::TagColor(tag.clone(), choice));
                ui.close();
            }
        });
    }
    ui.add_space(2.0);
}

/// A marked card of an older version: a click chooses it or lets it go, and "Restore only
/// this" on it does that (T-253).
fn old_card_clicks(
    ui: &egui::Ui,
    t: &Task,
    m: &Mark,
    card: egui::Rect,
    restore: Option<egui::Rect>,
    actions: &mut Vec<Action>,
) {
    let id = card_id(t);
    let resp = ui.interact(card, id.with("old"), Sense::click());
    let button = restore.map(|r| ui.interact(r, id.with("restore"), Sense::click()));
    let on_button = button.as_ref().is_some_and(egui::Response::hovered);
    ui.ctx().data_mut(|d| {
        d.insert_temp(id.with("hover"), resp.hovered() || on_button);
        d.insert_temp(id.with("restore-hover"), on_button);
    });
    if let Some(b) = button {
        let tip = "Only this task goes back, the rest of the board stays. You can undo it";
        let b = b.on_hover_cursor(egui::CursorIcon::PointingHand);
        if b.on_hover_text(tip).clicked() {
            actions.push(Action::Restore(t.id));
        }
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.on_hover_text(&m.details).clicked() {
        actions.push(Action::Select(t.id));
    }
}

/// "Delete task" last in a card's right-click menu (T-269). Returns whether it was clicked.
fn delete_row(ui: &mut egui::Ui, p: &Palette) -> bool {
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let color = p.danger.gamma_multiply(if hovered { 1.0 } else { 0.8 });
    ui.button(RichText::new("Delete task").color(color))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("It goes to the trash, and you can undo it")
        .clicked()
}

/// One of several choices in a card's right-click menu (T-198); the current one has a dot.
/// Returns whether it was clicked, and closes the menu then.
fn menu_choice(ui: &mut egui::Ui, p: &Palette, label: &str, now: bool) -> bool {
    // Room for the dot, so the menu is wide enough for it.
    let r = ui.add(egui::Button::new(label).right_text("     "));
    if now {
        let at = egui::pos2(r.rect.right() - 11.0, r.rect.center().y);
        ui.painter().circle_filled(at, 3.5, p.accent);
    }
    if r.clicked() {
        ui.close();
    }
    r.clicked()
}

/// The tags the task panel knows (T-143): the board's own, most used first, then any
/// others the task has. No board's name is offered (T-184).
fn offered_tags(b: &Board, task: &Task, on_boards: &[String]) -> Vec<TagInfo> {
    let mut v = match on_boards.first() {
        Some(board) => b.board_tags(board),
        None => b.tags(),
    };
    // Its own tags from elsewhere (e.g. copied in by an agent) keep their colour.
    for t in &task.tags {
        if !v.iter().any(|x| tag_key(&x.name) == tag_key(t)) {
            v.push(TagInfo {
                name: t.clone(),
                count: 0,
                color: b.tag_color(t),
                custom: false,
            });
        }
    }
    v
}

/// What `text` in the "new tag" field means for `task`: its tags with the new ones (`None`:
/// there are none), and what stays in the field. Boards' names do, with the question.
fn new_tags(b: &Board, task: &Task, text: &str) -> (Option<Vec<String>>, NewTag) {
    let has = |v: &[String], t: &str| v.iter().any(|x| tag_key(x) == tag_key(t));
    // A board's name may have spaces, a tag can't.
    let whole = text.trim();
    let words = if b.is_board(whole) {
        vec![whole.to_owned()]
    } else {
        parse_tags(text)
    };
    let mut tags = task.tags.clone();
    let mut boards: Vec<String> = Vec::new();
    for t in words {
        if has(&tags, &t) {
            continue;
        }
        match b.find_board(&t) {
            Some(d) => boards.push(d.name.clone()),
            None => tags.push(t),
        }
    }
    let left = NewTag {
        text: boards.join(" "),
        board: boards.into_iter().next(),
    };
    ((tags != task.tags).then_some(tags), left)
}

/// The task's tags as coloured chips with ✕ (click removes), then "+ Add", which opens a
/// list of the board's other tags (click adds, the list stays open) and a field for a new
/// tag. Then a small ⚙ that opens Board settings, where tags are renamed and coloured
/// (T-174). The tag of the task's board isn't shown: everyone sees which board it is on
/// (T-184). A board's name isn't a tag: Enter on one says so and offers to move the task
/// there (T-262).
fn tag_picker(
    ui: &mut egui::Ui,
    p: &Palette,
    task: &Task,
    all: &[TagInfo],
    (board, on_boards): (&Board, &[String]),
    new_tag: &mut NewTag,
    open_settings: &mut bool,
) -> Option<Picked> {
    let has = |name: &str| task.tags.iter().any(|t| tag_key(t) == tag_key(name));
    let color = |name: &str| {
        all.iter()
            .find(|t| tag_key(&t.name) == tag_key(name))
            .map_or(TAG_COLORS[0].1, |t| t.color)
    };
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for tag in &task.tags {
            // Shown only if the task ended up on two boards, so one can be taken away.
            if on_boards.len() == 1 && on_boards[0] == *tag {
                continue;
            }
            let resp = tag_button(ui, p, &format!("{tag}  ✕"), color(tag));
            if resp.hovered() {
                red_cross(ui, p, &resp, &format!("{tag}  ✕"));
            }
            let resp = resp.on_hover_text("Click to remove");
            if resp.clicked() {
                let mut v = task.tags.clone();
                v.retain(|x| tag_key(x) != tag_key(tag));
                out = Some(Picked::Tags(v));
            }
        }

        let add = egui::Button::new(RichText::new("+ Add").size(p.size.small).color(p.accent))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(p.corner.pill);
        let add = theme::quiet(ui, p.detail.panel, |ui| ui.add(add)).on_hover_text("Add a tag");
        // A fixed id, so the list stays open when a tag is added and the button moves.
        egui::Popup::menu(&add)
            .id(egui::Id::unique("hubba-tasks-add-tag"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_max_width(220.0);
                let others: Vec<&TagInfo> = all.iter().filter(|t| !has(&t.name)).collect();
                if !others.is_empty() {
                    ui.label(
                        RichText::new("Click a tag to add it")
                            .size(p.size.small)
                            .color(p.muted),
                    );
                    // The field under them stays in sight, however many they are.
                    let room = ui.ctx().content_rect().height() / 2.0 - 110.0;
                    ScrollArea::vertical()
                        .max_height(room.clamp(90.0, 360.0))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for t in others {
                                    if tag_button(ui, p, &t.name, t.color).clicked() {
                                        let mut v = task.tags.clone();
                                        v.push(t.name.clone());
                                        out = Some(Picked::Tags(v));
                                    }
                                }
                            });
                            hubba_core::focus::follow(ui);
                        });
                    ui.separator();
                }
                let field = ui.add(
                    TextEdit::singleline(&mut new_tag.text)
                        .hint_text("New tag, Enter to add")
                        .margin(if p.style.coloured {
                            Margin::symmetric(8, 6)
                        } else {
                            Margin::symmetric(4, 2)
                        })
                        .desired_width(210.0),
                );
                let left = edit::left(&field);
                if field.changed() {
                    new_tag.board = None;
                }
                if left == Some(Left::Esc) {
                    *new_tag = NewTag::default();
                } else if left.is_some() {
                    let tags;
                    (tags, *new_tag) = new_tags(board, task, &new_tag.text);
                    out = tags.map(Picked::Tags).or(out.take());
                    if left == Some(Left::Enter) {
                        field.request_focus();
                    }
                }
                if let Some(name) = &new_tag.board {
                    let text = RichText::new(format!("{name} is a board.")).color(p.warning);
                    ui.add(egui::Label::new(text).wrap());
                    // A real button, not a menu's row.
                    let there = ui
                        .scope(|ui| {
                            ui.set_style(ui.ctx().global_style());
                            ui.button("Move the card there")
                        })
                        .inner;
                    if there
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("It gets a new number there. You can undo it")
                        .clicked()
                    {
                        out = Some(Picked::Move(name.clone()));
                        ui.close();
                    }
                }
            });
        if !on_boards.is_empty()
            && theme::quiet(ui, p.detail.panel, |ui| {
                theme::text_button(ui, "⚙", p.size.small, theme::Tone::Quiet)
            })
            .on_hover_text("Board settings: rename, colour or remove tags")
            .clicked()
        {
            *open_settings = true;
        }
    });
    out
}

/// A clickable coloured tag chip (stronger colour on hover).
/// Paints the "✕" at the end of a removable tag chip red, on top of the chip's own
/// one, so it's clear clicking removes the tag (T-69). Skipped if the chip was cut
/// short with "…".
pub(crate) fn red_cross(ui: &egui::Ui, p: &Palette, chip: &egui::Response, text: &str) {
    let font = egui::FontId::proportional(p.size.small);
    let full = ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    });
    let pad = 10.0;
    if chip.rect.width() + 0.5 < full + 2.0 * pad {
        return;
    }
    let x = ui.fonts_mut(|f| f.layout_no_wrap("✕".into(), font.clone(), Color32::WHITE));
    let pos = egui::pos2(
        chip.rect.center().x + full / 2.0 - x.size().x,
        chip.rect.center().y - x.size().y / 2.0,
    );
    ui.painter()
        .text(pos, egui::Align2::LEFT_TOP, "✕", font, p.danger);
}

pub(crate) fn tag_button(ui: &mut egui::Ui, p: &Palette, text: &str, color: u32) -> egui::Response {
    let c = rgb(color);
    let id = ui.make_persistent_id(("tag-button", text));
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let seen = if hovered { 1.0 } else { p.detail.tags };
    let look = p.tag_look(c, hovered, seen);
    let rect = pill(
        ui,
        p,
        text,
        p.size.small,
        egui::vec2(10.0, 3.0),
        look.fill,
        look.stroke,
        look.text,
        Sense::hover(),
    )
    .rect;
    theme::tag_line(ui.painter(), rect, look.under);
    let resp = ui.interact(rect, id, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Settings → Tasks.
pub(crate) fn settings(plugin: &mut TasksPlugin, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    let view = plugin.view.get();
    let (mut notes, mut sound) = (!view.hide_card_notes, view.done_sound);
    let help = "The first sentence of a task's newest note, right on its card.";
    if switch(ui, &p, "Latest note on the cards", help, &mut notes) {
        plugin.view.update(|v| v.hide_card_notes = !notes);
    }
    ui.add_space(10.0);
    let help = "A soft click when you drop a card there.";
    if switch(ui, &p, "Sound in Done", help, &mut sound) {
        plugin.view.update(|v| v.done_sound = sound);
        if sound {
            // This is what it sounds like.
            crate::sound::click();
        }
    }
}

/// A setting with its switch to the right. Returns whether it was pressed.
fn switch(ui: &mut egui::Ui, p: &Palette, name: &str, help: &str, on: &mut bool) -> bool {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let tip = if *on { "On" } else { "Off" };
            let pressed = theme::toggle(ui, on).on_hover_text(tip).changed();
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new(name).bold(p));
                let help = RichText::new(help).size(p.size.note).color(p.muted);
                ui.add(egui::Label::new(help).wrap());
            });
            pressed
        })
        .inner
    })
    .inner
}

/// The answer to a question, until the person writes another: see the ring they drew.
const POINTS: &str = "This one, see the ring I drew on the picture.";

/// How many lines of a task's title show at once in its panel.
const TITLE_LINES: f32 = 5.0;

fn detail_panel(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(id) = plugin.ui.selected else { return };
    let Some(task) = plugin.board().get(id).cloned() else {
        return;
    };

    let typing = edit::typing(ui.ctx());
    let opened = plugin.ui.draft.id != Some(id);
    if opened || (plugin.ui.external_change && !typing) {
        let saved_note = plugin.view.get().note_drafts.get(&id);
        plugin.ui.draft.load(&task, saved_note);
        if opened {
            plugin.ui.opened_from = ui.memory(egui::Memory::focused);
        }
        plugin.ui.external_change = false;
    }
    plugin.ui.draft.follow(&task);
    let found = found_words(plugin, ui.ctx(), &task);
    if let Some(ai) = found.tab() {
        plugin.ui.draft.notes.ai = ai;
    }
    // Tab goes into the task that was opened, to the note field if it waits for an answer
    // (T-263).
    let tab = !opened && hubba_core::focus::tab_starts(ui.ctx(), plugin.ui.opened_from);
    let tab_answers = tab && task.waiting().is_some();
    let answers = tab_answers || plugin.ui.answer.take() == Some(id);
    if answers {
        plugin.ui.draft.notes.ai = false;
    }
    let conflict = plugin.board().has_conflict(&task);
    let on_boards: Vec<String> = plugin.board().boards_of(&task).cloned().collect();
    let all_tags = offered_tags(plugin.board(), &task, &on_boards);
    let me = plugin.sync.as_ref().map_or_default(|s| s.me().0);
    let draft = &mut plugin.ui.draft;
    let pictures = &mut plugin.ui.pictures;
    let safety = &mut plugin.ui.safety;
    let images = &plugin.images;
    let store = &mut plugin.store;
    let open_conflict = &mut plugin.ui.conflict;
    let shown_board = plugin.view.get().board.as_deref();
    let elsewhere = on_boards
        .first()
        .filter(|b| shown_board.is_some_and(|s| tag_key(s) != tag_key(b)));
    let mut go_there = false;

    // The task number, title, Copy for Claude and ✕ stay put; only the rest scrolls (T-93).
    ui.horizontal(|ui| {
        if let Some(board) = elsewhere {
            go_there = board_link(ui, p, board);
        }
        open_number(ui, p, RichText::new(task.key()));
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = theme::quiet(ui, p.detail.panel, |ui| ui.button("✕"));
            if close.on_hover_text("Close (Esc)").clicked() {
                plugin.ui.selected = None;
            }
            let key = egui::Id::unique(("tasks-copy", id));
            let label = if just_copied(ui, key) {
                "✓ Copied"
            } else {
                "⧉ Copy for Claude"
            };
            let copy_it = theme::quiet(ui, p.detail.panel, |ui| {
                ui.button(RichText::new(label).button(p))
            });
            if copy_it.on_hover_text(COPY_HINT).clicked() {
                copy(ui, key, claude_prompt(&[&task]));
            }
        });
    });
    // A very long one scrolls, so there is always room for the rest of the task.
    let font = p.title_font(p.size.task);
    let row_height = ui.fonts_mut(|f| f.row_height(&font));
    let title = ScrollArea::vertical()
        .id_salt(("task-title-scroll", id))
        .max_height(row_height * TITLE_LINES)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(
                // Multiline so long titles wrap; Enter doesn't add a line break.
                // Its own id per task, so Ctrl+Z never brings in another task's text.
                TextEdit::multiline(&mut draft.title)
                    .id_salt(("task-title", id))
                    .desired_rows(1)
                    .return_key(None)
                    .font(font)
                    .frame(Frame::NONE)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    if tab && !tab_answers {
        title.request_focus();
    }
    if title.gained_focus() {
        draft.title_before.clone_from(&draft.title);
    }
    draft.title_focused = title.has_focus();
    let left = edit::left(&title);
    let back = left == Some(Left::Esc) || (left.is_some() && draft.title.trim().is_empty());
    if back {
        draft.title.clone_from(&draft.title_before);
    }
    if title.changed() || back && draft.title.trim() != draft.known[TITLE] {
        if let Some(v) = draft.clean_title() {
            draft.typed(TITLE, &task, &v, &me);
            store.change_unsaved(|b| {
                b.get_mut(id).map(|t| {
                    t.title = v;
                    t.touch();
                })
            });
        }
    }
    let mut left_field = left.is_some();
    ui.add_space(4.0);
    // A hairline under the header once the body has scrolled, so text doesn't look cut.
    let body = egui::Id::unique("task-detail-scrolled");
    let scrolled = ui.data(|d| d.get_temp::<bool>(body)).unwrap_or(false);
    if scrolled {
        let r = ui.available_rect_before_wrap();
        ui.painter()
            .hline(r.x_range(), r.top() - 2.0, Stroke::new(1.0, p.line));
    }

    let mut to_board: Option<String> = None;
    // The description as it was written when Esc put the old one back.
    let mut unwritten: Option<String> = None;
    // A task key that was clicked in the description or a note (T-203).
    let mut follow: Option<u64> = None;
    let mut removed_step: Option<String> = None;
    let mut removed_ai_note: Option<String> = None;
    let mut clicked = None;
    if opened {
        // Every task is read from its top, however far down the last one was.
        let id = ui.make_persistent_id(egui::IdSalt::new("task-detail-body"));
        egui::scroll_area::State::default().store(ui.ctx(), id);
    }
    let out = ScrollArea::vertical()
        .id_salt("task-detail-body")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if conflict {
                Frame::new()
                    .stroke(Stroke::new(1.0, p.warning))
                    .corner_radius(p.corner.card)
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("⚠ Changed on two devices at the same time")
                                .color(p.warning)
                                .bold(p),
                        );
                        ui.label(
                            RichText::new("The newest version is shown. Compare and choose:")
                                .color(p.muted),
                        );
                        if ui.button("Compare versions…").clicked() {
                            *open_conflict = Some(id);
                        }
                    });
                ui.add_space(8.0);
            }

            clicked = question_box(ui, p, &task);

            if let Some(to) = status_row(ui, p, task.status) {
                store.update(|b| {
                    b.get_mut(id).map(|t| {
                        t.set_status(to);
                        t.touch();
                    })
                });
                safety.record_move(id, task.status, to);
            }

            if task.is_archived() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("In the archive")
                            .size(p.size.note)
                            .color(p.muted),
                    );
                    if theme::text_button(ui, "Put back", p.size.note, theme::Tone::Link)
                        .on_hover_text(format!("Back to {}", task.status.label()))
                        .clicked()
                    {
                        store.update(|b| b.set_archived(&[id], false));
                    }
                });
            }

            ui.add_space(12.0);
            theme::section_heading(ui, p, "Priority");
            let mut pr = task.priority;
            let mut shown = RichText::new(pr.label());
            if p.style.coloured && pr == Priority::High {
                shown = if p.style.loud_high {
                    RichText::new(format!(" {} ", pr.label().to_uppercase()))
                        .background_color(p.high_fill)
                } else {
                    shown
                };
                shown = shown.bold(p).color(p.high);
            }
            egui::ComboBox::from_id_salt("task-priority")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for x in Priority::ALL {
                        ui.selectable_value(&mut pr, x, x.label());
                    }
                })
                .response
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if pr != task.priority {
                store.update(|b| {
                    b.get_mut(id).map(|t| {
                        t.priority = pr;
                        t.touch();
                    })
                });
            }

            ui.add_space(12.0);
            theme::section_heading(ui, p, "Tags");
            let mut open_settings = false;
            let picked = tag_picker(
                ui,
                p,
                &task,
                &all_tags,
                (store.get(), &on_boards),
                &mut draft.new_tag,
                &mut open_settings,
            );
            if let Some(board) = on_boards.first().filter(|_| open_settings) {
                plugin.ui.board_settings = Some(crate::board_ui::BoardSettings::new(board));
            }
            match picked {
                Some(Picked::Tags(tags)) => {
                    store.update(|b| {
                        // The board tag is locked (T-59).
                        let tags = b.board_locked_tags(&task.tags, tags);
                        b.get_mut(id).map(|t| {
                            t.tags = tags;
                            t.touch();
                        })
                    });
                }
                Some(Picked::Move(board)) => to_board = Some(board),
                None => {}
            }

            ui.add_space(12.0);
            theme::section_heading(ui, p, "Description");
            let desc = description_field(ui, p, store.get(), &task, &mut draft.description, &found);
            follow = follow.or(desc.1);
            let desc = desc.0;
            if desc.gained_focus() {
                draft.description_before.clone_from(&draft.description);
            }
            draft.description_focused = desc.has_focus();
            let back = edit::left(&desc) == Some(Left::Esc)
                && draft.description != draft.description_before;
            if back {
                let old = draft.description_before.clone();
                unwritten = Some(std::mem::replace(&mut draft.description, old));
            }
            if desc.changed() || back {
                store.change_unsaved(|b| {
                    b.get_mut(id).map(|t| {
                        t.description.clone_from(&draft.description);
                        t.touch();
                    })
                });
                let text = std::mem::take(&mut draft.description);
                draft.typed(DESCRIPTION, &task, &text, &me);
                draft.description = text;
            }
            left_field |= desc.lost_focus();

            ui.add_space(12.0);
            let (did, link) =
                steps_ui::section(ui, p, store.get(), &task, &mut draft.steps, &found);
            follow = follow.or(link);
            if let Some(did) = did {
                removed_step = store.update(|b| did.apply(b.get_mut(id)?));
            }

            ui.add_space(12.0);
            theme::section_heading(ui, p, "Pictures");
            match pictures.section(ui, p, images, &task) {
                Some(pictures_ui::Did::Remove(pic)) => {
                    safety.request(crate::safety_ui::Removal::Picture(id, pic));
                }
                // The ring may be the whole answer, but a question is answered by a note.
                Some(pictures_ui::Did::Drew) if task.waiting().is_some() => {
                    if draft.new_note.trim().is_empty() {
                        POINTS.clone_into(&mut draft.new_note);
                        plugin.view.update(|v| v.set_draft(id, POINTS));
                    }
                    plugin.ui.answer = Some(id);
                    ui.ctx().request_repaint();
                }
                Some(pictures_ui::Did::Drew) | None => {}
            }

            ui.add_space(12.0);
            let on = &mut draft.notes.ai;
            notes_ui::tabs(ui, p, &task, on, &mut plugin.ui.help, &mut plugin.view);
            if draft.notes.ai {
                let (did, link) =
                    notes_ui::ai_notes(ui, p, store.get(), &task, &mut draft.notes, &found);
                follow = follow.or(link);
                if let Some(did) = did {
                    removed_ai_note = store.update(|b| did.apply(b.get_mut(id)?));
                }
            } else {
                // On top, right above the newest note (T-240): a new one shows under it.
                // Asked before the field is drawn, so the keys never edit the note itself.
                let note_id = ui.scope_id().with(("new_note", id));
                let add_keys =
                    ui.memory(|m| m.has_focus(note_id)) && shortcuts::pressed(ui.ctx(), &ADD_NOTE);
                let hint = match shortcuts::hint(ui.ctx(), &ADD_NOTE) {
                    Some(keys) => format!("Write a note… ({keys} to add)"),
                    None => "Write a note…".to_owned(),
                };
                let note = ui.add(
                    TextEdit::multiline(&mut draft.new_note)
                        .id(note_id)
                        .hint_text(hint)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                if answers {
                    note.request_focus();
                    note.scroll_to_me(Some(Align::Center));
                }
                // Saved as you type (T-92): a note never needs "Add note" to be kept.
                if note.changed() {
                    plugin.view.update(|v| v.set_draft(id, &draft.new_note));
                }
                let add = theme::quiet(ui, p.detail.panel, |ui| {
                    ui.button(RichText::new("Add note").button(p))
                });
                if (add.clicked() || add_keys) && !draft.new_note.trim().is_empty() {
                    let text = std::mem::take(&mut draft.new_note);
                    store.update(|b| b.add_my_note(id, &text, now_unix()));
                    plugin.view.update(|v| v.drop_draft(id));
                }
                if !task.notes.is_empty() {
                    ui.add_space(8.0);
                }
                for (i, n) in task.notes.iter().enumerate().rev() {
                    let link = notes_ui::note(ui, p, store.get(), &task, i, n, &found);
                    follow = follow.or(link);
                }
            }

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Created {} · updated {}",
                        relative(task.created_at),
                        relative(task.updated_at)
                    ))
                    .size(p.size.small)
                    .color(soft(p.muted, p.detail.panel)),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    notes_ui::help(
                        ui,
                        p,
                        (HELP_TASK, "What is what in this panel", "About this task"),
                        &crate::model::TASK_HELP,
                        &mut plugin.ui.help,
                        &mut plugin.view,
                    );
                });
            });
            ui.add_space(8.0);
            if theme::text_button_first(ui, "Delete task", p.size.item, theme::Tone::Danger)
                .clicked()
            {
                safety.request(crate::safety_ui::Removal::Task(id));
            }
            hubba_core::focus::follow(ui);
        });
    if left_field {
        save_typed(plugin);
    }
    crate::pictures_ui::drop_hint(ui, p, ui.max_rect().expand(8.0));
    if let Some(to) = to_board {
        crate::safety_ui::move_to_board(plugin, ui.ctx(), id, &to);
    }
    if let Some(new) = unwritten {
        let old = plugin.ui.draft.description_before.clone();
        crate::safety_ui::description_back(plugin, ui.ctx(), id, old, new);
    }
    if let Some(step) = removed_step {
        crate::safety_ui::step_removed(plugin, ui.ctx(), id, step);
    }
    match clicked.map(|i| ANSWERS[i]) {
        Some("answer") => {
            plugin.ui.answer = Some(id);
            ui.ctx().request_repaint();
        }
        Some(_) => crate::safety_ui::answered(plugin, ui.ctx(), id),
        None => {}
    }
    if let Some(note) = removed_ai_note {
        crate::safety_ui::ai_note_removed(plugin, ui.ctx(), id, note);
    }
    if follow.is_some() {
        plugin.ui.selected = follow;
    }
    if let Some(board) = elsewhere.filter(|_| go_there) {
        plugin.go_to_board(board.clone());
    }
    let now = out.state.clamped_offset().y > 0.5;
    if now != scrolled {
        ui.data_mut(|d| d.insert_temp(body, now));
        ui.ctx().request_repaint();
    }
}

/// The words the open `task` was searched for by. They stay marked until the person does
/// something: the first key or press after it was opened.
fn found_words<'a>(
    plugin: &mut TasksPlugin,
    ctx: &egui::Context,
    task: &'a Task,
) -> crate::find::Shown<'a> {
    let about = crate::find::about(task, &task.key(), plugin.board().boards_of(task).next());
    let opened = &mut plugin.ui.opened;
    let did = |e: &egui::Event| {
        matches!(
            e,
            egui::Event::Key { pressed: true, .. }
                | egui::Event::PointerButton { pressed: true, .. }
        )
    };
    let done = |o: &mut crate::find::Opened| {
        o.task != task.id || !o.fresh && ctx.input(|i| i.events.iter().any(did))
    };
    let _ = opened.take_if(done);
    let shown = crate::find::Shown::new(task, &about, opened.as_ref());
    if let Some(o) = opened {
        if std::mem::take(&mut o.fresh) {
            // The press that opened it is over.
            ctx.request_repaint();
        }
    }
    shown
}

/// What the rest of the line needs beside a board's name in the open task: its number, Copy
/// for Claude and ✕.
const BESIDE_BOARD_LINK: f32 = 298.0;

/// "Study ›" before the number of an open task that isn't on the board beside it (T-250).
/// Returns whether it was clicked.
fn board_link(ui: &mut egui::Ui, p: &Palette, board: &str) -> bool {
    let font = egui::FontId::proportional(p.size.note);
    let width = (ui.available_width() - BESIDE_BOARD_LINK).clamp(50.0, 200.0);
    let mut name = egui::text::LayoutJob::simple_singleline(board.to_owned(), font.clone(), p.text);
    name.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let name = ui.painter().layout_job(name);
    let arrow = ui.painter().layout_no_wrap("›".into(), font, p.text);
    let (pad, gap) = (8.0, 5.0);
    let size = egui::vec2(
        name.size().x + gap + arrow.size().x + 2.0 * pad,
        name.size().y + 4.0,
    );
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| {
        let text = format!("Go to the board {board}");
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text)
    });
    let fill = if r.hovered() { 0.45 } else { 0.25 };
    ui.painter().rect(
        rect,
        p.corner.pill,
        p.accent.gamma_multiply(fill),
        Stroke::new(1.0, p.accent),
        egui::StrokeKind::Inside,
    );
    let at = rect.left_center() + egui::vec2(pad, -name.size().y / 2.0);
    let after = at + egui::vec2(name.size().x + gap, 0.0);
    ui.painter().galley(at, name, p.text);
    ui.painter().galley(after, arrow, p.text);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "This task is on {board}. Click to go to that board"
        ))
        .clicked()
}

/// To do / In progress / Done in the task panel. Returns the one that was clicked.
fn status_row(ui: &mut egui::Ui, p: &Palette, now: Status) -> Option<Status> {
    if p.style.statuses != Statuses::Buttons {
        let names = Status::ALL.map(Status::label);
        let i = theme::switch(ui, p, &names, place(now), status_color(p, now))?;
        return Some(Status::ALL[i]);
    }
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for s in Status::ALL {
            let on = now == s;
            let (fill, text, line) = if on {
                (status_color(p, s), p.on_fill, status_color(p, s))
            } else {
                (Color32::TRANSPARENT, p.text, p.line)
            };
            let btn = egui::Button::new(RichText::new(s.label()).color(text))
                .fill(fill)
                .stroke(Stroke::new(1.0, line))
                .corner_radius(p.corner.pill);
            if ui.add(btn).clicked() && !on {
                clicked = Some(s);
            }
        }
    });
    clicked
}

/// The description: a field like any other, with links that can be clicked (T-203).
/// Returns the task whose key was clicked, too.
fn description_field(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    text: &mut String,
    found: &crate::find::Shown<'_>,
) -> (egui::Response, Option<u64>) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let v = ui.visuals();
    let color = v
        .override_text_color
        .unwrap_or_else(|| v.widgets.inactive.text_color());
    let line_height = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().extra_text_line_spacing;
    let mut layout = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
        let text = text.as_str();
        let links = links::in_task(board, task.id, text);
        let mut job = links::job(text, &links, &font, color, p);
        job.wrap.max_width = width;
        job.keep_trailing_whitespace = true;
        for s in &mut job.sections {
            s.format.line_height = Some(line_height);
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let has_links = !links::in_task(board, task.id, text).is_empty();
    let mut field = TextEdit::multiline(text)
        .id_salt(("task-description", task.id))
        .hint_text("What needs to be done? Links, acceptance criteria…")
        .desired_rows(5)
        .desired_width(f32::INFINITY);
    if has_links {
        field = field.layouter(&mut layout);
    }
    let out = field.show(ui);
    let resp = out.response.response;
    let links = links::in_task(board, task.id, text);
    let drawn = (&*out.galley, out.galley_pos);
    found.mark(ui, p, Place::Description, text, drawn);
    let edited = resp.has_focus();
    let id = resp.id.with("links");
    let open = links::follow(ui, p, board, id, text, &links, drawn, edited);
    (resp, open)
}

#[cfg(test)]
mod tests {
    use super::{
        egui, offered_tags, save_typed, tags_that_fit, why_no_cards, Board, Draft, Status, Task,
        TasksPlugin, View,
    };
    use hubba_core::Plugin as _;
    use serde_json::json;

    use crate::safety_ui::tests::frame;

    fn click(p: &mut TasksPlugin, ctx: &egui::Context, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(p, ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(p, ctx, vec![button(true)]);
        frame(p, ctx, vec![button(false)]);
    }

    fn write(p: &mut TasksPlugin, ctx: &egui::Context, text: &str) {
        for c in text.chars() {
            frame(p, ctx, vec![egui::Event::Text(c.into())]);
        }
    }

    /// The mouse takes hold at `from` and lets go at `to`, in a window this wide.
    fn drag(p: &mut TasksPlugin, ctx: &egui::Context, window: f32, from: f32, to: f32) {
        let button = |x, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, 400.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let at = |x| egui::Event::PointerMoved(egui::pos2(x, 400.0));
        for event in [
            at(from),
            button(from, true),
            at(f32::midpoint(from, to)),
            at(to),
            button(to, false),
        ] {
            frame_of(p, ctx, window, vec![event]);
        }
    }

    /// Draws the page; returns how wide the open task's panel is.
    fn frame_of(p: &mut TasksPlugin, ctx: &egui::Context, w: f32, events: Vec<egui::Event>) -> f32 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut width = 0.0;
        let mut full = ctx.run_ui(input, |ui| {
            p.ui(ui);
            width = hubba_core::plugin::take_side_panel(ui.ctx());
        });
        full.textures_delta.clear();
        width.round()
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn the_open_tasks_panel_stays_as_wide_as_it_was_dragged() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("panel-width");
        p.ui.selected = Some(1);
        let ctx = egui::Context::default();
        assert_eq!(frame_of(&mut p, &ctx, 1600.0, vec![]), 380.0);
        drag(&mut p, &ctx, 1600.0, 1220.0, 1050.0);
        assert_eq!(frame_of(&mut p, &ctx, 1600.0, vec![]), 550.0);

        // hubba is started again, first in windows with less room.
        let mut p = TasksPlugin::new(&hubba_core::PluginContext::new(&dir));
        p.ui.selected = Some(1);
        let ctx = egui::Context::default();
        assert_eq!(frame_of(&mut p, &ctx, 1200.0, vec![]), 540.0);
        // No room to make it wider: a try doesn't make it narrower the next time.
        drag(&mut p, &ctx, 1200.0, 660.0, 400.0);
        // Over the board, where it slides in.
        for _ in 0..60 {
            frame_of(&mut p, &ctx, 600.0, vec![]);
        }
        assert_eq!(frame_of(&mut p, &ctx, 600.0, vec![]), 540.0);
        assert_eq!(frame_of(&mut p, &ctx, 1600.0, vec![]), 550.0);
        p.ui.selected = None;
        frame_of(&mut p, &ctx, 1600.0, vec![]);
        p.ui.selected = Some(2);
        assert_eq!(frame_of(&mut p, &ctx, 1600.0, vec![]), 550.0, "every task");
        // It can be dragged over the board too.
        for _ in 0..60 {
            frame_of(&mut p, &ctx, 1000.0, vec![]);
        }
        drag(&mut p, &ctx, 1000.0, 450.0, 600.0);
        assert_eq!(frame_of(&mut p, &ctx, 1000.0, vec![]), 400.0);
        assert_eq!(p.view.get().panel_width, Some(400.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// "Answered" (T-241): one click ends the mark, in the open task and on the card, and
    /// doesn't open the task. "Undo" brings the question back.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn one_click_says_that_a_question_is_answered() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("answered");
        let ctx = egui::Context::default();
        let ask = serde_json::json!({"id": 1, "question": "2 or 3 days?"});
        let waits = |p: &TasksPlugin| p.board().get(1).unwrap().waiting().is_some();
        // (Whether the task is open, and the button there.)
        let on_card = super::card_key(1).with("answered");
        let in_task = egui::Id::unique(("question", 1_u64, "answered"));
        for (open, button) in [(None, on_card), (Some(1), in_task)] {
            p.call_tool("ask_person", ask.clone()).unwrap();
            assert!(waits(&p));
            p.ui.selected = open;
            frame(&mut p, &ctx, vec![]);
            frame(&mut p, &ctx, vec![]);
            let button = ctx.read_response(button).expect("a button").rect;
            click(&mut p, &ctx, button.center());
            assert!(!waits(&p), "no button with {open:?} open");
            assert_eq!(p.ui.selected, open);
            let undo = egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            };
            frame(&mut p, &ctx, vec![undo]);
            assert!(waits(&p), "undone");
            assert_eq!(p.board().get(1).unwrap().notes.len(), 1);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// T-267: "Answer" opens the task with the cursor where the answer goes, also from the
    /// AI notes and when the task is open already.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn answer_leads_to_the_note_field() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("answer");
        let ctx = egui::Context::default();
        let ask = json!({"id": 1, "question": "2 or 3 days?"});
        p.call_tool("ask_person", ask).unwrap();
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, vec![]);
        let at = |id| ctx.read_response(id).expect("a button").rect.center();
        click(&mut p, &ctx, at(super::card_key(1).with("answer")));
        assert_eq!(p.ui.selected, Some(1));
        frame(&mut p, &ctx, vec![]);
        write(&mut p, &ctx, "3");
        assert_eq!(p.ui.draft.new_note, "3");

        ctx.memory_mut(egui::Memory::stop_text_input);
        p.ui.draft.notes.ai = true;
        frame(&mut p, &ctx, vec![]);
        click(
            &mut p,
            &ctx,
            at(egui::Id::unique(("question", 1_u64, "answer"))),
        );
        frame(&mut p, &ctx, vec![]);
        write(&mut p, &ctx, "!");
        assert_eq!(p.ui.draft.new_note, "3!");
        assert!(p.board().get(1).unwrap().waiting().is_some(), "not sent");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// T-250: a task from another board says which, and a click shows that board.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn an_open_task_from_another_board_leads_there() {
        let (dir, mut p, ctx) = writing("board-link");
        p.store.update(|b| {
            b.create_board("Work").unwrap();
            b.create_board("Study").unwrap();
            b.move_to_board(1, "Work").unwrap();
            let id = b.create("Old exam").id;
            b.move_to_board(id, "Study").unwrap();
        });
        let other = p.board().tasks.iter().find(|t| t.title == "Old exam");
        let other = other.unwrap().id;
        p.go_to_board("Work".into());
        // Looks for the name along the top of the panel. Returns the board shown then.
        let look = |p: &mut TasksPlugin, id| {
            p.ui.selected = Some(id);
            for y in (20u8..90).step_by(6) {
                click(p, &ctx, egui::pos2(955.0, f32::from(y)));
            }
            p.view.get().board.clone().unwrap()
        };
        assert_eq!(look(&mut p, 1), "Work", "on its own board there is none");
        assert_eq!(look(&mut p, other), "Study");
        assert_eq!(p.ui.selected, Some(other), "it stays open");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The next task opens at its top, however far down the last one was read (T-258).
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn another_task_opens_at_its_top() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("task-top");
        let ctx = egui::Context::default();
        for id in [1, 2] {
            p.store.update(|b| {
                b.get_mut(id).unwrap().description = "line\n".repeat(200);
            });
        }
        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        let down = |ctx: &egui::Context| {
            let id = egui::Id::unique("task-detail-scrolled");
            ctx.data(|d| d.get_temp::<bool>(id)) == Some(true)
        };
        assert!(!down(&ctx));
        let over = egui::Event::PointerMoved(egui::pos2(1050.0, 600.0));
        frame(&mut p, &ctx, vec![over]);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -900.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, &ctx, vec![wheel]);
        for _ in 0..30 {
            frame(&mut p, &ctx, vec![]);
        }
        assert!(down(&ctx), "the same task stays where it was");
        p.ui.selected = Some(2);
        frame(&mut p, &ctx, vec![]);
        assert!(!down(&ctx));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The first task is open with the cursor in its description, where "a" was written.
    fn writing(name: &str) -> (std::path::PathBuf, TasksPlugin, egui::Context) {
        let (dir, mut p) = crate::safety_ui::tests::plugin(name);
        let ctx = egui::Context::default();
        hubba_core::edit::install(&ctx);
        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        // Somewhere down the middle of the panel.
        for y in (200u16..700).step_by(20) {
            click(&mut p, &ctx, egui::pos2(1050.0, f32::from(y)));
            write(&mut p, &ctx, "a");
            if p.board().get(1).unwrap().description == "a" {
                return (dir, p, ctx);
            }
        }
        panic!("no description field");
    }

    fn in_file(dir: &std::path::Path) -> Task {
        let p = TasksPlugin::new(&hubba_core::PluginContext::new(dir));
        p.board().get(1).unwrap().clone()
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn what_is_typed_shows_at_once_and_is_saved_when_the_field_is_left() {
        let (dir, mut p, ctx) = writing("typed");
        save_typed(&mut p);
        let before = in_file(&dir);
        let file = p.store.path().metadata().unwrap().modified().unwrap();
        write(&mut p, &ctx, "bc");
        assert_eq!(p.board().get(1).unwrap().description, "abc");
        // (Unless this computer was so slow that it was time to save.)
        if p.ui.draft.typed.is_some() {
            assert_eq!(p.store.path().metadata().unwrap().modified().unwrap(), file);
            assert_eq!(in_file(&dir).description, before.description);
        }
        // A click on the board.
        click(&mut p, &ctx, egui::pos2(500.0, 880.0));
        assert_eq!(in_file(&dir).description, "abc");
        assert!(p.ui.draft.typed.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn what_is_typed_survives_another_change_another_page_and_closing() {
        let (dir, mut p, ctx) = writing("typed-shared");
        save_typed(&mut p);
        write(&mut p, &ctx, "b");
        // An AI changes the same task before that is saved.
        let mut agent = TasksPlugin::new(&hubba_core::PluginContext::new(&dir));
        let note = json!({"id": 1, "text": "Started"});
        agent.call_tool("add_note", note).unwrap();
        // Another page is shown: only `refresh` is called now.
        p.refresh();
        let t = in_file(&dir);
        assert_eq!((t.description.as_str(), t.notes.len()), ("ab", 1));

        write(&mut p, &ctx, "c");
        p.ui.selected = Some(2);
        frame(&mut p, &ctx, vec![]);
        assert_eq!(in_file(&dir).description, "abc", "another task was opened");

        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        p.store
            .change_unsaved(|b| b.get_mut(1).unwrap().description = "abcd".into());
        p.ui.draft.description = "abcd".into();
        let t = p.board().get(1).unwrap().clone();
        p.ui.draft.typed(super::DESCRIPTION, &t, "abcd", "");
        drop(p);
        assert_eq!(in_file(&dir).description, "abcd", "hubba was closed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-259: Esc puts the description back as it was, and "Undo" the new one.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn esc_puts_the_old_description_back() {
        let (dir, mut p, ctx) = writing("description-esc");
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let esc = || vec![key(egui::Key::Escape, egui::Modifiers::NONE)];
        let undo = || vec![key(egui::Key::Z, egui::Modifiers::COMMAND)];
        // Left by a click: saved, and what Esc goes back to the next time.
        click(&mut p, &ctx, egui::pos2(500.0, 880.0));
        assert_eq!(in_file(&dir).description, "a");
        for y in (200u16..700).step_by(20) {
            click(&mut p, &ctx, egui::pos2(1050.0, f32::from(y)));
            write(&mut p, &ctx, "b");
            if p.board().get(1).unwrap().description != "a" {
                break;
            }
        }
        save_typed(&mut p);
        let new = in_file(&dir).description;
        assert_eq!(new.len(), 2, "saved on a pause");
        frame(&mut p, &ctx, esc());
        assert_eq!(in_file(&dir).description, "a");
        assert_eq!(
            p.ui.selected,
            Some(1),
            "the first Esc only leaves the field"
        );
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, undo());
        assert_eq!(in_file(&dir).description, new);
        frame(&mut p, &ctx, vec![]);
        assert_eq!(p.ui.draft.description, new);
        assert!(p.board().conflicts.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-262: a board's name isn't added as a tag, and nothing moves by itself.
    #[test]
    fn a_boards_name_as_a_new_tag_asks_first() {
        let mut b = Board::default();
        for name in ["Work", "Study", "Garden app"] {
            b.create_board(name).unwrap();
        }
        let id = b.create("x").id;
        b.get_mut(id).unwrap().tags = vec!["Work".into()];
        let t = b.get(id).unwrap();
        let read = |text: &str| {
            let (tags, left) = super::new_tags(&b, t, text);
            (tags.unwrap_or_default().join(","), left.text, left.board)
        };
        let no = String::new;
        let study = Some("Study".to_owned());
        assert_eq!(read("study"), (no(), "Study".into(), study.clone()));
        assert_eq!(
            read("bug, Study"),
            ("Work,bug".into(), "Study".into(), study)
        );
        let garden = "Garden app".to_owned();
        assert_eq!(read(" garden app "), (no(), garden.clone(), Some(garden)));
        assert_eq!(read("Study-notes"), ("Work,Study-notes".into(), no(), None));
        assert_eq!(read("work"), (no(), no(), None), "its own board");
    }

    /// T-263: the first Tab goes into the open task, and to the answer if an AI asked.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn tab_starts_in_the_open_task() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("tab-starts");
        let ctx = egui::Context::default();
        let tab = || {
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        p.ui.selected = Some(1);
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, tab());
        write(&mut p, &ctx, "!");
        assert_eq!(p.board().get(1).unwrap().title, "A!");
        // The next one goes on from there.
        frame(&mut p, &ctx, tab());
        write(&mut p, &ctx, "?");
        assert_eq!(p.board().get(1).unwrap().title, "A!");

        let ask = json!({"id": 2, "question": "2 or 3 days?"});
        p.call_tool("ask_person", ask).unwrap();
        ctx.memory_mut(egui::Memory::stop_text_input);
        p.ui.selected = Some(2);
        frame(&mut p, &ctx, vec![]);
        p.ui.draft.notes.ai = true;
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, tab());
        write(&mut p, &ctx, "3");
        assert_eq!(p.ui.draft.new_note, "3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A person writes in the description while an AI writes there too, before what the
    /// person typed was saved (`first`) or between two letters after that. Neither is lost.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn an_ai_writing_in_the_same_field_is_not_written_over() {
        for first in [true, false] {
            let (dir, mut p, ctx) = writing("typed-clash");
            save_typed(&mut p);
            // As every window does.
            let me = crate::sync::Me {
                id: "me".into(),
                name: "PC".into(),
            };
            p.store.update(|b| crate::sync::stamp(b, &me));
            p.refresh();
            if first {
                write(&mut p, &ctx, "b");
            }
            let mut agent = TasksPlugin::new(&hubba_core::PluginContext::new(&dir));
            let theirs = json!({"id": 1, "description": "From the AI"});
            agent.call_tool("update_task", theirs).unwrap();
            p.refresh();
            if !first {
                write(&mut p, &ctx, "b");
            }
            write(&mut p, &ctx, "c");
            save_typed(&mut p);
            let list = agent.call_tool("list_conflicts", json!({})).unwrap();
            let c = &list["conflicts"][0];
            assert_eq!(in_file(&dir).description, "abc", "{first}");
            assert_eq!(list["conflicts"].as_array().unwrap().len(), 1, "{list}");
            assert!(c.to_string().contains("From the AI"), "{c}");
            assert!(c.to_string().contains(crate::sync::AN_AI), "{c}");
            // Choosing the AI's text brings it back, also in the field.
            let other = json!({"id": 1, "keep": "other"});
            agent.call_tool("resolve_conflict", other).unwrap();
            p.ui.selected = Some(2);
            p.refresh();
            frame(&mut p, &ctx, vec![]);
            assert_eq!(in_file(&dir).description, "From the AI");
            assert!(p.ui.draft.typed.is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Deleted by an AI before what was typed is saved: it is in the trash as written.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn what_was_typed_in_a_task_that_is_deleted_goes_to_the_trash_with_it() {
        let (dir, mut p, ctx) = writing("typed-deleted");
        save_typed(&mut p);
        write(&mut p, &ctx, "b");
        TasksPlugin::new(&hubba_core::PluginContext::new(&dir))
            .store
            .update(|b| b.remove(1));
        p.refresh();
        assert!(p.board().get(1).is_none());
        assert_eq!(p.board().deleted[0].description, "ab");
        assert!(p.board().conflicts.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-257: a ring drawn on a picture becomes a picture of its own, and the answer.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_ring_on_a_picture_answers_a_question() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("ring");
        let ctx = egui::Context::default();
        let id = p.board().tasks[0].id;
        let pic = p
            .images
            .save_rgba(600, 400, vec![90; 600 * 400 * 4])
            .unwrap();
        p.store.update(|b| {
            let t = b.get_mut(id).unwrap();
            t.set_status(Status::InProgress);
            t.add_image(pic.clone());
            let ask = json!({"question": "Which one is it?", "author": "Codex"});
            crate::asking::ask(t, &ask).unwrap();
        });
        p.ui.selected = Some(id);
        frame(&mut p, &ctx, vec![]);
        p.ui.pictures.look_at(&pic.id);
        // The picture is opened in the background.
        for _ in 0..200 {
            frame(&mut p, &ctx, vec![]);
            std::thread::sleep(super::Duration::from_millis(5));
            if p.ui.pictures.is_shown(&pic.id) {
                break;
            }
        }
        for _ in 0..3 {
            frame(&mut p, &ctx, vec![]);
        }
        let middle = ctx.content_rect().center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let to = middle + egui::vec2(80.0, 10.0);
        let draw = |p: &mut TasksPlugin| {
            frame(p, &ctx, vec![egui::Event::PointerMoved(middle)]);
            frame(p, &ctx, vec![button(middle, true)]);
            for k in 1..=4_u8 {
                let at = middle.lerp(to, f32::from(k) / 4.0);
                frame(p, &ctx, vec![egui::Event::PointerMoved(at)]);
            }
            frame(p, &ctx, vec![button(to, false)]);
        };
        draw(&mut p);
        assert!(p.ui.pictures.drawn(), "a line is there");
        // Esc takes only the line away.
        let key = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, &ctx, vec![key]);
        assert!(!p.ui.pictures.drawn() && p.ui.pictures.is_shown(&pic.id));
        assert_eq!(p.ui.selected, Some(id), "the task stays open");

        draw(&mut p);
        let input = egui::RawInput {
            screen_rect: Some(ctx.content_rect()),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| p.ui(ui));
        out.textures_delta.clear();
        let save = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Answer with this" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        });
        click(&mut p, &ctx, save.expect("the button"));
        for _ in 0..200 {
            frame(&mut p, &ctx, vec![]);
            std::thread::sleep(super::Duration::from_millis(5));
            if p.board().get(id).unwrap().images().count() == 2 {
                break;
            }
        }
        let copy = p.board().get(id).unwrap().images().last().unwrap();
        assert_eq!(copy.ring_on.as_deref(), Some(pic.id.as_str()));
        assert_eq!(p.ui.draft.new_note, super::POINTS);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-255: a narrow window says where the last card of a column went, and leads there.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn an_empty_column_in_a_narrow_window_leads_to_its_last_card() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("last-card");
        let ctx = egui::Context::default();
        let id = p.board().tasks[0].id;
        p.store.update(|b| {
            b.tasks.truncate(1);
            b.get_mut(id).unwrap().set_status(Status::InProgress);
        });
        p.ui.column = Status::InProgress;
        let link = |p: &mut TasksPlugin| {
            let mut found = None;
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 900.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| p.ui(ui));
                out.textures_delta.clear();
                found = out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "View in Done" => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                });
            }
            found
        };
        assert!(link(&mut p).is_none());
        p.store
            .update(|b| b.get_mut(id).unwrap().set_status(Status::Done));
        let at = link(&mut p).expect("the way to Done");
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            frame_of(&mut p, &ctx, 600.0, events);
        }
        assert_eq!(p.ui.column, Status::Done);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn the_bar_between_columns_is_as_tall_as_the_taller_one() {
        let (dir, mut p) = crate::safety_ui::tests::plugin("column-bar");
        let ctx = egui::Context::default();
        let bar = |p: &mut TasksPlugin, i: usize| {
            for _ in 0..3 {
                frame(p, &ctx, vec![]);
            }
            let id = egui::Id::unique(("tasks-column-edge", i));
            ctx.read_response(id).expect("a bar").rect.height()
        };
        // Few cards, and Done folded: both bars end with "In progress", far up the page.
        let (first, second) = (bar(&mut p, 1), bar(&mut p, 2));
        assert!((100.0..400.0).contains(&first), "{first}");
        assert!((100.0..=first).contains(&second), "{second}");
        // More cards in one of its columns: taller. The other bar stays.
        for i in 0..4 {
            let task = json!({ "title": format!("Task {i}"), "status": "todo" });
            p.call_tool("create_task", task).unwrap();
        }
        assert!(bar(&mut p, 1) > first + 50.0);
        assert!((bar(&mut p, 2) - second).abs() < 1.0);
        // Done opened fills the page, and so does the bar beside it.
        p.view.update(|v| v.set_collapsed(Status::Done, false));
        assert!(bar(&mut p, 2) > 500.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fields_nobody_is_in_show_what_is_saved() {
        let mut b = Board::default();
        b.create("Old");
        let mut d = Draft::default();
        d.load(b.get(1).unwrap(), None);
        d.title_focused = true;
        d.title = "Being typ".into();
        let t = b.get_mut(1).unwrap();
        (t.title, t.description) = ("New".into(), "From an agent".into());
        d.follow(b.get(1).unwrap());
        assert_eq!(d.title, "Being typ");
        assert_eq!(d.description, "From an agent");
    }

    #[test]
    fn only_a_board_nobody_has_used_says_how_to_start() {
        let mut b = Board::default();
        b.create_board("Web").unwrap();
        b.create_board_with("Diary", &[], true, None).unwrap();
        let mut view = View {
            board: Some("Web".into()),
            ..View::default()
        };
        let todo = |b: &Board, v: &View| why_no_cards(b, v, Status::Todo, &[]);
        assert!(todo(&b, &view).unwrap().contains("your AI"));
        assert_eq!(why_no_cards(&b, &view, Status::Done, &[]), None);
        view.board = Some("Diary".into());
        assert!(!todo(&b, &view).unwrap().contains("your AI"));

        view.board = Some("Web".into());
        b.create("A").tags = vec!["Web".into()];
        assert_eq!(todo(&b, &view), None);
    }

    #[test]
    fn no_board_is_offered_as_a_tag() {
        let mut b = Board::default();
        b.create_board_with("Web", &["docs".to_owned()], false, None)
            .unwrap();
        b.create_board("Garden").unwrap();
        b.create("A").tags = vec!["Web".into(), "api".into()];
        let t = b.get(1).unwrap();
        let on: Vec<String> = b.boards_of(t).cloned().collect();
        let new: Vec<String> = offered_tags(&b, t, &on)
            .into_iter()
            .map(|x| x.name)
            .filter(|x| !t.tags.contains(x))
            .collect();
        assert_eq!(new, ["docs"]);
    }

    #[test]
    fn all_tags_shown_when_they_fit_in_two_rows() {
        // Two per row in a 100 wide row (40 + 6 + 40).
        assert_eq!(tags_that_fit([40.0; 4], 100.0, 6.0, 2, 30.0), 4);
        assert_eq!(tags_that_fit([], 100.0, 6.0, 2, 30.0), 0);
    }

    #[test]
    fn extra_tags_become_plus_n() {
        // 5 chips need 3 rows: keep 3 and the "+2" chip on row two.
        assert_eq!(tags_that_fit([40.0; 5], 100.0, 6.0, 2, 30.0), 3);
        // A "+N" chip too wide to share a row leaves only the first row of tags.
        assert_eq!(tags_that_fit([40.0; 5], 100.0, 6.0, 2, 70.0), 2);
    }

    #[test]
    fn clicking_the_badge_goes_through_the_waiting_tasks() {
        let mut b = Board::default();
        for asks in [true, false, true] {
            let t = b.create("x");
            t.notes.push(super::Note {
                at: 1,
                author: "Claude".into(),
                text: if asks { "Waiting for you: ok?" } else { "Done" }.into(),
                from_device: None,
            });
        }
        let cards: Vec<&super::Task> = b.tasks.iter().collect();
        assert_eq!(super::waiting_in(&cards), 2);
        let next = |open| super::next_waiting(&cards, open);
        assert_eq!(next(None), Some(1));
        assert_eq!(next(Some(2)), Some(1));
        assert_eq!(next(Some(1)), Some(3));
        assert_eq!(next(Some(3)), Some(1));
        assert_eq!(super::next_waiting(&cards[1..2], None), None);
    }

    #[test]
    fn a_chip_wider_than_the_row_still_takes_one_row() {
        assert_eq!(tags_that_fit([300.0, 40.0], 100.0, 6.0, 2, 30.0), 2);
        assert_eq!(tags_that_fit([300.0, 300.0, 300.0], 100.0, 6.0, 2, 30.0), 1);
    }
}
