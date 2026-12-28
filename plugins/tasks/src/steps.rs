//! Steps in a task (T-199): a short checklist that a person and an AI tick off together.
//! How they are merged is in `entries.rs`.
//!
//! Steps, AI notes and the short texts of notes are saved inside the task's clocks (see
//! [`Clocks`]): the one place where a hubba from before them keeps what it doesn't know.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};

use hubba_core::serde_json;
use hubba_core::sync::{new_uid, Clock};
use hubba_core::time::now_unix;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use crate::entries::Entry as Step;
use crate::entries::{differ, merge, merge_newest, next_at, restore, rewrite, Entry};
use crate::model::Task;

/// More steps than this is a project, not a task.
pub const MAX_STEPS: usize = 100;
/// The longest text of a step, in characters.
pub const MAX_TEXT: usize = 500;

/// A step's text as it is saved: one line. An error if there is none, or too much.
pub fn clean(text: &str) -> Result<String, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("a step can't be empty".into());
    }
    if text.chars().count() > MAX_TEXT {
        return Err(format!(
            "a step is one short line (at most {MAX_TEXT} characters): put the details in the description or a note"
        ));
    }
    Ok(text)
}

impl Task {
    /// The task's steps in order (removed ones left out).
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.clocks.steps.iter().filter(|s| !s.is_removed())
    }

    /// How many steps are done, and how many there are. `None`: it has no steps.
    pub fn steps_done(&self) -> Option<(usize, usize)> {
        if self.clocks.steps.is_empty() {
            return None;
        }
        let all = self.steps().count();
        (all > 0).then(|| (self.steps().filter(|s| s.done).count(), all))
    }

    /// Add steps last in the list. All of them or, with an error, none.
    pub fn add_steps<S: AsRef<str>>(&mut self, texts: &[S]) -> Result<(), String> {
        let texts: Vec<String> = texts
            .iter()
            .map(|t| clean(t.as_ref()))
            .collect::<Result<_, _>>()?;
        if self.steps().count() + texts.len() > MAX_STEPS {
            return Err(format!(
                "a task can have {MAX_STEPS} steps: split it into more tasks"
            ));
        }
        if texts.is_empty() {
            return Ok(());
        }
        let now = now_unix();
        for text in texts {
            let at = next_at(&self.clocks.steps);
            self.clocks.steps.push(Step {
                id: new_uid(),
                text,
                at,
                text_at: now,
                ..Step::default()
            });
        }
        self.touch();
        Ok(())
    }

    /// Change a step. Returns whether it is there and anything changed.
    fn change_step(&mut self, id: &str, change: impl FnOnce(&mut Step) -> bool) -> bool {
        let step = self.clocks.steps.iter_mut().find(|s| s.id == id);
        let changed = step.is_some_and(change);
        if changed {
            self.touch();
        }
        changed
    }

    /// Tick a step, or take the tick back.
    pub fn tick_step(&mut self, id: &str, done: bool) -> bool {
        self.change_step(id, |s| s.set_done(done))
    }

    pub fn rename_step(&mut self, id: &str, text: &str) -> Result<bool, String> {
        let text = clean(text)?;
        Ok(self.change_step(id, |s| s.set_text(&text)))
    }

    /// Remove a step, or bring it back.
    pub fn remove_step(&mut self, id: &str, removed: bool) -> bool {
        self.change_step(id, |s| s.set_removed(removed))
    }

    /// Change the texts of all steps, where `new` has something else. Not an edit of the
    /// task.
    pub fn rewrite_steps(&mut self, new: impl Fn(&str) -> Option<String>) -> bool {
        rewrite(&mut self.clocks.steps, new)
    }

    /// The steps `then` (the same task at an earlier time) had and that are gone or not the
    /// same now.
    pub fn steps_differ(&self, then: &Task) -> bool {
        differ(&self.clocks.steps, &then.clocks.steps)
    }

    /// Bring back the steps `then` had, as they were. Newer ones stay.
    pub fn restore_steps(&mut self, then: &Task) {
        restore(&mut self.clocks.steps, &then.clocks.steps);
    }
}

/// When each field of a task was last changed, and its steps, AI notes and short notes.
///
/// The lists are here because of older versions of hubba. One that is still running (an
/// AI app keeps `hubba mcp` open for days after an update) reads the file and writes it
/// back without the fields it doesn't know. But it does keep every clock, whatever it is
/// called. So in the file each list is a clock ([`STEPS`], [`AI_NOTES`], [`SHORT_NOTES`]),
/// whose `name` holds it as JSON.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clocks {
    fields: BTreeMap<String, Clock>,
    pub(crate) steps: Vec<Entry>,
    pub(crate) ai_notes: Vec<Entry>,
    pub(crate) short_notes: Vec<Entry>,
}

