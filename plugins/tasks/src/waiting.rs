//! What waits for the person's answer, on every board (T-246): the number in the sidebar and
//! in the list of boards, and the notification about a new question. One question on a
//! card: [`Task::waiting`].

use std::cell::{Ref, RefCell};
use std::collections::HashSet;

use hubba_core::Notice;

use crate::model::{Board, Task};
use crate::TasksPlugin;

/// Longer questions end with "…" in a notification.
const LONGEST: usize = 160;

/// A task that waits for the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: u64,
    pub board: String,
    at: i64,
}

#[derive(Default)]
pub struct Waiting {
    /// The questions, and the store generation they are from.
    now: RefCell<(Option<u64>, Vec<Question>)>,
    /// The store generation [`TasksPlugin::new_question`] last looked at.
    looked: Option<u64>,
    /// Questions the person was told about, or that were there when hubba started.
    told: HashSet<(String, i64)>,
}

impl Board {
    /// Every task that waits, board by board as they are listed, the oldest question first.
    pub fn questions(&self) -> Vec<Question> {
        let mut all = Vec::new();
        for t in &self.tasks {
            let Some(w) = t.waiting() else { continue };
            let Some(board) = self.boards_of(t).next() else {
                continue;
            };
            let board = self.find_board(board).map_or(board, |b| &b.name).clone();
            all.push(Question {
                id: t.id,
                board,
                at: w.note.at,
            });
        }
        all.sort_by_cached_key(|q| (q.board.to_lowercase(), q.at, q.id));
        all
    }
}

/// The one a click opens: the one after the open task, else the first on the open board,
/// else the first of all. Clicking again goes through them all.
fn next<'a>(all: &'a [Question], open: Option<u64>, board: Option<&str>) -> Option<&'a Question> {
    let here = || all.iter().position(|q| Some(q.board.as_str()) == board);
    let at = match all.iter().position(|q| Some(q.id) == open) {
        Some(i) => (i + 1) % all.len(),
        None => here().unwrap_or(0),
    };
    all.get(at)
}

/// How a question is remembered. By both names: a new task gets its `uid` a moment later.
fn names(t: &Task, at: i64) -> [(String, i64); 2] {
    [(t.uid.clone(), at), (t.key(), at)]
}

impl TasksPlugin {
    /// Looks through the tasks only when they have changed, since this is asked every frame.
    pub(crate) fn questions(&self) -> Ref<'_, Vec<Question>> {
        let generation = Some(self.store.generation());
        if self.waiting.now.borrow().0 != generation {
            *self.waiting.now.borrow_mut() = (generation, self.store.get().questions());
        }
        Ref::map(self.waiting.now.borrow(), |(_, all)| all)
    }

    /// The next question on `only` that board, or on any, the open one first.
    pub(crate) fn open_next_question(&mut self, only: Option<&str>) {
        let board = self.view.get().board.clone();
        let mut all = self.questions().clone();
        all.retain(|q| only.is_none_or(|b| q.board == b));
        let q = next(&all, self.ui.selected, board.as_deref()).cloned();
        if let Some(q) = q {
            self.open_on_its_board(q.id, q.board);
        }
    }

    /// Open a task on its own board, whatever the page shows now.
    pub(crate) fn open_on_its_board(&mut self, id: u64, board: String) {
        self.go_to_board(board);
        self.ui.selected = Some(id);
    }

    /// The questions asked since last time, as one notice. What was open when hubba started
    /// is no news: the number shows it.
    pub(crate) fn new_question(&mut self) -> Option<Notice> {
        let generation = Some(self.store.generation());
        if self.waiting.looked == generation {
            return None;
        }
        let first_look = self.waiting.looked.is_none();
        self.waiting.looked = generation;
        let all = self.questions().clone();
        let mut new = Vec::new();
        for q in all {
            let Some(t) = self.store.get().get(q.id) else {
                continue;
            };
            let names = names(t, q.at);
            let known = |n: &(String, i64)| !n.0.is_empty() && self.waiting.told.contains(n);
            if !names.iter().any(known) {
                new.push(q);
            }
            self.waiting.told.extend(names);
        }
        let first = new.first().filter(|_| !first_look)?;
        let t = self.store.get().get(first.id)?;
        let w = t.waiting()?;
        let (title, text) = if new.len() == 1 {
            let asked = if w.question.is_empty() {
                &t.title
            } else {
                w.question
            };
            (crate::ui::who_waits(&w), short(asked))
        } else {
            let mut boards: Vec<&str> = new.iter().map(|q| q.board.as_str()).collect();
            boards.dedup();
            let title = format!("{} questions wait for you", new.len());
            (title, short(&format!("On {}", boards.join(", "))))
        };
        Some(Notice {
            title,
            text,
            item: t.key(),
        })
    }
}

