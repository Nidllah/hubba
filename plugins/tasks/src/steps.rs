//! Steps in a task (T-199): a short checklist that a person and an AI tick off together.
//!
//! Every step is its own thing, so two devices can change the same list at once and
//! nothing is lost ([`merge`]):
//!
//! - Steps are combined. One device never sending a step means nothing (it may be too
//!   old to know steps); a removed step stays in the list, marked as removed.
//! - Ticked or not: the newest choice wins.
//! - The text: a newer text replaces the ones it was made from. Changed on two devices at
//!   once, both texts are kept, as two steps.
//! - Removed on one device while its text was changed on another: it stays.
//!
//! Steps are saved inside the task's clocks (see [`Clocks`]): the one place where a hubba
//! from before steps keeps what it doesn't know.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};

use hubba_core::serde_json;
use hubba_core::sync::{hash64, new_uid, Clock};
use hubba_core::time::now_unix;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::model::Task;

/// More steps than this is a project, not a task.
pub const MAX_STEPS: usize = 100;
/// The longest text of a step, in characters.
pub const MAX_TEXT: usize = 500;

/// One step of a task. Changed only through [`Task`]'s functions below.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Step {
    /// The same on every device.
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Where it comes in the list: when it was added, in milliseconds. Never changes.
    pub at: i64,
    /// Unix seconds when the text, the tick and "removed" were last changed; always
    /// later than what they replaced, also with a clock that is behind.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub text_at: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub done_at: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub removed_at: i64,
    /// Removed while it had this text ([`text_hash`]). With another text it is back:
    /// someone who hadn't seen the removal changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
    /// Texts it had before ([`text_hash`]). Tells a newer text from one that was written
    /// on another device at the same time.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub was: BTreeSet<u64>,
    /// The device the text arrived from, like [`crate::model::Note::from_device`]: set by
    /// the receiver, never shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_device: Option<String>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn text_hash(text: &str) -> u64 {
    hash64(text.as_bytes())
}

/// Now, but always later than `before`.
fn after(before: i64) -> i64 {
    now_unix().max(before + 1)
}

impl Step {
    pub fn is_removed(&self) -> bool {
        self.removed.is_some_and(|h| h == text_hash(&self.text))
    }

    fn set_done(&mut self, done: bool) -> bool {
        if self.done == done {
            return false;
        }
        self.done = done;
        self.done_at = after(self.done_at);
        true
    }

    fn set_text(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        self.was.insert(text_hash(&self.text));
        self.was.remove(&text_hash(text));
        text.clone_into(&mut self.text);
        self.text_at = after(self.text_at);
        self.from_device = None;
        true
    }

    fn set_removed(&mut self, removed: bool) -> bool {
        if self.is_removed() == removed {
            return false;
        }
        self.removed = removed.then(|| text_hash(&self.text));
        self.removed_at = after(self.removed_at);
        true
    }

    /// Take in the same step from another device. Returns the text that was written at
    /// the same time as the one it has now, as a step of its own.
    fn merge(&mut self, other: &Step) -> Option<Step> {
        let mut lost = None;
        if self.text == other.text {
            self.text_at = self.text_at.max(other.text_at);
        } else {
            let (mine, theirs) = (text_hash(&self.text), text_hash(&other.text));
            let (newer, older) = (self.was.contains(&theirs), other.was.contains(&mine));
            let take = if newer == older {
                (other.text_at, &other.text) > (self.text_at, &self.text)
            } else {
                older
            };
            if !newer && !older {
                let loser = if take { &*self } else { other };
                lost = (!loser.is_removed()).then(|| Step {
                    // The same on every device, so it is only added once.
                    id: format!(
                        "{:016x}",
                        hash64(format!("{}/{}", loser.id, loser.text).as_bytes())
                    ),
                    text: loser.text.clone(),
                    done: loser.done,
                    at: loser.at + 1,
                    text_at: loser.text_at,
                    done_at: loser.done_at,
                    from_device: loser.from_device.clone(),
                    ..Step::default()
                });
            }
            self.was.extend([mine, theirs]);
            if take {
                self.text.clone_from(&other.text);
                self.text_at = other.text_at;
                self.from_device.clone_from(&other.from_device);
            }
        }
        self.was.extend(&other.was);
        self.was.remove(&text_hash(&self.text));
        if (other.done_at, other.done) > (self.done_at, self.done) {
            (self.done_at, self.done) = (other.done_at, other.done);
        }
        if (other.removed_at, other.removed) > (self.removed_at, self.removed) {
            (self.removed_at, self.removed) = (other.removed_at, other.removed);
        }
        lost
    }
}

