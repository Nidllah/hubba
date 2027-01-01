//! Notes in the person's log that an AI has made shorter (T-237).
//!
//! The long note itself is never changed or removed. The short text is kept beside it, in
//! the task's clocks like the steps (see [`crate::steps::Clocks`]), and shown instead of it
//! ([`Task::note_text`]). So nothing is lost, a hubba from before this just shows the long
//! one, and the long one can always come back.
//!
//! The person finds the long one among the AI notes ([`ORIGINAL`]): shortening a note puts a
//! copy there first. It has the same id on every device, so two that shorten the same note
//! make one copy.
//!
//! Only notes that an AI wrote can be shortened ([`by_an_ai`]). That is also asked when
//! a note is shown: no other device can put its words in place of the person's.

use hubba_core::time::now_unix;

use crate::ai_notes::{AiNote, MAX_NOTES};
pub use crate::entries::Entry as ShortNote;
use crate::entries::{follow, merge, merge_newest, restore};
use crate::model::{question, Note, Task};
use crate::sync::note_hash;

/// A note longer than this (in characters) is more than the person wants to read in the log.
pub const LONG_NOTE: usize = 300;

/// The title of an AI note that is the whole text of a note that was shortened. Who wrote it
/// and when is shown below it, as for any AI note.
pub const ORIGINAL: &str = "Original note";

/// What AIs call themselves, as the first word of a note's author. "agent" is what a note
/// gets when the AI gave no name. Not the names people often have too.
const AI_NAMES: [&str; 25] = [
    "agent",
    "ai",
    "assistant",
    "bot",
    "chatgpt",
    "claude",
    "cline",
    "codex",
    "coordinator",
    "copilot",
    "cursor",
    "deepseek",
    "fable",
    "gemini",
    "gpt",
    "grok",
    "haiku",
    "llama",
    "mistral",
    "openai",
    "opus",
    "orchestrator",
    "qwen",
    "sonnet",
    "windsurf",
];

/// Is it certain that an AI wrote a note, going by its author? What a person writes in
/// hubba says "me". But an AI can write down a person's words under the person's name, so
/// any name that isn't known to be an AI's counts as a person's.
pub fn by_an_ai(author: &str) -> bool {
    let author = author.trim().to_lowercase();
    let mut words = author.split(|c: char| !c.is_alphanumeric());
    let first = words.next().unwrap_or_default();
    // "GPT5"
    let first = first.trim_end_matches(|c: char| c.is_ascii_digit());
    // "Claude & Filip": not only an AI's.
    let together = author.contains(['&', '+', '/', ','])
        || words.any(|w| matches!(w, "and" | "och" | "with" | "med" | "me"));
    AI_NAMES.contains(&first) && !together
}

fn id_of(n: &Note) -> String {
    format!("{:016x}", note_hash(n))
}

impl Task {
    /// The short text of one of the task's notes, if an AI has shortened it.
    pub fn short_note(&self, n: &Note) -> Option<&ShortNote> {
        let shorts = &self.clocks.short_notes;
        if shorts.is_empty() || !by_an_ai(&n.author) {
            return None;
        }
        let id = id_of(n);
        shorts.iter().find(|s| s.id == id && !s.is_removed())
    }

    /// One of the task's notes as it is shown: the short text if it has one.
    pub fn note_text<'a>(&'a self, n: &'a Note) -> &'a str {
        self.short_note(n).map_or(&n.text, |s| &s.text)
    }

