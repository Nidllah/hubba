//! AI notes in a task (T-232): what an AI needs to go on with the work. The goal behind it,
//! what was decided and why, how things are set up, what was tried.
//!
//! They are apart from the task's notes, which are a short log for the person. The person
//! can open the AI notes whenever they like, but never has to.
//!
//! An AI note has a title, and saving one with the same title replaces its text: so they
//! say how things are now instead of growing into a second log. How they are saved and
//! merged is in `steps.rs` and `entries.rs`.

use hubba_core::search::normalize;
use hubba_core::sync::new_uid;
use hubba_core::time::now_unix;

pub use crate::entries::Entry as AiNote;
use crate::entries::{differ, next_at, restore, rewrite};
use crate::model::Task;

/// More than this and nobody finds anything in them.
pub const MAX_NOTES: usize = 50;
/// The longest title and text, in characters.
pub const MAX_TITLE: usize = 80;
pub const MAX_TEXT: usize = 8000;

/// A title as it is saved: one short line.
pub fn clean_title(title: &str) -> Result<String, String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    match title.chars().count() {
        0 => Err("the title is empty: say what the note is about, e.g. \"Decided\"".into()),
        n if n > MAX_TITLE => Err(format!(
            "the title is a few words (at most {MAX_TITLE} characters): put the rest in `text`"
        )),
        _ => Ok(title),
    }
}

/// A text as it is saved.
pub fn clean_text(text: &str) -> Result<String, String> {
    let text = text.trim();
    match text.chars().count() {
        0 => Err("the text is empty: write what the next AI needs to know".into()),
        n if n > MAX_TEXT => Err(format!(
            "an AI note has at most {MAX_TEXT} characters and this has {n}: split it into more notes with a title each"
        )),
        _ => Ok(text.to_owned()),
    }
}

impl Task {
    /// The task's AI notes in order (removed ones left out).
    pub fn ai_notes(&self) -> impl Iterator<Item = &AiNote> {
        self.clocks.ai_notes.iter().filter(|n| !n.is_removed())
    }

    /// Write the AI note with this title: a new one, or a new text for the one that has it.
    /// Returns the text it had before, if that was another one.
    pub fn save_ai_note(
        &mut self,
        title: &str,
        text: &str,
        author: &str,
    ) -> Result<Option<String>, String> {
        let (title, text) = (clean_title(title)?, clean_text(text)?);
        let key = normalize(&title);
        // Two devices can have made one each with the same title: the newest is meant.
        let same = self
            .ai_notes()
            .filter(|n| normalize(&n.title) == key)
            .max_by_key(|n| (n.text_at, n.at))
            .map(|n| n.id.clone());
        if let Some(id) = same {
            return Ok(self.change_ai_note(&id, &text, author));
        }
        if self.ai_notes().count() >= MAX_NOTES {
            return Err(format!(
                "a task can have {MAX_NOTES} AI notes: put things together under one title, and remove what is out of date"
            ));
        }
        self.clocks.ai_notes.push(AiNote {
            id: new_uid(),
            title,
            text,
            author: author.to_owned(),
            at: next_at(&self.clocks.ai_notes),
            text_at: now_unix(),
            ..AiNote::default()
        });
        self.touch();
        Ok(None)
    }

    /// Give an AI note another text. Returns the one it had, if anything changed.
    pub fn change_ai_note(&mut self, id: &str, text: &str, author: &str) -> Option<String> {
        let note = self.clocks.ai_notes.iter_mut().find(|n| n.id == id)?;
        let before = note.text.clone();
        if !note.set_text(text) {
            return None;
        }
        author.clone_into(&mut note.author);
        self.touch();
        Some(before)
    }

    /// Remove an AI note, or bring it back. Returns whether anything changed.
    pub fn remove_ai_note(&mut self, id: &str, removed: bool) -> bool {
        let note = self.clocks.ai_notes.iter_mut().find(|n| n.id == id);
        let changed = note.is_some_and(|n| n.set_removed(removed));
        if changed {
            self.touch();
        }
        changed
    }

    /// Like [`Task::rewrite_steps`].
    pub fn rewrite_ai_notes(&mut self, new: impl Fn(&str) -> Option<String>) -> bool {
        rewrite(&mut self.clocks.ai_notes, new)
    }

    /// Like [`Task::steps_differ`].
    pub fn ai_notes_differ(&self, then: &Task) -> bool {
        differ(&self.clocks.ai_notes, &then.clocks.ai_notes)
    }