/// Take in another device's steps of the same task. Returns whether `mine` changed.
pub fn merge(mine: &mut Vec<Step>, theirs: &[Step]) -> bool {
    let mut changed = false;
    let mut lost = Vec::new();
    for other in theirs {
        if let Some(step) = mine.iter_mut().find(|s| s.id == other.id) {
            if step == other {
                continue;
            }
            let before = step.clone();
            lost.extend(step.merge(other));
            changed |= *step != before;
        } else {
            mine.push(other.clone());
            changed = true;
        }
    }
    for step in lost {
        // There already: it may have been changed or removed since.
        if !mine.iter().any(|s| s.id == step.id) {
            mine.push(step);
            changed = true;
        }
    }
    if changed {
        sort(mine);
    }
    changed
}

fn sort(steps: &mut [Step]) {
    steps.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
}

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
            // Some room between them, for a text that was changed on two devices.
            let last = self.clocks.steps.last().map_or(0, |s| s.at + 10);
            self.clocks.steps.push(Step {
                id: new_uid(),
                text,
                at: last.max(now * 1000),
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
        let mut changed = false;
        for s in &mut self.clocks.steps {
            if let Some(text) = new(&s.text) {
                let from = s.from_device.take();
                // A removed step stays removed.
                let removed = s.is_removed();
                changed |= s.set_text(&text);
                if removed {
                    s.removed = Some(text_hash(&s.text));
                }
                s.from_device = from;
            }
        }
        changed
    }

    /// The steps `then` (the same task at an earlier time) had and that are gone or not the
    /// same now.
    pub fn steps_differ(&self, then: &Task) -> bool {
        then.steps().any(|old| {
            !self
                .steps()
                .any(|s| s.id == old.id && s.text == old.text && s.done == old.done)
        })
    }

    /// Bring back the steps `then` had, as they were. Newer ones stay.
    pub fn restore_steps(&mut self, then: &Task) {
        for old in then.steps() {
            if let Some(s) = self.clocks.steps.iter_mut().find(|s| s.id == old.id) {
                s.set_text(&old.text);
                s.set_done(old.done);
                s.set_removed(false);
            } else {
                self.clocks.steps.push(old.clone());
            }
        }
        sort(&mut self.clocks.steps);
    }
}

/// When each field of a task was last changed, and its steps.
///
/// The steps are here because of older versions of hubba. One that is still running (an
/// AI app keeps `hubba mcp` open for days after an update) reads the file and writes it
/// back without the fields it doesn't know. But it does keep every clock, whatever it is
/// called. So in the file the steps are a clock named [`STEPS`], whose `name` holds them
/// as JSON.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clocks {
    fields: BTreeMap<String, Clock>,
    pub(crate) steps: Vec<Step>,
}

const STEPS: &str = "steps";
const UNREADABLE: &str = "steps-unreadable";

impl Clocks {
    /// Neither clocks nor steps.
    pub fn nothing(&self) -> bool {
        self.fields.is_empty() && self.steps.is_empty()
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
        if !self.steps.is_empty() {
            let name = serde_json::to_string(&self.steps).map_err(serde::ser::Error::custom)?;
            let clock = Clock {
                name,
                ..Clock::default()
            };
            map.serialize_entry(STEPS, &clock)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Clocks {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut fields = BTreeMap::<String, Clock>::deserialize(d)?;
        let steps = fields.remove(STEPS).map_or_default(|c| {
            serde_json::from_str(&c.name).unwrap_or_else(|_| {
                // Broken: the rest of the board is fine, and what is here is kept.
                fields.insert(UNREADABLE.to_owned(), c);
                Vec::new()
            })
        });
        Ok(Self { fields, steps })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