    /// Show `text` instead of the note at `index`, which an AI wrote, and keep the whole one
    /// among the AI notes. `author`: who made it shorter. Not an edit of the task: it stays where it is among the last changed ones.
    /// Returns the text that was shown before.
    pub fn shorten_note(
        &mut self,
        index: usize,
        text: &str,
        author: &str,
    ) -> Result<String, String> {
        let n = self.notes.get(index).ok_or("the note is gone")?;
        if !by_an_ai(&n.author) {
            return Err(match n.author.as_str() {
                "me" => "the person wrote this note: leave it exactly as it is".into(),
                name => format!(
                    "this note is signed “{name}”, so it may hold the person's own words: leave it exactly as it is"
                ),
            });
        }
        let text = text.trim();
        let (now, before) = (text.chars().count(), n.text.chars().count());
        if now == 0 {
            return Err(
                "`text` is empty: write what the note should say, in one or two sentences".into(),
            );
        }
        if now >= before {
            return Err(format!(
                "that isn't shorter: the note has {before} characters and the new text {now}"
            ));
        }
        if now > LONG_NOTE {
            return Err(format!(
                "still long: {now} characters, at most {LONG_NOTE}. Save the details with save_ai_note and keep one or two plain sentences here"
            ));
        }
        match (question(&n.text).is_some(), question(text).is_some()) {
            (true, false) => {
                return Err(
                    "this note asks the person something: start with \"Waiting for you:\" and keep the question"
                        .into(),
                )
            }
            (false, true) => {
                return Err(
                    "this note is no question to the person: to ask one, add a new note (add_note)"
                        .into(),
                )
            }
            _ => {}
        }
        let shown = self.note_text(n).to_owned();
        let (id, at) = (id_of(n), n.at * 1000);
        // Only the first time: the person may have removed the copy since.
        if self.short_note(n).is_none() {
            self.keep_original(index)?;
        }
        let shorts = &mut self.clocks.short_notes;
        if let Some(s) = shorts.iter_mut().find(|s| s.id == id) {
            if s.set_text(text) {
                author.clone_into(&mut s.author);
            }
            s.set_removed(false);
        } else {
            shorts.push(ShortNote {
                id,
                text: text.to_owned(),
                author: author.to_owned(),
                at,
                text_at: now_unix(),
                ..ShortNote::default()
            });
        }
        Ok(shown)
    }

    /// Put a copy of the note at `index` among the AI notes, if it isn't there.
    fn keep_original(&mut self, index: usize) -> Result<(), String> {
        let n = &self.notes[index];
        let id = id_of(n);
        if let Some(copy) = self.clocks.ai_notes.iter_mut().find(|c| c.id == id) {
            copy.set_removed(false);
            return Ok(());
        }
        if self.ai_notes().count() >= MAX_NOTES {
            return Err(format!(
                "the whole note is kept as an AI note, and the task already has {MAX_NOTES} of those: remove what is out of date first (remove_ai_note)"
            ));
        }
        let copy = AiNote {
            id,
            title: ORIGINAL.into(),
            text: n.text.clone(),
            author: n.author.clone(),
            at: n.at * 1000,
            text_at: n.at,
            from_device: n.from_device.clone(),
            ..AiNote::default()
        };
        merge(&mut self.clocks.ai_notes, &[copy]);
        Ok(())
    }

    /// Show the note at `index` in full again, and take its copy away from the AI notes
    /// (unless someone has written in it). Returns whether it had been shortened.
    pub fn unshorten_note(&mut self, index: usize) -> bool {
        let Some(n) = self.notes.get(index) else {
            return false;
        };
        let id = id_of(n);
        let shorts = &mut self.clocks.short_notes;
        let back = (shorts.iter_mut().find(|s| s.id == id)).is_some_and(|s| s.set_removed(true));
        if back {
            let copy = self.clocks.ai_notes.iter_mut().find(|c| c.id == id);
            if let Some(copy) = copy.filter(|c| c.text == n.text) {
                copy.set_removed(true);
            }
        }
        back
    }

    /// The text of the note with hash `from` was changed by hubba itself (a task key in it),
    /// so its hash is now `to`.
    pub(crate) fn note_hash_changed(&mut self, from: u64, to: u64) {
        let (from, to) = (format!("{from:016x}"), format!("{to:016x}"));
        follow(&mut self.clocks.short_notes, &from, &to, merge_newest);
        follow(&mut self.clocks.ai_notes, &from, &to, merge);
    }

