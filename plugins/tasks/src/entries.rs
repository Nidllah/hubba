//! Lists in a task that several devices change at once: its steps (`steps.rs`), its AI notes
//! (`ai_notes.rs`) and the short texts of notes (`short_notes.rs`).
//!
//! Every entry is its own thing, so two devices can change the same list and nothing is lost
//! ([`merge`]):
//!
//! - Entries are combined. One device never sending an entry means nothing (it may be too
//!   old to know them); a removed one stays in the list, marked as removed.
//! - Ticked or not: the newest choice wins.
//! - The text: a newer text replaces the ones it was made from. Changed on two devices at
//!   once, both texts are kept, as two entries.
//! - Removed on one device while its text was changed on another: it stays.
//!
//! Of two short texts for the same note only the newest is kept ([`merge_newest`]): the
//! whole note is still there.

use std::collections::BTreeSet;

use hubba_core::sync::hash64;
use hubba_core::time::now_unix;
use serde::{Deserialize, Serialize};

/// One entry of a list: a step, an AI note, or the short text of a note. Changed only
/// through [`Task`]'s functions in `steps.rs`, `ai_notes.rs` and `short_notes.rs`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Entry {
    /// The same on every device. A short text has the hash of its note.
    pub id: String,
    /// What an AI note is about. Never changes. Steps have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub text: String,
    /// Who wrote an AI note's text, like [`crate::model::Note::author`]. Steps don't say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// A step that is ticked.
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

pub(crate) fn text_hash(text: &str) -> u64 {
    hash64(text.as_bytes())
}

/// Now, but always later than `before`.
fn after(before: i64) -> i64 {
    now_unix().max(before + 1)
}

impl Entry {
    pub fn is_removed(&self) -> bool {
        self.removed.is_some_and(|h| h == text_hash(&self.text))
    }

    pub(crate) fn set_done(&mut self, done: bool) -> bool {
        if self.done == done {
            return false;
        }
        self.done = done;
        self.done_at = after(self.done_at);
        true
    }

    pub(crate) fn set_text(&mut self, text: &str) -> bool {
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

    pub(crate) fn set_removed(&mut self, removed: bool) -> bool {
        if self.is_removed() == removed {
            return false;
        }
        self.removed = removed.then(|| text_hash(&self.text));
        self.removed_at = after(self.removed_at);
        true
    }

    /// Take in the same entry from another device. Returns the text that was written at
    /// the same time as the one it has now, as an entry of its own.
    fn merge(&mut self, other: &Entry) -> Option<Entry> {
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
                lost = (!loser.is_removed()).then(|| Entry {
                    // The same on every device, so it is only added once.
                    id: format!(
                        "{:016x}",
                        hash64(format!("{}/{}", loser.id, loser.text).as_bytes())
                    ),
                    title: loser.title.clone(),
                    text: loser.text.clone(),
                    author: loser.author.clone(),
                    done: loser.done,
                    at: loser.at + 1,
                    text_at: loser.text_at,
                    done_at: loser.done_at,
                    from_device: loser.from_device.clone(),
                    ..Entry::default()
                });
            }
            self.was.extend([mine, theirs]);
            if take {
                self.text.clone_from(&other.text);
                self.text_at = other.text_at;
                self.author.clone_from(&other.author);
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

/// Take in another device's list of the same task. Returns whether `mine` changed.
pub fn merge(mine: &mut Vec<Entry>, theirs: &[Entry]) -> bool {
    let mut lost = Vec::new();
    let mut changed = take_in(mine, theirs, &mut lost);
    for e in lost {
        // There already: it may have been changed or removed since.
        if !mine.iter().any(|x| x.id == e.id) {
            mine.push(e);
            changed = true;
        }
    }
    if changed {
        sort(mine);
    }
    changed
}

/// Like [`merge`], but of two texts written at the same time only the newest is kept.
pub fn merge_newest(mine: &mut Vec<Entry>, theirs: &[Entry]) -> bool {
    let changed = take_in(mine, theirs, &mut Vec::new());
    if changed {
        sort(mine);
    }
    changed
}

/// `lost`: gets the texts that had to give way ([`Entry::merge`]).
fn take_in(mine: &mut Vec<Entry>, theirs: &[Entry], lost: &mut Vec<Entry>) -> bool {
    let mut changed = false;
    for other in theirs {
        if let Some(e) = mine.iter_mut().find(|e| e.id == other.id) {
            if e == other {
                continue;
            }
            let before = e.clone();
            lost.extend(e.merge(other));
            changed |= *e != before;
        } else {
            mine.push(other.clone());
            changed = true;
        }
    }
    changed
}

/// The entry `from` is called `to` from now on. Is there one with that name already
/// (another device was first), they become one, as `merge` does it.
pub(crate) fn follow(
    list: &mut Vec<Entry>,
    from: &str,
    to: &str,
    merge: fn(&mut Vec<Entry>, &[Entry]) -> bool,
) {
    let Some(i) = list.iter().position(|e| e.id == from) else {
        return;
    };
    let mut e = list.remove(i);
    to.clone_into(&mut e.id);
    merge(list, &[e]);
}

/// Oldest first, the same on every device.
fn sort(list: &mut [Entry]) {
    list.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
}

/// Where a new entry comes: last. Some room after the one before it, for a text that was
/// changed on two devices ([`Entry::merge`]).
pub(crate) fn next_at(list: &[Entry]) -> i64 {
    let after = list.last().map_or(0, |e| e.at + 10);
    after.max(now_unix() * 1000)
}

/// Change the texts of all entries, where `new` has something else. Not an edit of the task.
pub(crate) fn rewrite(list: &mut [Entry], new: impl Fn(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for e in list {
        if let Some(text) = new(&e.text) {
            let from = e.from_device.take();
            // A removed one stays removed.
            let removed = e.is_removed();
            changed |= e.set_text(&text);
            if removed {
                e.removed = Some(text_hash(&e.text));
            }
            e.from_device = from;
        }
    }
    changed
}

/// Does `then` (the same list at an earlier time) have an entry that is gone or not the same
/// `now`?
pub(crate) fn differ(now: &[Entry], then: &[Entry]) -> bool {
    then.iter().filter(|e| !e.is_removed()).any(|old| {
        !now.iter()
            .any(|e| !e.is_removed() && e.id == old.id && e.text == old.text && e.done == old.done)
    })
}

/// Bring back the entries `then` had, as they were. Newer ones stay.
pub(crate) fn restore(now: &mut Vec<Entry>, then: &[Entry]) {
    for old in then.iter().filter(|e| !e.is_removed()) {
        if let Some(e) = now.iter_mut().find(|e| e.id == old.id) {
            if e.set_text(&old.text) {
                e.author.clone_from(&old.author);
            }
            e.set_done(old.done);
            e.set_removed(false);
        } else {
            now.push(old.clone());
        }
    }
    sort(now);
}
