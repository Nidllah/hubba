//! "Older versions" of a board in the window (T-178): pick a time on the left and see the
//! whole board as it was then. Tasks that would come back or change are marked, and
//! "Restore all" does it (see [`crate::restore`]), with "Undo" afterwards. Or click one of
//! them and only that one goes back (T-253).

use std::collections::HashMap;

use hubba_core::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Stroke};
use hubba_core::history::Copy;
use hubba_core::theme::{self, soft, FilledButton, Palette, ThemedText};
use hubba_core::time::{days_ago, local_clock, local_datetime};

use crate::model::{Board, Status, Task};
use crate::restore::{self, Changed, Comparison};
use crate::ui::{Action, Mark};
use crate::view::{place, View};
use crate::TasksPlugin;

/// Width of the list of times.
const LIST_W: f32 = 170.0;

/// The page while it is open.
pub struct Versions {
    board: String,
    /// Newest first.
    list: Vec<Copy>,
    /// The picked one's place in `list`.
    picked: usize,
    shown: Option<Shown>,
    /// The chosen card: its task's number in the picked version.
    chosen: Option<u64>,
    /// The board as it was last kept among the versions from here.
    kept: Option<Board>,
}

/// The picked version, read and compared with the board today.
struct Shown {
    picked: usize,
    /// The store's generation it was compared with.
    generation: u64,
    then: Result<Board, String>,
    /// The board to draw: only this board's tasks, as they were.
    preview: Board,
    marks: HashMap<u64, Mark>,
    changes: Comparison,
    missing: Vec<String>,
}

pub fn open(plugin: &mut TasksPlugin) {
    let Some(board) = plugin.view.get().board.clone() else {
        return;
    };
    let mut list = plugin.store.versions();
    list.reverse();
    plugin.ui.selected = None;
    plugin.ui.archive_open = false;
    plugin.ui.versions = Some(Versions {
        board,
        list,
        picked: 0,
        shown: None,
        chosen: None,
        kept: None,
    });
}

/// "14:02" today and yesterday (the list has headings for those), else "21 Dec 18:04".
fn row_label(ts: i64) -> String {
    match days_ago(ts) {
        Some(0 | 1) => local_clock(ts),
        _ => local_datetime(ts),
    }
}

fn heading(ts: i64) -> &'static str {
    match days_ago(ts) {
        Some(0) => "Today",
        Some(1) => "Yesterday",
        _ => "Earlier",
    }
}

/// "today at 14:02", "yesterday at 18:00", "on 21 Dec 18:04".
pub fn when(ts: i64) -> String {
    match days_ago(ts) {
        Some(0) => format!("today at {}", local_clock(ts)),
        Some(1) => format!("yesterday at {}", local_clock(ts)),
        _ => format!("on {}", local_datetime(ts)),
    }
}

/// "2 tasks come back, 1 changes back. 3 newer tasks stay."
fn summary(c: &Comparison) -> String {
    let (back, changed) = (c.back.len(), c.changed.len());
    let mut parts = Vec::new();
    match back {
        0 => {}
        1 => parts.push("1 task comes back".to_owned()),
        n => parts.push(format!("{n} tasks come back")),
    }
    match (changed, back) {
        (0, _) => {}
        (1, 0) => parts.push("1 task changes back".to_owned()),
        (n, 0) => parts.push(format!("{n} tasks change back")),
        (1, _) => parts.push("1 changes back".to_owned()),
        (n, _) => parts.push(format!("{n} change back")),
    }
    if parts.is_empty() {
        return "Nothing to restore: these tasks are the same today.".to_owned();
    }
    let newer = match c.newer {
        0 => String::new(),
        1 => " 1 newer task stays.".to_owned(),
        n => format!(" {n} newer tasks stay."),
    };
    format!(
        "{}.{newer} Click a task to restore only that one.",
        parts.join(", ")
    )
}

/// From the first line of `then` that isn't the same in `now`, on one line: what a long text
/// that was changed far down goes back to.
fn from_change(then: &str, now: &str) -> String {
    let same = then
        .lines()
        .zip(now.lines())
        .take_while(|(a, b)| a == b)
        .count();
    let words = |skip: usize| {
        let lines = then.lines().skip(skip).flat_map(str::split_whitespace);
        lines.collect::<Vec<_>>().join(" ")
    };
    match words(same) {
        // Only more was written since.
        text if text.is_empty() => words(0),
        text if same > 0 => format!("… {text}"),
        text => text,
    }
}