const STEPS: &str = "steps";
const AI_NOTES: &str = "ai_notes";
const SHORT_NOTES: &str = "short_notes";

impl Clocks {
    /// Neither clocks nor lists.
    pub fn nothing(&self) -> bool {
        self.fields.is_empty() && self.lists().all(|(_, list)| list.is_empty())
    }

    fn lists(&self) -> impl Iterator<Item = (&'static str, &Vec<Entry>)> {
        [
            (STEPS, &self.steps),
            (AI_NOTES, &self.ai_notes),
            (SHORT_NOTES, &self.short_notes),
        ]
        .into_iter()
    }

    /// Every step, AI note and short note, also the removed ones.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        (self.steps.iter())
            .chain(&self.ai_notes)
            .chain(&self.short_notes)
    }

    pub fn entries_mut(&mut self) -> impl Iterator<Item = &mut Entry> {
        (self.steps.iter_mut())
            .chain(&mut self.ai_notes)
            .chain(&mut self.short_notes)
    }

    /// Take in another device's lists of the same task. Returns whether anything changed.
    pub fn merge_lists(&mut self, theirs: &Clocks) -> bool {
        let steps = merge(&mut self.steps, &theirs.steps);
        let ai_notes = merge(&mut self.ai_notes, &theirs.ai_notes);
        merge_newest(&mut self.short_notes, &theirs.short_notes) || ai_notes || steps
    }
}

impl Deref for Clocks {
    type Target = BTreeMap<String, Clock>;

    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}

impl DerefMut for Clocks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fields
    }
}

