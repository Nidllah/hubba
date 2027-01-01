//! What the search bar shows of the tasks: the line where the words are, which the task
//! then opens at (T-251), and what it lists before anything is typed (T-254).

use hubba_core::egui::{self, Align, Galley, Pos2, Rect};
use hubba_core::search::{Matcher, SearchLine, Spot};
use hubba_core::theme::Palette;
use hubba_core::time::now_unix;
use hubba_core::{StartGroup, StartItem};

use crate::links::boxes;
use crate::model::{answered_question, Board, Note, Status, Task};
use crate::TasksPlugin;

/// The most questions listed before anything is typed, and the most rows in all.
const QUESTIONS: usize = 8;
const ROWS: usize = 12;
/// "Since yesterday", in seconds.
const DAY: i64 = 24 * 60 * 60;

/// Whose text something is, in the open task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place<'a> {
    Tag,
    Description,
    /// By its id.
    Step(&'a str),
    /// Where it is in [`Task::notes`].
    Note(usize),
    /// By its id: its title, or its text.
    AiTitle(&'a str),
    AiNote(&'a str),
}

/// What was searched for, in the task that was opened from the search bar.
pub(crate) struct Opened {
    pub task: u64,
    query: Matcher,
    /// The task was just opened: it still has to scroll there.
    pub fresh: bool,
}

/// "WEB-3 · To do · shop": what the search shows beside a task's title.
pub(crate) fn about(t: &Task, key: &str, board: Option<&String>) -> String {
    let column = match (t.is_archived(), t.status) {
        (false, s) => s.label(),
        (true, Status::Done) => "Archived",
        // Not finished: an agent must see that it is put away (T-186).
        (true, Status::InProgress) => "Archived, was In progress",
        (true, Status::Todo) => "Archived, was To do",
    };
    match board {
        Some(board) => format!("{key} · {column} · {board}"),
        None => format!("{key} · {column}"),
    }
}

/// What a note says to the search: of a question that was answered only the question
/// itself, so "waiting for you" finds those that still wait.
pub(crate) fn note_words<'a>(t: &'a Task, n: &'a Note) -> &'a str {
    let text = t.note_text(n);
    if t.waiting().is_some_and(|w| std::ptr::eq(w.note, n)) {
        return text;
    }
    answered_question(text).unwrap_or(text)
}

/// Every text of a task but its title, as the panel has them from the top.
fn texts(t: &Task) -> Vec<(Place<'_>, &str)> {
    let tags = t.tags.iter().map(|x| (Place::Tag, x.as_str()));
    let steps = t.steps().map(|s| (Place::Step(&s.id), s.text.as_str()));
    let notes = (t.notes.iter().enumerate().rev()).map(|(i, n)| (Place::Note(i), note_words(t, n)));
    let ai = t.ai_notes().flat_map(|n| {
        [
            (Place::AiTitle(n.id.as_str()), n.title.as_str()),
            (Place::AiNote(n.id.as_str()), n.text.as_str()),
        ]
    });
    tags.chain([(Place::Description, t.description.as_str())])
        .chain(steps)
        .chain(notes)
        .chain(ai)
        .collect()
}

/// Where the words are, if the task's `title` and `subtitle` don't show them all.
fn spot<'a>(t: &'a Task, query: &Matcher, subtitle: &str) -> Option<(Place<'a>, &'a str, Spot)> {
    if query.is_code(&t.key(), &t.was) {
        return None;
    }
    let texts = texts(t);
    let (n, spot) = query.spot(texts.iter().map(|x| x.1), &[&t.title, subtitle])?;
    let (place, text) = texts[n];
    Some((place, text, spot))
}

/// "Claude, notes": whose text it is, for the line in the list.
fn named(t: &Task, place: Place<'_>) -> String {
    let who = |author: &str| if author == "me" { "You" } else { author }.to_owned();
    match place {
        Place::Tag => "Tag".into(),
        Place::Description => "Description".into(),
        Place::Step(_) => "Steps".into(),
        Place::Note(i) => format!("{}, notes", who(&t.notes[i].author)),
        Place::AiTitle(id) | Place::AiNote(id) => {
            let author = t.ai_notes().find(|n| n.id == id);
            format!("{}, AI notes", author.map_or_default(|n| who(&n.author)))
        }
    }
}

impl TasksPlugin {
    pub(crate) fn line(&self, key: &str, query: &str) -> Option<SearchLine> {
        let b = self.board();
        let t = b.find_key(key)?;
        let (place, text, spot) = spot(
            t,
            &Matcher::new(query),
            &about(t, key, b.boards_of(t).next()),
        )?;
        Some(spot.line(named(t, place), text))
    }

    /// Open the task where the words of the search are.
    pub(crate) fn open_at(&mut self, key: &str, query: &str) {
        let Some(id) = self.board().find_key(key).map(|t| t.id) else {
            return;
        };
        self.ui.selected = Some(id);
        self.ui.opened = Some(Opened {
            task: id,
            query: Matcher::new(query),
            fresh: true,
        });
    }

    /// What the search bar lists before anything is typed: the questions on every board,
    /// then what changed in the last day.
    pub(crate) fn start(&self) -> Vec<StartGroup> {
        start(self.board(), self.for_agents, now_unix())
    }
}

fn start(b: &Board, for_agents: bool, now: i64) -> Vec<StartGroup> {
    let seen = |t: &Task| !(for_agents && b.is_private(t));
    let board = |t: &Task| b.boards_of(t).next().cloned().unwrap_or_default();
    let waiting: Vec<(StartItem, u64)> = (b.questions().into_iter())
        .filter_map(|q| {
            let t = b.get(q.id).filter(|t| seen(t))?;
            let item = StartItem {
                id: t.key(),
                title: t.title.clone(),
                subtitle: q.board,
                text: one_line(t.waiting()?.question),
                waits: true,
            };
            Some((item, t.id))
        })
        .collect();
    let mut changed: Vec<&Task> = (b.tasks.iter())
        .filter(|t| now - t.updated_at < DAY && !t.is_archived() && seen(t))
        .filter(|t| !waiting.iter().any(|(_, id)| *id == t.id))
        .collect();
    changed.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    let (questions, news) = (waiting.len(), changed.len());
    let waiting: Vec<StartItem> = waiting.into_iter().map(|w| w.0).take(QUESTIONS).collect();
    let room = ROWS - waiting.len();
    let changed = changed.into_iter().take(room).map(|t| StartItem {
        id: t.key(),
        title: t.title.clone(),
        subtitle: format!("{} · {}", t.status.label(), board(t)),
        ..StartItem::default()
    });
    let groups = [
        StartGroup {
            title: "Waiting for you".into(),
            items: waiting,
            all: questions,
        },
        StartGroup {
            title: "Changed since yesterday".into(),
            items: changed.collect(),
            all: news,
        },
    ];
    groups.into_iter().filter(|g| !g.items.is_empty()).collect()
}

/// A text as one line, no longer than a row can show.
fn one_line(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(200).collect()
}

/// The words of the search in the open task, while it is drawn.
pub(crate) struct Shown<'a> {
    at: Option<(Place<'a>, Spot, usize)>,
    fresh: bool,
}

impl<'a> Shown<'a> {
    pub fn new(t: &'a Task, subtitle: &str, opened: Option<&Opened>) -> Self {
        let opened = opened.filter(|o| o.task == t.id);
        let found = opened.and_then(|o| spot(t, &o.query, subtitle));
        let at = found.map(|(place, text, spot)| {
            // A question's text is a part of its note.
            let whole = match place {
                Place::Note(i) => t.note_text(&t.notes[i]),
                _ => text,
            };
            let before = (text.as_ptr() as usize).wrapping_sub(whole.as_ptr() as usize);
            (place, spot, if before < whole.len() { before } else { 0 })
        });
        Self {
            at,
            fresh: opened.is_some_and(|o| o.fresh),
        }
    }

    /// Are they in a note (`Some(false)`) or an AI note, and was the task just opened? Then
    /// that is the tab to show.
    pub fn tab(&self) -> Option<bool> {
        match self.at.as_ref().filter(|_| self.fresh)?.0 {
            Place::Note(_) => Some(false),
            Place::AiTitle(_) | Place::AiNote(_) => Some(true),
            _ => None,
        }
    }

    pub fn is_at(&self, place: Place<'_>) -> bool {
        self.at.as_ref().is_some_and(|(at, ..)| *at == place)
    }

    /// Mark them in the `text` that was just drawn, if they are there, and scroll to them.
    pub fn mark(
        &self,
        ui: &egui::Ui,
        p: &Palette,
        place: Place<'_>,
        text: &str,
        (galley, pos): (&Galley, Pos2),
    ) {
        let Some((_, spot, before)) = self.at.as_ref().filter(|_| self.is_at(place)) else {
            return;
        };
        let mut all = Rect::NOTHING;
        for m in &spot.marks {
            let m = m.start + before..m.end + before;
            if text.get(m.clone()).is_none() {
                return; // it was changed in this moment
            }
            for r in boxes(galley, text, &m) {
                let r = r.translate(pos.to_vec2());
                let fill = p.accent.gamma_multiply(0.3);
                ui.painter()
                    .rect_filled(r.expand2(egui::vec2(2.0, 0.0)), p.corner.small, fill);
                all = all.union(r);
            }
        }
        if self.fresh && all.is_positive() {
            let at_once = egui::style::ScrollAnimation::none();
            ui.scroll_to_rect_animation(all, Some(Align::Center), at_once);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_ui::tests::{frame, plugin};
    use hubba_core::search::SearchIndex;
    use hubba_core::serde_json::json;
    use hubba_core::Plugin as _;

    fn board(name: &str) -> (std::path::PathBuf, TasksPlugin) {
        let (dir, mut p) = plugin(name);
        p.store.update(|b| {
            b.create_board("Larder").unwrap();
            assert_eq!(b.create("Third").id, 3);
            for id in [1, 2, 3] {
                b.move_to_board(id, "Larder").unwrap();
            }
        });
        (dir, p)
    }

    fn key(p: &TasksPlugin, id: u64) -> String {
        p.board().get(id).unwrap().key()
    }

    fn found(p: &TasksPlugin, query: &str) -> Vec<(String, bool)> {
        let mut index = SearchIndex::default();
        index.refresh(None, || p.search_items());
        let m = Matcher::new(query);
        let hits = index.search(&m).map(|(_, it)| (it.id.clone(), it.waits));
        hits.collect()
    }

    #[test]
    fn a_result_says_where_the_words_are() {
        let (dir, mut p) = board("find-line");
        let id = key(&p, 1);
        let save = json!({"id": id, "title": "How to build", "author": "Codex",
            "text": "Run the checks.\nConvert old data first when reading it."});
        p.call_tool("save_ai_note", save).unwrap();
        let note = json!({"id": id, "text": "The camera opens faster.", "author": "Claude"});
        p.call_tool("add_note", note).unwrap();
        let line = |q: &str| p.search_line(&id, q).map(|l| (l.place, l.text));
        let (place, text) = line("convert reading").unwrap();
        assert_eq!(place, "Codex, AI notes");
        assert_eq!(text, "Convert old data first when reading it.");
        assert_eq!(line("camera").unwrap().0, "Claude, notes");
        assert_eq!(line("how build").unwrap().1, "How to build");
        // Its number, its board and its title are already in the row.
        assert_eq!(line(&id), None);
        assert_eq!(line("larder"), None);
        let title = p.board().get(1).unwrap().title.clone();
        assert_eq!(line(&title), None);
        assert_eq!(line("nothing like this"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An answered question isn't "waiting for you" any more, but its words are found.
    #[test]
    fn waiting_for_you_finds_only_what_still_waits() {
        let (dir, mut p) = board("find-waiting");
        for id in [1, 2] {
            let ask = json!({"id": key(&p, id), "question": "Should jars be hidden?"});
            p.call_tool("ask_person", ask).unwrap();
        }
        let answer = json!({"id": key(&p, 1), "text": "No.", "author": "me"});
        p.call_tool("add_note", answer).unwrap();
        assert_eq!(found(&p, "waiting for you"), [(key(&p, 2), true)]);
        let both = [(key(&p, 1), false), (key(&p, 2), true)];
        assert_eq!(found(&p, "jars hidden"), both);
        let line = p.search_line(&key(&p, 1), "jars").unwrap();
        assert_eq!(line.text, "Should jars be hidden?");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn it_starts_with_the_questions_then_what_changed() {
        let (dir, mut p) = board("find-start");
        let now = now_unix();
        p.store.update(|b| {
            for t in &mut b.tasks {
                t.updated_at = now - 2 * DAY;
            }
            b.get_mut(3).unwrap().updated_at = now - 60;
        });
        assert_eq!(p.start_groups().len(), 1, "nothing waits");
        let ask = json!({"id": key(&p, 2), "question": "Which\nday?"});
        p.call_tool("ask_person", ask).unwrap();
        let groups = p.start_groups();
        assert_eq!(groups[0].title, "Waiting for you");
        let q = &groups[0].items[0];
        assert_eq!(
            (&*q.id, &*q.text, q.waits),
            (&*key(&p, 2), "Which day?", true)
        );
        assert_eq!(q.subtitle, "Larder");
        // The one that waits was changed too, but is there only once.
        let changed: Vec<&str> = groups[1].items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(changed, [key(&p, 3)]);
        assert!(groups[1].items[0].subtitle.ends_with(" · Larder"));
        // An agent never hears of a private board.
        p.store.update(|b| b.set_board_private("larder", true));
        assert_eq!(start(p.board(), false, now).len(), 2);
        assert_eq!(start(p.board(), true, now), []);
        p.store.update(|b| b.set_board_private("larder", false));
        // Many questions leave room for what changed.
        p.store.update(|b| {
            for _ in 0..20 {
                let t = b.create("One more");
                t.notes.push(Note {
                    at: now,
                    author: "Claude".into(),
                    text: "Waiting for you: ok?".into(),
                    from_device: None,
                });
                let id = t.id;
                b.move_to_board(id, "Larder").unwrap();
            }
            for _ in 0..20 {
                let id = b.create("News").id;
                b.move_to_board(id, "Larder").unwrap();
            }
        });
        let groups = p.start_groups();
        let counts: Vec<_> = groups.iter().map(|g| (g.items.len(), g.all)).collect();
        assert_eq!(counts, [(QUESTIONS, 21), (ROWS - QUESTIONS, 21)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A task that was searched for opens at the words, on the tab they are on, and they
    /// stay marked until the next key or press.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_task_opens_where_the_words_are() {
        let (dir, mut p) = board("find-open");
        let id = key(&p, 1);
        let text = format!("{}the words barcode scanner\n", "a line\n".repeat(150));
        let save = json!({"id": id, "title": "Long", "text": text});
        p.call_tool("save_ai_note", save).unwrap();
        let ctx = egui::Context::default();
        let down = |ctx: &egui::Context| {
            let id = egui::Id::unique("task-detail-scrolled");
            ctx.data(|d| d.get_temp::<bool>(id)) == Some(true)
        };
        p.open_found(&id, "barcode scanner");
        for _ in 0..3 {
            frame(&mut p, &ctx, vec![]);
        }
        assert!(down(&ctx));
        assert!(p.ui.opened.is_some());
        let at = egui::Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, &ctx, vec![at]);
        assert!(p.ui.opened.is_none());
        assert!(down(&ctx), "it stays there");
        // Words in the title: at the top, like any other.
        let title = p.board().get(2).unwrap().title.clone();
        p.open_found(&key(&p, 2), &title);
        for _ in 0..3 {
            frame(&mut p, &ctx, vec![]);
        }
        assert!(!down(&ctx));
        let _ = std::fs::remove_dir_all(dir);
    }
}