/// What changes on a task, one line each: "Status: Done → In progress". `brief`: for the
/// card, where a long text starts at what is different.
fn details(b: &Board, now: &Task, ch: &Changed, brief: bool) -> String {
    let then = &ch.then;
    let line = |f: &&str| match *f {
        "title" => format!("Title: “{}” → “{}”", now.title, then.title),
        "status" => format!("Status: {} → {}", now.status.label(), then.status.label()),
        "priority" => format!(
            "Priority: {} → {}",
            now.priority.label(),
            then.priority.label()
        ),
        "tags" => format!(
            "Tags: {} → {}",
            b.tags_text(&now.tags, &then.tags),
            b.tags_text(&then.tags, &now.tags)
        ),
        "description" if then.description.trim().is_empty() => "Description: empty again".into(),
        "description" if brief => {
            let text = from_change(&then.description, &now.description);
            format!("Description back to: {text}")
        }
        "description" => {
            let mut text: String = then.description.chars().take(300).collect();
            if text.len() < then.description.len() {
                text.push('…');
            }
            format!("Description back to:\n{text}")
        }
        "steps" => "Steps go back to how they were".into(),
        "ai_notes" => "AI notes go back to how they were".into(),
        "notes" => "Notes are shown as they were then, in full or shortened".into(),
        _ => "A removed picture comes back".into(),
    };
    let mut fields = ch.fields.clone();
    if brief {
        // The long one last: it may be cut off.
        fields.sort_by_key(|f| *f == "description");
    }
    fields.iter().map(line).collect::<Vec<_>>().join("\n")
}

impl Shown {
    fn new(now: &Board, generation: u64, v: &Versions) -> Self {
        let then = restore::load(&v.list[v.picked]);
        let mut s = Self {
            picked: v.picked,
            generation,
            then,
            preview: Board::default(),
            marks: HashMap::new(),
            changes: Comparison::default(),
            missing: Vec::new(),
        };
        s.compare(now, generation, &v.board);
        s
    }

    fn compare(&mut self, now: &Board, generation: u64, board: &str) {
        self.generation = generation;
        self.marks.clear();
        let Ok(then) = &self.then else { return };
        let c = restore::compare(now, then, board);
        self.missing = restore::missing_boards(now, then)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut tasks = c.same.clone();
        // A number of its own for each card: a task that is gone may have had one that
        // another task has now.
        let mut free = now.max_id().max(then.max_id());
        for t in &c.back {
            let mut t = t.clone();
            free += 1;
            let was = std::mem::replace(&mut t.id, free);
            let mark = Mark {
                text: "Comes back",
                details: "It was deleted since".into(),
                brief: "It was deleted since".into(),
                was,
            };
            self.marks.insert(t.id, mark);
            tasks.push(t);
        }
        for ch in &c.changed {
            let text = |brief| {
                now.get(ch.id)
                    .map_or_default(|n| details(now, n, ch, brief))
            };
            let mark = Mark {
                text: "Changes back",
                details: text(false),
                brief: text(true),
                was: ch.was,
            };
            self.marks.insert(ch.id, mark);
            tasks.push(ch.then.clone());
        }
        self.preview = Board {
            tasks,
            boards: now.boards.clone(),
            tag_colors: now.tag_colors.clone(),
            ..Board::default()
        };
        self.changes = c;
    }

    /// The cards of a column: the marked ones first, then as on the board. Archived tasks
    /// only show when marked.
    fn column(&self, status: Status, view: &View) -> Vec<&Task> {
        let marked = |t: &&Task| self.marks.contains_key(&t.id);
        let mut v: Vec<&Task> = self
            .preview
            .tasks
            .iter()
            .filter(|t| t.status == status && t.is_archived() && marked(t))
            .collect();
        v.extend(self.preview.column(status, view.sort(status), &[]));
        v.sort_by_key(|t| !marked(t));
        v
    }
}

/// What was clicked this frame.
enum Do {
    Pick(usize),
    Restore,
    /// Choose this card, or let it go again: its task's number in the version.
    Choose(u64),
    /// Restore only this task.
    RestoreOne(u64),
    /// Bring back a board that doesn't exist today.
    Board(String),
    Close,
}