    /// Like [`Task::restore_steps`].
    pub fn restore_ai_notes(&mut self, then: &Task) {
        restore(&mut self.clocks.ai_notes, &then.clocks.ai_notes);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use hubba_core::serde_json;
    use hubba_core::sync::Clock;
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::model::Board;
    use crate::sync::{mark_arrived, merge, stamp, to_share, Me};

    fn list(t: &Task) -> Vec<(&str, &str, &str)> {
        t.ai_notes()
            .map(|n| (&*n.title, &*n.text, &*n.author))
            .collect()
    }

    #[test]
    fn the_same_title_replaces_the_text_and_gives_the_old_one_back() {
        let mut b = Board::default();
        let t = b.create("Watering");
        assert_eq!(
            t.save_ai_note("Decided", " Once an hour. ", "Claude"),
            Ok(None)
        );
        t.save_ai_note("Setup", "Key in `.env`\n- never commit it", "Claude")
            .unwrap();
        let old = t
            .save_ai_note(" decided\n", "Twice an hour.", "Codex")
            .unwrap();
        assert_eq!(old.as_deref(), Some("Once an hour."));
        assert_eq!(
            t.save_ai_note("Decided", "Twice an hour.", "Claude"),
            Ok(None)
        );
        assert_eq!(
            list(t),
            [
                ("Decided", "Twice an hour.", "Codex"),
                ("Setup", "Key in `.env`\n- never commit it", "Claude")
            ]
        );
        assert!(t.save_ai_note(" ", "x", "Claude").is_err());
        assert!(t.save_ai_note("x", "\n", "Claude").is_err());
        assert!(t.save_ai_note(&"a".repeat(MAX_TITLE + 1), "x", "").is_err());
        assert!(t.save_ai_note("x", &"a".repeat(MAX_TEXT + 1), "").is_err());

        let id = t.ai_notes().next().unwrap().id.clone();
        assert!(t.remove_ai_note(&id, true));
        assert!(!t.remove_ai_note(&id, true));
        assert_eq!(t.ai_notes().count(), 1);
        // A removed one isn't written to: the title starts afresh.
        t.save_ai_note("Decided", "New", "Claude").unwrap();
        assert_eq!(t.ai_notes().count(), 2);
        assert!(t.notes.is_empty(), "never in the person's log");
    }

    /// What hubba 0.2.36 and the Android app 0.3.0 do to a task: fields and clocks they
    /// don't know. Clocks are all kept.
    #[derive(Serialize, Deserialize)]
    struct OldTask {
        id: u64,
        title: String,
        created_at: i64,
        updated_at: i64,
        #[serde(default)]
        uid: String,
        #[serde(default)]
        clocks: BTreeMap<String, Clock>,
    }

    #[test]
    fn they_survive_an_older_hubba_and_sync_through_it() {
        let me = |id: &str| Me {
            id: id.into(),
            name: id.to_uppercase(),
        };
        let mut a = Board::default();
        let t = a.create("Watering");
        t.save_ai_note("Decided", "Hourly", "Claude").unwrap();
        t.add_steps(&["Read"]).unwrap();
        stamp(&mut a, &me("a"));
        let json = serde_json::to_string(&a.tasks[0]).unwrap();
        let old: OldTask = serde_json::from_str(&json).unwrap();
        let back: Task = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(back.clocks, a.tasks[0].clocks);

        let send = |from: &Board, name: &str, to: &mut Board, m: &Me| {
            let mut x: Board = serde_json::from_str(&to_share(from).unwrap()).unwrap();
            mark_arrived(&mut x, name);
            merge(to, x);
            stamp(to, m);
        };
        let mut b = Board::default();
        send(&a, "A", &mut b, &me("b"));
        let from = |b: &Board| b.tasks[0].ai_notes().next().unwrap().from_device.clone();
        assert_eq!(from(&b).as_deref(), Some("A"));
        // One that doesn't know them sends the task without them.
        let mut old = b.clone();
        old.tasks[0].clocks.ai_notes.clear();
        old.tasks[0].title = "Water".into();
        stamp(&mut old, &me("old"));
        send(&old, "OLD", &mut a, &me("a"));
        assert_eq!(a.tasks[0].title, "Water");
        assert_eq!(list(&a.tasks[0]), [("Decided", "Hourly", "Claude")]);

        // Changed on two devices at once: both texts are there, with who wrote them.
        a.tasks[0]
            .save_ai_note("Decided", "Daily", "Claude")
            .unwrap();
        b.tasks[0]
            .save_ai_note("Decided", "Weekly", "Codex")
            .unwrap();
        send(&a, "A", &mut b, &me("b"));
        send(&b, "B", &mut a, &me("a"));
        let sorted = |b: &Board| {
            let mut v: Vec<_> = b.tasks[0].ai_notes().cloned().collect();
            for n in &mut v {
                n.from_device = None;
            }
            v
        };
        assert_eq!(sorted(&a), sorted(&b));
        let mut got = list(&a.tasks[0]);
        got.sort_unstable();
        assert_eq!(
            got,
            [
                ("Decided", "Daily", "Claude"),
                ("Decided", "Weekly", "Codex")
            ]
        );
    }

    #[test]
    fn an_older_version_brings_them_back() {
        let mut b = Board::default();
        let t = b.create("Watering");
        t.save_ai_note("Decided", "Hourly", "Claude").unwrap();
        t.save_ai_note("Setup", "Key in .env", "Claude").unwrap();
        let then = t.clone();
        t.save_ai_note("Later", "Newer", "Claude").unwrap();
        assert!(!t.ai_notes_differ(&then));
        t.save_ai_note("Decided", "Daily", "Codex").unwrap();
        let setup = t.ai_notes().nth(1).unwrap().id.clone();
        t.remove_ai_note(&setup, true);
        assert!(t.ai_notes_differ(&then));
        t.restore_ai_notes(&then);
        assert_eq!(
            list(t),
            [
                ("Decided", "Hourly", "Claude"),
                ("Setup", "Key in .env", "Claude"),
                ("Later", "Newer", "Claude")
            ]
        );
    }
}