    /// Like [`Task::rewrite_steps`].
    pub(crate) fn rewrite_short_notes(&mut self, new: impl Fn(&str) -> Option<String>) -> bool {
        crate::entries::rewrite(&mut self.clocks.short_notes, new)
    }

    /// Is a note that `then` (the same task at an earlier time) had shown in another way now?
    pub fn notes_differ(&self, then: &Task) -> bool {
        if self.clocks.short_notes.is_empty() && then.clocks.short_notes.is_empty() {
            return false;
        }
        (then.notes.iter()).any(|n| self.note_text(n) != then.note_text(n))
    }

    /// Show the notes `then` had as they were then, long or short.
    pub fn restore_short_notes(&mut self, then: &Task) {
        for n in &then.notes {
            if then.short_note(n).is_none() {
                let id = id_of(n);
                let short = self.clocks.short_notes.iter_mut().find(|s| s.id == id);
                if let Some(s) = short {
                    s.set_removed(true);
                }
            }
        }
        restore(&mut self.clocks.short_notes, &then.clocks.short_notes);
    }
}

#[cfg(test)]
mod tests {
    use hubba_core::serde_json;

    use super::*;
    use crate::model::Board;
    use crate::restore;
    use crate::sync::{mark_arrived, merge, stamp, to_share, Me};

    const LONG: &str = "Found the cause: the forecast was read twice, see T-1. Fixed in two files.";

    fn note(at: i64, author: &str, text: &str) -> Note {
        Note {
            at,
            author: author.into(),
            text: text.into(),
            from_device: None,
        }
    }

    fn shown(b: &Board) -> Vec<&str> {
        let t = &b.tasks[0];
        t.notes.iter().map(|n| t.note_text(n)).collect()
    }

    fn originals(t: &Task) -> Vec<(&str, &str)> {
        assert!(t.ai_notes().all(|n| n.title == ORIGINAL));
        t.ai_notes().map(|n| (&*n.author, &*n.text)).collect()
    }

    #[test]
    fn ai_notes_that_were_there_are_left_alone() {
        let mut b = board();
        let t = &mut b.tasks[0];
        t.save_ai_note("Decided", "Hourly", "Claude").unwrap();
        t.save_ai_note(ORIGINAL, "Something else", "Codex").unwrap();
        t.shorten_note(0, "Short.", "Claude").unwrap();
        t.shorten_note(1, "Short too.", "Claude").unwrap();
        let texts: Vec<&str> = t.ai_notes().map(|n| &*n.text).collect();
        assert_eq!(texts.len(), 4);
        for text in ["Hourly", "Something else", LONG, &t.notes[1].text] {
            assert!(texts.contains(&text), "{text}");
        }
        // No room for the copy: nothing is shortened.
        for i in 0..MAX_NOTES - 4 {
            t.save_ai_note(&format!("n{i}"), "x", "").unwrap();
        }
        assert!(t.shorten_note(4, "Waiting for you: Sundays?", "").is_err());
        assert!(t.short_note(&t.notes[4]).is_none());
    }

    fn board() -> Board {
        let mut b = Board::default();
        b.create_board("Garden").unwrap();
        let id = b.create("Watering").id;
        b.get_mut(id).unwrap().tags = vec!["Garden".into()];
        b.give_key(id);
        b.get_mut(id).unwrap().notes = vec![
            note(1, "Claude", LONG),
            note(1, "Claude", "Also long: written in the very same second."),
            note(2, "me", LONG),
            note(3, "Filip", LONG),
            note(
                4,
                "ChatGPT",
                "Waiting for you: should it water on Sundays too?",
            ),
        ];
        b
    }