pub fn page(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(mut v) = plugin.ui.versions.take() else {
        return;
    };
    // Another board was opened (or this one renamed) meanwhile.
    if plugin.view.get().board.as_ref() != Some(&v.board) {
        return;
    }
    if v.list.is_empty() {
        ui.label(
            RichText::new("There are no older versions yet. hubba keeps one now and then as the board changes.")
                .color(p.muted),
        );
        ui.add_space(6.0);
        if crate::ui::back_link(ui, p) {
            return;
        }
        plugin.ui.versions = Some(v);
        return;
    }
    let generation = plugin.store.generation();
    match &mut v.shown {
        Some(s) if s.picked == v.picked => {
            if s.generation != generation {
                s.compare(plugin.store.get(), generation, &v.board);
            }
        }
        _ => v.shown = Some(Shown::new(plugin.store.get(), generation, &v)),
    }
    let Some(shown) = &v.shown else { return };

    let mut clicked = banner(ui, p, &v, shown);
    ui.add_space(10.0);
    let narrow = ui.available_width() < crate::ui::ONE_COLUMN_BELOW - 48.0;
    if narrow {
        if let Some(i) = time_picker(ui, &v) {
            clicked = Some(Do::Pick(i));
        }
        ui.add_space(8.0);
        let view = drawn_view(&v);
        let counts = Status::ALL.map(|s| shown.column(s, &view).len());
        crate::ui::column_switch(ui, p, plugin.ui.shown_column(), counts, [0; 3]);
        ui.add_space(8.0);
        let status = *plugin.ui.shown_column();
        let size = ui.available_size();
        let did = column(ui, p, shown, v.chosen, &view, status, size);
        clicked = did.or(clicked);
    } else {
        let size = ui.available_size();
        ui.horizontal_top(|ui| {
            let gap = ui.spacing().item_spacing.x;
            if let Some(i) = time_list(ui, p, &v, size.y) {
                clicked = Some(Do::Pick(i));
            }
            let w = (size.x - LIST_W - gap * 3.0) / 3.0;
            let view = drawn_view(&v);
            for s in Status::ALL {
                let did = column(ui, p, shown, v.chosen, &view, s, egui::vec2(w, size.y));
                clicked = did.or(clicked.take());
            }
        });
    }

    match clicked {
        None => {}
        Some(Do::Close) => return,
        Some(Do::Pick(i)) => {
            v.picked = i;
            v.chosen = None;
        }
        Some(Do::Restore) => {
            let board = v.board.clone();
            restore(plugin, ui.ctx(), &mut v, &board, None);
            return;
        }
        Some(Do::Choose(was)) => v.chosen = (v.chosen != Some(was)).then_some(was),
        Some(Do::RestoreOne(was)) => {
            // The page stays: there may be more to bring back.
            let board = v.board.clone();
            restore(plugin, ui.ctx(), &mut v, &board, Some(was));
            v.chosen = None;
        }
        Some(Do::Board(name)) => {
            restore(plugin, ui.ctx(), &mut v, &name, None);
        }
    }
    plugin.ui.versions = Some(v);
}

/// How the cards are drawn: as on the board, with its own tag left out.
fn drawn_view(v: &Versions) -> View {
    View {
        board: Some(v.board.clone()),
        ..View::default()
    }
}

/// Take `board` back to the version shown, or only the task that had the number `only` in it.
fn restore(
    plugin: &mut TasksPlugin,
    ctx: &egui::Context,
    v: &mut Versions,
    board: &str,
    only: Option<u64>,
) {
    let Some(Shown { then: Ok(then), .. }) = &v.shown else {
        return;
    };
    // Nobody else saves between the copy and the change.
    let held = plugin.store.hold();
    // Whatever happens, how the board is right now stays among the versions. But not one more
    // for each of ten tasks restored in a row: those would push out other recent versions.
    let now = plugin.store.get();
    let kept = only.is_some_and(|was| {
        (v.kept.as_ref()).is_some_and(|kept| restore::is_kept(kept, now, then, was))
    });
    if !kept {
        match plugin.store.keep_version() {
            Ok(()) => v.kept = Some(plugin.store.get().clone()),
            Err(e) => eprintln!("hubba: could not keep the board as it is now: {e}"),
        }
    }
    let before = plugin
        .store
        .update(|b| restore::restore(b, then, board, only.as_ref().map(std::slice::from_ref)));
    drop(held);
    plugin.ui.external_change = true;
    let what = match only {
        None => format!("“{board}”"),
        Some(was) => {
            let b = plugin.store.get();
            let task = before.task().and_then(|id| b.get(id)).or(then.get(was));
            task.map_or_default(Task::key)
        }
    };
    if before.is_empty() {
        // Someone else did it a moment ago.
        crate::safety_ui::notice(plugin, ctx, format!("{what} is already as it was"));
        return;
    }
    let text = format!("{what} is back as it was {}", when(v.list[v.picked].time));
    crate::safety_ui::restored(plugin, ctx, text, before);
}