fn short(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= LONGEST {
        return text;
    }
    let start: String = text.chars().take(LONGEST).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use hubba_core::serde_json::json;
    use hubba_core::{NavStatus, Plugin as _, PluginContext};

    use super::*;

    fn plugin(test: &str) -> TasksPlugin {
        let dir = std::env::temp_dir().join(format!("hubba-waiting-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        for (board, title) in [("Web", "Login"), ("Garden", "Water"), ("Garden", "Seeds")] {
            let _ = p.call_tool("create_board", json!({"name": board}));
            p.call_tool("create_task", json!({"board": board, "title": title}))
                .unwrap();
        }
        p
    }

    fn ask(p: &mut TasksPlugin, id: &str, question: &str) {
        let a = json!({"id": id, "question": question, "author": "Claude"});
        p.call_tool("ask_person", a).unwrap();
    }

    fn open(p: &TasksPlugin) -> (String, String) {
        let task = p.ui.selected.and_then(|id| p.board().get(id));
        (p.view.get().board.clone().unwrap(), task.unwrap().key())
    }

    #[test]
    fn the_number_goes_through_every_board() {
        let mut p = plugin("count");
        assert_eq!(p.nav_status(), NavStatus::Idle);
        ask(&mut p, "WEB-1", "Which login page?");
        ask(&mut p, "GARD-2", "Which seeds?");
        assert_eq!(p.nav_status(), NavStatus::Waiting(2));

        // The open board first, then the others, then around again.
        p.view.update(|v| v.board = Some("Web".into()));
        p.ui.archive_open = true;
        for (board, key) in [("Web", "WEB-1"), ("Garden", "GARD-2"), ("Web", "WEB-1")] {
            p.next_waiting();
            assert_eq!(open(&p), (board.to_owned(), key.to_owned()));
            assert!(!p.ui.archive_open);
        }
        let id = p.store.get().find_key("WEB-1").unwrap().id;
        p.store.update(|b| b.answered(id));
        assert_eq!(p.nav_status(), NavStatus::Waiting(1));
        let boards = p.call_tool("list_boards", json!({})).unwrap();
        let waiting = |i: usize| boards["boards"][i]["waiting_for_person"].clone();
        assert_eq!((waiting(0), waiting(1)), (json!(1), json!(0)));
    }

    #[test]
    fn a_new_question_is_told_once() {
        let mut p = plugin("told");
        ask(&mut p, "WEB-1", "Which login page?");
        assert_eq!(p.take_notice(), None, "it was there when hubba started");
        ask(&mut p, "GARD-1", "How many <b>dry</b>  days?");
        let n = p.take_notice().unwrap();
        assert_eq!(n.title, "Claude is waiting for you");
        assert_eq!(n.text, "How many <b>dry</b> days?");
        assert_eq!(p.take_notice(), None);
        p.call_tool("update_task", json!({"id": "GARD-1", "title": "Water it"}))
            .unwrap();
        assert_eq!(p.take_notice(), None, "the task changed, not the question");

        p.notice_clicked(&n.item);
        assert_eq!(open(&p), ("Garden".to_owned(), "GARD-1".to_owned()));

        p.call_tool("create_task", json!({"board": "Web", "title": "Colours"}))
            .unwrap();
        ask(&mut p, "WEB-2", "Blue or green?");
        ask(&mut p, "GARD-2", "Which seeds?");
        let n = p.take_notice().unwrap();
        assert_eq!(n.title, "2 questions wait for you");
        assert_eq!(n.text, "On Garden, Web");
    }

    #[test]
    fn long_questions_are_cut() {
        assert_eq!(short("a  b\nc"), "a b c");
        assert_eq!(short(&"å".repeat(300)).chars().count(), LONGEST + 1);
    }
}