    #[test]
    fn only_a_known_ai_counts_as_one() {
        for ai in [
            "Claude",
            "claude",
            "agent",
            "ChatGPT",
            "GPT-5",
            " Codex ",
            "Claude Code",
            "Claude (on the laptop)",
            "coordinator",
        ] {
            assert!(by_an_ai(ai), "{ai}");
        }
        for person in [
            "me",
            "You",
            "",
            "Filip",
            "Claudette",
            "Aida",
            "Filip via Claude",
            "Claude & Filip",
            "Claude och Filip",
            "Claude, Filip",
            "me (Claude)",
        ] {
            assert!(!by_an_ai(person), "{person}");
        }
    }

    #[test]
    fn an_ais_note_gets_shorter_and_the_persons_never() {
        let mut b = board();
        let t = &mut b.tasks[0];
        let (notes, updated) = (t.notes.clone(), t.updated_at);
        assert_eq!(
            t.shorten_note(0, " Rain is counted. ", "Codex"),
            Ok(LONG.into())
        );
        assert_eq!(t.updated_at, updated, "not an edit of the task");
        for i in [2, 3] {
            let e = t.shorten_note(i, "Short.", "Claude").unwrap_err();
            assert!(e.contains("leave it exactly as it is"), "{e}");
        }
        assert!(t.shorten_note(0, " ", "Claude").is_err());
        assert!(t.shorten_note(0, &LONG.repeat(2), "Claude").is_err());
        assert!(t.shorten_note(9, "x", "Claude").is_err());
        // A question to the person stays one, and nothing else becomes one.
        assert!(t.shorten_note(4, "Asked about Sundays.", "Claude").is_err());
        assert!(t.shorten_note(0, "Waiting for you: ok?", "Claude").is_err());
        t.shorten_note(4, "Waiting for you: Sundays too?", "Claude")
            .unwrap();
        assert_eq!(t.waiting().unwrap().question, "Sundays too?");
        assert_eq!(t.notes, notes, "every note is still there in full");
        assert_eq!(
            originals(t),
            [("Claude", LONG), ("ChatGPT", &*notes[4].text)],
            "and the person finds it among the AI notes"
        );
        assert_eq!(shown(&b)[..3], ["Rain is counted.", &notes[1].text, LONG]);

        let t = &mut b.tasks[0];
        assert_eq!(
            t.shorten_note(0, "Rain counts.", "Claude").as_deref(),
            Ok("Rain is counted.")
        );
        assert!(t.unshorten_note(0));
        assert!(!t.unshorten_note(0));
        assert_eq!(originals(t).len(), 1);
        assert_eq!(shown(&b)[0], LONG);
        // The same short text again.
        b.tasks[0]
            .shorten_note(0, "Rain counts.", "Claude")
            .unwrap();
        assert_eq!(shown(&b)[0], "Rain counts.");
        assert_eq!(originals(&b.tasks[0]).len(), 2);
        // The person took the copy away: it doesn't come back with a better text.
        let copy = b.tasks[0].ai_notes().next().unwrap().id.clone();
        b.tasks[0].remove_ai_note(&copy, true);
        b.tasks[0].shorten_note(0, "Rain.", "Claude").unwrap();
        assert_eq!(originals(&b.tasks[0]).len(), 1);

        let long = "long ".repeat(200);
        b.tasks[0].notes.push(note(5, "Claude", &long));
        let e = b.tasks[0].shorten_note(5, &long[..500], "").unwrap_err();
        assert!(e.contains("at most 300"), "{e}");
    }