/// The strip above the board: which version this is, what restoring it does, and the
/// buttons.
fn banner(ui: &mut egui::Ui, p: &Palette, v: &Versions, shown: &Shown) -> Option<Do> {
    let mut clicked = None;
    let time = v.list[v.picked].time;
    let frame = Frame::new()
        .fill(p.accent.gamma_multiply(0.16))
        .stroke(Stroke::new(1.0, p.accent))
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(14, 9));
    theme::pane(ui, p, frame, |ui| {
        // As tall as its two lines, not as the page.
        let size = egui::vec2(ui.available_width(), 36.0);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            let button = |text: RichText| {
                egui::Button::new(text)
                    .corner_radius(p.corner.button)
                    .min_size(egui::vec2(0.0, 30.0))
            };
            let can = shown.then.is_ok() && !shown.changes.is_empty();
            // A chosen card has the button in the strong colour.
            let restore = if v.chosen.is_some() {
                button(RichText::new("Restore all"))
            } else {
                let text = RichText::new("Restore all").bold(p);
                button(text.color(p.on_accent(can))).filled(p, p.accent)
            };
            if ui
                .add_enabled(can, restore)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Take the whole board back to this. You can undo it")
                .clicked()
            {
                clicked = Some(Do::Restore);
            }
            if ui
                .add(button(RichText::new("Back")))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Back to the board as it is now")
                .clicked()
            {
                clicked = Some(Do::Close);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = format!("The board {}", when(time));
                    ui.label(RichText::new(title).bold(p).color(p.text));
                    let text = match &shown.then {
                        Ok(_) => summary(&shown.changes),
                        Err(e) => format!("This version can't be read ({e})."),
                    };
                    ui.label(RichText::new(text).size(p.size.note).color(p.muted));
                });
            });
        });
    });
    for name in &shown.missing {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let text = format!("The board “{name}” was there then, but not today.");
            ui.label(RichText::new(text).size(p.size.note).color(p.muted));
            if theme::text_button(ui, "Bring it back", p.size.body, theme::Tone::Link)
                .on_hover_text("The board and its tasks, as they were then")
                .clicked()
            {
                clicked = Some(Do::Board(name.clone()));
            }
        });
    }
    clicked
}

/// The times, newest first, under "Today", "Yesterday" and "Earlier".
fn time_list(ui: &mut egui::Ui, p: &Palette, v: &Versions, height: f32) -> Option<usize> {
    let mut clicked = None;
    panel(
        ui,
        p,
        p.board.columns[0],
        egui::vec2(LIST_W, height),
        8,
        |ui| {
            ScrollArea::vertical()
                .id_salt("hubba-tasks-versions")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut last = "";
                    for (i, c) in v.list.iter().enumerate() {
                        let h = heading(c.time);
                        if h != last {
                            ui.add_space(if last.is_empty() { 2.0 } else { 10.0 });
                            theme::section_label(ui, p, h);
                            last = h;
                        }
                        let row = egui::Button::selectable(i == v.picked, row_label(c.time))
                            .corner_radius(p.corner.sign)
                            .min_size(egui::vec2(ui.available_width(), 30.0));
                        if ui
                            .add(row)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            clicked = Some(i);
                        }
                    }
                });
        },
    );
    clicked
}

/// The same as a drop-down, for a narrow window.
fn time_picker(ui: &mut egui::Ui, v: &Versions) -> Option<usize> {
    let mut picked = v.picked;
    let label = |i: usize| {
        let t = v.list[i].time;
        match heading(t) {
            "Earlier" => row_label(t),
            h => format!("{h} {}", row_label(t)),
        }
    };
    egui::ComboBox::from_id_salt("hubba-tasks-versions")
        .selected_text(label(picked))
        .show_ui(ui, |ui| {
            for i in 0..v.list.len() {
                ui.selectable_value(&mut picked, i, label(i));
            }
        })
        .response
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    (picked != v.picked).then_some(picked)
}