impl Serialize for Clocks {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        for (field, clock) in &self.fields {
            map.serialize_entry(field, clock)?;
        }
        for (called, list) in self.lists().filter(|(_, list)| !list.is_empty()) {
            let name = serde_json::to_string(list).map_err(serde::ser::Error::custom)?;
            let clock = Clock {
                name,
                ..Clock::default()
            };
            map.serialize_entry(called, &clock)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Clocks {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut fields = BTreeMap::<String, Clock>::deserialize(d)?;
        let mut list = |called: &str| {
            fields.remove(called).map_or_default(|c| {
                serde_json::from_str(&c.name).unwrap_or_else(|_| {
                    // Broken: the rest of the board is fine, and what is here is kept.
                    fields.insert(format!("{called}-unreadable"), c);
                    Vec::new()
                })
            })
        };
        let (steps, ai_notes, short_notes) = (list(STEPS), list(AI_NOTES), list(SHORT_NOTES));
        Ok(Self {
            fields,
            steps,
            ai_notes,
            short_notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::text_hash;
    use crate::model::Board;
    use crate::sync::{mark_arrived, merge as merge_boards, stamp, to_share, Me};

    fn list(t: &Task) -> Vec<String> {
        t.steps()
            .map(|s| format!("{}{}", if s.done { "x " } else { "" }, s.text))
            .collect()
    }

    fn step(t: &Task, text: &str) -> String {
        t.steps().find(|s| s.text == text).unwrap().id.clone()
    }

    /// The same task on two devices.
    fn two(texts: &[&str]) -> (Task, Task) {
        let mut b = Board::default();
        let t = b.create("Weather-aware watering");
        t.add_steps(texts).unwrap();
        (t.clone(), t.clone())
    }

    fn sync(a: &mut Task, b: &mut Task) {
        merge(&mut a.clocks.steps, &b.clocks.steps);
        merge(&mut b.clocks.steps, &a.clocks.steps);
        assert_eq!(
            a.clocks.steps, b.clocks.steps,
            "both devices end up the same"
        );
        let again = a.clocks.steps.clone();
        assert!(!merge(&mut a.clocks.steps, &again), "and stay so");
    }

    #[test]
    fn ticking_on_two_devices_at_once_keeps_every_tick() {
        let (mut a, mut b) = two(&["Read", "Save", "Test"]);
        let ids: Vec<String> = a.steps().map(|s| s.id.clone()).collect();
        assert!(a.tick_step(&ids[0], true));
        assert!(!a.tick_step(&ids[0], true), "nothing changed");
        b.tick_step(&ids[1], true);
        a.add_steps(&["From a"]).unwrap();
        b.add_steps(&["From b"]).unwrap();
        sync(&mut a, &mut b);
        assert_eq!(a.steps_done(), Some((2, 5)));
        assert_eq!(list(&a)[..3], ["x Read", "x Save", "Test"]);
        // Taken back and ticked again within the same second: the last one wins.
        a.tick_step(&ids[0], false);
        a.tick_step(&ids[0], true);
        a.tick_step(&ids[0], false);
        sync(&mut b, &mut a);
        assert_eq!(b.steps_done(), Some((1, 5)));
    }

    #[test]
    fn a_new_text_is_taken_and_two_at_once_are_both_kept() {
        let (mut a, mut b) = two(&["Read", "Save"]);
        let id = step(&a, "Read");
        a.rename_step(&id, "  Read the\nforecast ").unwrap();
        b.tick_step(&id, true);
        sync(&mut a, &mut b);
        assert_eq!(list(&b), ["x Read the forecast", "Save"]);

        a.rename_step(&id, "Read on Monday").unwrap();
        a.rename_step(&id, "Read on Tuesday").unwrap();
        b.rename_step(&id, "Read twice").unwrap();
        sync(&mut a, &mut b);
        let mut got = list(&a);
        got.sort();
        assert_eq!(got, ["Save", "x Read on Tuesday", "x Read twice"]);
        // Back to an old text is a new choice too.
        a.rename_step(&id, "Read").unwrap();
        sync(&mut a, &mut b);
        assert!(list(&b).contains(&"x Read".to_owned()), "{:?}", list(&b));
        assert_eq!(b.steps().count(), 3);
    }

    #[test]
    fn a_removed_step_stays_away_unless_it_was_changed_meanwhile() {
        let (mut a, mut b) = two(&["Read", "Save", "Test"]);
        let (read, save) = (step(&a, "Read"), step(&a, "Save"));
        a.remove_step(&read, true);
        a.remove_step(&save, true);
        b.rename_step(&save, "Save it once an hour").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(list(&a), ["Save it once an hour", "Test"]);
        // Undo.
        b.remove_step(&read, false);
        sync(&mut a, &mut b);
        assert_eq!(a.steps().count(), 3);
        // All removed: the task has no steps any more.
        for id in a.steps().map(|s| s.id.clone()).collect::<Vec<_>>() {
            a.remove_step(&id, true);
        }
        assert_eq!(a.steps_done(), None);
    }

    /// Three devices change the same steps at random and meet at random. In the end they
    /// agree, and every text that was the last word somewhere is still there.
    #[test]
    fn devices_always_agree_in_the_end() {
        let rounds = if cfg!(miri) { 3 } else { 300 };
        let mut seed = 7_u64;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for round in 0..rounds {
            let (a, b) = two(&["one", "two"]);
            let mut all = [a.clone(), b, a];
            for n in 0..12 {
                let t = &mut all[random(3)];
                let ids: Vec<String> = t.steps().map(|s| s.id.clone()).collect();
                let kind = random(6);
                if kind == 0 || ids.is_empty() {
                    t.add_steps(&[format!("new {n}")]).unwrap();
                    continue;
                }
                let id = &ids[random(ids.len())];
                match kind {
                    1 => drop(t.rename_step(id, &format!("text {}", random(4)))),
                    2 => drop(t.remove_step(id, true)),
                    3 => {
                        let theirs = all[random(3)].clocks.steps.clone();
                        merge(&mut all[random(3)].clocks.steps, &theirs);
                    }
                    _ => {
                        let done = random(2) == 0;
                        t.tick_step(id, done);
                    }
                }
            }
            let last: Vec<Vec<Step>> = all.iter().map(|t| t.clocks.steps.clone()).collect();
            for _ in 0..4 {
                for (i, j) in [(0, 1), (1, 2), (2, 0), (1, 0), (2, 1), (0, 2)] {
                    let theirs = all[j].clocks.steps.clone();
                    merge(&mut all[i].clocks.steps, &theirs);
                }
            }
            for t in &all[1..] {
                assert_eq!(t.clocks.steps, all[0].clocks.steps, "round {round}");
            }
            for s in last.iter().flatten().filter(|s| !s.is_removed()) {
                let h = text_hash(&s.text);
                let known = |x: &Step| x.text == s.text || x.id == s.id && x.was.contains(&h);
                assert!(
                    all[0].clocks.steps.iter().any(known),
                    "round {round}: {s:?}"
                );
            }
        }
    }

    #[test]
    fn a_step_is_one_short_line() {
        let mut b = Board::default();
        let t = b.create("x");
        assert!(t.add_steps(&["fine", " \n "]).is_err());
        assert!(t.add_steps(&["a".repeat(MAX_TEXT + 1)]).is_err());
        assert!(t.add_steps(&vec!["a"; MAX_STEPS + 1]).is_err());
        assert_eq!(t.steps_done(), None, "all or none");
        t.add_steps(&["å".repeat(MAX_TEXT)]).unwrap();
        assert_eq!(t.steps_done(), Some((0, 1)));
    }

    /// What hubba 0.2.28 does to a task in the file: fields it doesn't know are gone, the
    /// clocks are all there.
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
    fn steps_survive_an_older_hubba() {
        let (t, _) = two(&["Read", "Save"]);
        let json = serde_json::to_string(&t).unwrap();
        let old: OldTask = serde_json::from_str(&json).unwrap();
        let json = serde_json::to_string(&old).unwrap();
        let back: Task = serde_json::from_str(&json).unwrap();
        assert_eq!(back.clocks, t.clocks);

        // Without steps nothing about them is saved.
        let plain = Board::default().create("x").clone();
        assert!(!serde_json::to_string(&plain).unwrap().contains("clocks"));
    }

    #[test]
    fn steps_that_cannot_be_read_leave_the_board_alone_and_are_kept() {
        let (t, _) = two(&["Read"]);
        let mut v = serde_json::to_value(&t).unwrap();
        v["clocks"]["steps"]["name"] = "not json".into();
        let mut t: Task = serde_json::from_value(v).unwrap();
        assert_eq!(t.steps_done(), None);
        t.add_steps(&["New"]).unwrap();
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(v["clocks"]["steps-unreadable"]["name"], "not json");
        let t: Task = serde_json::from_value(v).unwrap();
        assert_eq!(list(&t), ["New"]);
    }

    #[test]
    fn boards_sync_steps_and_say_where_a_text_is_from() {
        let me = |id: &str| Me {
            id: id.into(),
            name: id.to_uppercase(),
        };
        let mut a = Board::default();
        a.create("Watering").add_steps(&["Read", "Save"]).unwrap();
        stamp(&mut a, &me("a"));
        let mut b = Board::default();
        let send = |from: &Board, name: &str, to: &mut Board, m: &Me| {
            let mut x: Board = serde_json::from_str(&to_share(from).unwrap()).unwrap();
            mark_arrived(&mut x, name);
            merge_boards(to, x);
            stamp(to, m);
        };
        send(&a, "A", &mut b, &me("b"));
        let t = &mut b.tasks[0];
        assert!(t.steps().all(|s| s.from_device.as_deref() == Some("A")));
        let id = step(t, "Save");
        t.rename_step(&id, "Save hourly").unwrap();
        send(&b, "B", &mut a, &me("a"));
        let from: Vec<_> = a.tasks[0].steps().map(|s| s.from_device.clone()).collect();
        assert_eq!(from, [None, Some("B".to_owned())]);
        assert!(!to_share(&a).unwrap().contains("from_device"));

        // A device that never heard of steps sends the task without them.
        let mut old = b.clone();
        old.tasks[0].clocks.steps.clear();
        old.tasks[0].title = "Water".into();
        old.tasks[0].updated_at += 5;
        stamp(&mut old, &me("old"));
        send(&old, "OLD", &mut a, &me("a"));
        assert_eq!(a.tasks[0].title, "Water");
        assert_eq!(list(&a.tasks[0]), ["Read", "Save hourly"]);
    }

    #[test]
    fn an_older_version_brings_steps_back_and_can_be_undone() {
        let (then, mut now) = two(&["Read", "Save", "Test"]);
        assert!(!now.steps_differ(&then));
        now.add_steps(&["Newer"]).unwrap();
        assert!(!now.steps_differ(&then), "newer steps stay");
        now.remove_step(&step(&now, "Read"), true);
        now.rename_step(&step(&now, "Save"), "Other").unwrap();
        now.tick_step(&step(&now, "Test"), true);
        assert!(now.steps_differ(&then));
        now.restore_steps(&then);
        assert_eq!(list(&now), ["Read", "Save", "Test", "Newer"]);
        assert!(!now.steps_differ(&then));
    }

    #[test]
    fn task_numbers_in_steps_follow_a_move() {
        let (mut t, _) = two(&["Like T-3", "Gone T-3"]);
        t.remove_step(&step(&t, "Gone T-3"), true);
        let new = |s: &str| s.contains("T-3").then(|| s.replace("T-3", "WEB-1"));
        assert!(t.rewrite_steps(new));
        assert!(!t.rewrite_steps(new));
        assert_eq!(list(&t), ["Like WEB-1"]);
    }
}