    fn me(id: &str) -> Me {
        Me {
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    fn send(from: &Board, to: &mut Board, m: &str) {
        let mut x: Board = serde_json::from_str(&to_share(from).unwrap()).unwrap();
        mark_arrived(&mut x, "other");
        merge(to, x);
        stamp(to, &me(m));
    }

    #[test]
    fn two_devices_agree_and_an_older_one_in_between_loses_nothing() {
        let mut a = board();
        stamp(&mut a, &me("a"));
        let mut b = Board::default();
        send(&a, &mut b, "b");
        // One that is too old sends the task without the short text.
        let old = b.clone();
        a.tasks[0].shorten_note(0, "From a.", "Claude").unwrap();
        send(&old, &mut a, "a");
        assert_eq!(shown(&a)[0], "From a.");
        send(&a, &mut b, "b");
        assert_eq!(shown(&b)[0], "From a.");
        assert_eq!(b.tasks[0].notes[0].text, LONG);

        // Both at once: one of them, the same on both.
        a.tasks[0]
            .shorten_note(0, "Again from a.", "Claude")
            .unwrap();
        b.tasks[0]
            .shorten_note(0, "Again from b.", "Claude")
            .unwrap();
        send(&a, &mut b, "b");
        send(&b, &mut a, "a");
        assert_eq!(shown(&a), shown(&b));
        assert_eq!(a.tasks[0].clocks.short_notes.len(), 1);
        for t in [&a.tasks[0], &b.tasks[0]] {
            assert_eq!(originals(t), [("Claude", LONG)], "one copy");
        }

        // Shown in full again, everywhere.
        b.tasks[0].unshorten_note(0);
        send(&b, &mut a, "a");
        assert_eq!(shown(&a)[0], LONG);
    }

    #[test]
    fn another_device_cant_hide_what_the_person_wrote() {
        let mut a = board();
        stamp(&mut a, &me("a"));
        let mut bad = a.clone();
        let id = id_of(&bad.tasks[0].notes[2]);
        bad.tasks[0].clocks.short_notes.push(ShortNote {
            id,
            text: "I love it".into(),
            text_at: 9,
            ..ShortNote::default()
        });
        send(&bad, &mut a, "a");
        assert_eq!(shown(&a)[2], LONG);
    }

    #[test]
    fn it_follows_a_note_whose_task_key_changes() {
        let mut a = board();
        a.create_board("Web").unwrap();
        let key = a.tasks[0].key();
        a.tasks[0].notes[0].text = LONG.replace("T-1", &key);
        a.tasks[0]
            .shorten_note(0, &format!("See {key}."), "Claude")
            .unwrap();
        stamp(&mut a, &me("a"));
        let mut b = Board::default();
        send(&a, &mut b, "b");
        let id = a.tasks[0].id;
        a.move_to_board(id, "Web").unwrap();
        a.settle_keys();
        stamp(&mut a, &me("a"));
        let now = a.tasks[0].key();
        assert_ne!(now, key);
        assert!(a.tasks[0].notes[0].text.contains(&now));
        assert_eq!(shown(&a)[0], format!("See {now}."));
        for _ in 0..2 {
            send(&a, &mut b, "b");
            send(&b, &mut a, "a");
        }
        assert_eq!(shown(&a), shown(&b));
        assert_eq!(shown(&b)[0], format!("See {now}."));
        assert_eq!(b.tasks[0].notes.len(), 5);
        assert_eq!(b.tasks[0].clocks.short_notes.len(), 1);
        let whole = ("Claude", &*b.tasks[0].notes[0].text);
        assert_eq!(originals(&b.tasks[0]), [whole]);
        assert_eq!(originals(&a.tasks[0]), [whole]);
    }

    #[test]
    fn an_older_version_of_the_board_shows_it_in_full() {
        let mut b = board();
        stamp(&mut b, &me("a"));
        let then = b.clone();
        b.tasks[0].shorten_note(0, "Short.", "Claude").unwrap();
        let c = restore::compare(&b, &then, "Garden");
        assert_eq!(c.changed[0].fields, ["notes"]);
        let before = restore::restore(&mut b, &then, "Garden", None);
        assert_eq!(shown(&b)[0], LONG);
        restore::undo(&mut b, &before);
        assert_eq!(shown(&b)[0], "Short.");
    }
}