/// A rounded box as the board's columns have.
fn panel(
    ui: &mut egui::Ui,
    p: &Palette,
    fill: Color32,
    size: egui::Vec2,
    pad: i8,
    add: impl FnOnce(&mut egui::Ui),
) {
    ui.allocate_ui_with_layout(size, Layout::top_down_justified(Align::Min), |ui| {
        let frame = Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, p.sheet_line))
            .corner_radius(p.corner.column)
            .inner_margin(Margin::same(pad));
        theme::pane(ui, p, frame, |ui| {
            let pad = f32::from(pad) * 2.0 + 2.0;
            ui.set_width((size.x - pad).max(0.0));
            ui.set_height((size.y - pad).max(0.0));
            add(ui);
        });
    });
}

fn column(
    ui: &mut egui::Ui,
    p: &Palette,
    shown: &Shown,
    chosen: Option<u64>,
    view: &View,
    status: Status,
    size: egui::Vec2,
) -> Option<Do> {
    let cards = shown.column(status, view);
    let mut marks = shown.marks.iter();
    let chosen = marks
        .find(|(_, m)| Some(m.was) == chosen)
        .map(|(id, _)| *id);
    let mut actions = Vec::new();
    let fill = p.board.columns[place(status)];
    panel(ui, p, fill, size, 12, |ui| {
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(9.0, 20.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), 4.5, crate::ui::status_color(p, status));
            ui.label(RichText::new(status.label()).bold(p).color(p.text));
            ui.label(RichText::new(cards.len().to_string()).color(soft(p.muted, p.detail.counts)));
        });
        ui.add_space(6.0);
        ScrollArea::vertical()
            .id_salt(("hubba-tasks-old-column", status.as_str(), shown.picked))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::ui::card_list(
                    ui,
                    p,
                    &p.board,
                    &shown.preview,
                    view,
                    &cards,
                    chosen,
                    crate::ui::Kept::Old(&shown.marks),
                    &mut actions,
                );
            });
    });
    let was = |id: u64| shown.marks.get(&id).map(|m| m.was);
    actions.into_iter().find_map(|a| match a {
        Action::Select(id) => was(id).map(Do::Choose),
        Action::Restore(id) => was(id).map(Do::RestoreOne),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubba_core::egui::{pos2, vec2, Event, Pos2, Rect};
    use hubba_core::serde_json::json;
    use hubba_core::{Plugin, PluginContext};

    fn frame(p: &mut TasksPlugin, ctx: &egui::Context, width: f32, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 900.0))),
            events,
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| p.ui(ui));
        full.textures_delta.clear();
    }

    /// Open the page, see what comes back, press Restore, and take it back again.
    #[test]
    fn the_board_as_it_was_is_shown_restored_and_undone() {
        let dir = std::env::temp_dir().join(format!("hubba-versions-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        p.call_tool("create_board", json!({"name": "Garden"}))
            .unwrap();
        for title in ["Water", "Seeds"] {
            p.call_tool("create_task", json!({"title": title})).unwrap();
        }
        p.view.update(|v| v.board = Some("Garden".into()));
        p.store.keep_version().unwrap();
        p.store.update(|b| {
            b.remove(1);
            b.get_mut(2).unwrap().status = Status::Done;
        });

        let ctx = egui::Context::default();
        open(&mut p);
        for width in [1300.0, 500.0, 1300.0] {
            frame(&mut p, &ctx, width, vec![]);
            frame(&mut p, &ctx, width, vec![]);
        }
        let shown = p.ui.versions.as_ref().unwrap().shown.as_ref().unwrap();
        assert_eq!(
            summary(&shown.changes),
            "1 task comes back, 1 changes back. Click a task to restore only that one."
        );
        let view = View::default();
        assert_eq!(shown.column(Status::Todo, &view).len(), 2);
        let marks: Vec<&str> = shown.marks.values().map(|m| m.details.as_str()).collect();
        assert!(marks.contains(&"Status: Done → To do"), "{marks:?}");

        // "Restore" is at the right end of the strip under the title.
        let mut y = 40.0;
        while p.ui.versions.is_some() && y < 200.0 {
            let pos = pos2(1300.0 - 24.0 - 14.0 - 25.0, y);
            frame(&mut p, &ctx, 1300.0, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let click = Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(&mut p, &ctx, 1300.0, vec![click]);
            }
            y += 10.0;
        }
        assert!(p.ui.versions.is_none(), "back on the board");
        assert_eq!(p.board().tasks.len(), 2);
        assert_eq!(p.board().get(2).unwrap().status, Status::Todo);

        let undo = Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(&mut p, &ctx, 1300.0, vec![undo]);
        assert_eq!(p.board().tasks.len(), 1);
        assert_eq!(p.board().get(2).unwrap().status, Status::Done);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-253: choose a card, press its button: that task goes back and the page stays.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn one_card_is_restored_and_undone() {
        let dir = std::env::temp_dir().join(format!("hubba-one-back-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        p.call_tool("create_board", json!({"name": "Garden"}))
            .unwrap();
        for title in ["Water", "Seeds", "Share"] {
            p.call_tool("create_task", json!({"title": title})).unwrap();
        }
        p.view.update(|v| v.board = Some("Garden".into()));
        p.store.keep_version().unwrap();
        p.store.update(|b| {
            b.remove(1);
            b.get_mut(2).unwrap().description = "gone wrong".into();
            b.get_mut(3).unwrap().description = "gone wrong".into();
        });
        let ctx = egui::Context::default();
        let click = |p: &mut TasksPlugin, pos| {
            frame(p, &ctx, 1300.0, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let click = Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(p, &ctx, 1300.0, vec![click]);
            }
            frame(p, &ctx, 1300.0, vec![]);
        };
        let chosen = |p: &TasksPlugin| p.ui.versions.as_ref().unwrap().chosen;
        open(&mut p);
        let versions = p.ui.versions.as_ref().unwrap().list.len();
        frame(&mut p, &ctx, 1300.0, vec![]);
        frame(&mut p, &ctx, 1300.0, vec![]);

        let place = |part: &str| {
            let id = crate::ui::card_key(2).with(part);
            ctx.read_response(id).map(|r| r.rect)
        };
        // A click on the card chooses it, another one lets it go.
        let card = place("old").unwrap().center_top() + vec2(0.0, 30.0);
        for now in [Some(2), None, Some(2)] {
            click(&mut p, card);
            assert_eq!(chosen(&p), now);
        }
        assert_eq!(p.board().get(2).unwrap().description, "gone wrong");
        click(&mut p, place("restore").unwrap().center());
        let back = |p: &TasksPlugin| p.board().get(2).unwrap().description.is_empty();
        assert!(back(&p));
        assert_eq!(chosen(&p), None);
        assert!(p.board().get(1).is_none(), "the others are left alone");
        assert_eq!(p.board().get(3).unwrap().description, "gone wrong");
        let shown = p.ui.versions.as_ref().unwrap().shown.as_ref().unwrap();
        assert_eq!(
            (shown.changes.back.len(), shown.changes.changed.len()),
            (1, 1)
        );

        // The next one in a row needs no copy of its own.
        let kept = p.store.versions().len();
        assert_eq!(kept, versions + 1);
        let mut v = p.ui.versions.take().unwrap();
        restore(&mut p, &ctx, &mut v, "Garden", Some(1));
        assert!(p.board().get(1).is_some());
        assert_eq!(p.store.versions().len(), kept);
        // But one that was written in since does.
        p.store
            .update(|b| b.get_mut(3).unwrap().description = "newer".into());
        restore(&mut p, &ctx, &mut v, "Garden", Some(3));
        assert_eq!(p.store.versions().len(), kept + 1);

        p.ui.versions = Some(v);
        let undo = Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(&mut p, &ctx, 1300.0, vec![undo]);
        assert_eq!(p.board().get(3).unwrap().description, "newer");
        assert!(p.board().get(1).is_some() && back(&p), "only the last one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_text_starts_where_it_differs() {
        assert_eq!(from_change("a\nb\nc", "a\nx\nc"), "… b c");
        assert_eq!(from_change("172 cm\nwide", "180 cm\nwide"), "172 cm wide");
        assert_eq!(from_change("a\nb", "a\nb\nc"), "a b");
    }

    #[test]
    fn what_a_restore_does_in_words() {
        let mut c = Comparison::default();
        assert!(summary(&c).starts_with("Nothing to restore"));
        c.back = vec![Board::default().create("a").clone(); 2];
        c.newer = 3;
        assert!(summary(&c).starts_with("2 tasks come back. 3 newer tasks stay."));
    }
}
