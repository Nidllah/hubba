//! The task data and everything you can do to it, without any UI.
//! Both the board UI and the agent tools (MCP) go through these functions.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use hubba_core::serde_json::Value;
use hubba_core::time::now_unix;
use serde::{Deserialize, Serialize};

use crate::steps::Clocks;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Todo,
    InProgress,
    Done,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::Todo, Status::InProgress, Status::Done];

    pub fn label(self) -> &'static str {
        match self {
            Status::Todo => "To do",
            Status::InProgress => "In progress",
            Status::Done => "Done",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::InProgress => "in_progress",
            Status::Done => "done",
        }
    }

    /// Accepts the forms agents and people tend to write.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "todo" | "to_do" | "backlog" | "open" => Some(Status::Todo),
            "in_progress" | "inprogress" | "doing" | "working" | "started" | "wip" => {
                Some(Status::InProgress)
            }
            "done" | "closed" | "finished" | "complete" | "completed" => Some(Status::Done),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    #[default]
    Medium,
    High,
}

impl Priority {
    pub const ALL: [Priority; 3] = [Priority::High, Priority::Medium, Priority::Low];

    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::Medium => "Medium",
            Priority::High => "High",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Priority::Low => "low",
            Priority::Medium => "medium",
            Priority::High => "high",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "low" | "l" => Some(Priority::Low),
            "medium" | "med" | "m" | "normal" => Some(Priority::Medium),
            "high" | "h" | "urgent" => Some(Priority::High),
            _ => None,
        }
    }
}

/// How an AI starts a note when it can't go on without the person (T-196).
const WAITING: &str = "waiting for you";

/// What a note that starts with "Waiting for you:" asks. Forgiving about capitals, bold
/// marks and a missing colon, since any AI may have written it.
pub(crate) fn question(note: &str) -> Option<&str> {
    let note = note.trim_start_matches(|c: char| c.is_whitespace() || "*_#>".contains(c));
    let (start, rest) = note.split_at_checked(WAITING.len())?;
    if !start.eq_ignore_ascii_case(WAITING) || rest.starts_with(char::is_alphanumeric) {
        return None;
    }
    let rest = rest.trim_start_matches(['*', '_']);
    Some(match rest.trim_start().strip_prefix([':', '-', '–', '—']) {
        Some(asked) => asked.trim_start_matches(['*', '_']).trim(),
        // "Waiting for you to test it": only makes sense whole.
        None if rest.trim().chars().any(char::is_alphanumeric) => note.trim(),
        None => "",
    })
}

/// Of a note that is a question to the person: what it says without "Waiting for you".
pub(crate) fn answered_question(note: &str) -> Option<&str> {
    let asked = question(note)?;
    let at = |s: &str| {
        s.get(..WAITING.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(WAITING))
    };
    Some(if at(asked) {
        &asked[WAITING.len()..]
    } else {
        asked
    })
}

/// The first sentence of a text, on one line. A dot ends one only before a space and a new
/// beginning, so "0.3.0", "e.g. this" and "T-12." in the middle don't. Nor does the one after
/// the letter or number of a choice: "B. Keep the words." is one sentence.
pub(crate) fn first_sentence(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    // Bold marks and headings say nothing here.
    let line = line.unwrap_or_default().replace("**", "");
    let line = line.trim_start_matches(['#', '-', ' ']);
    let end = line.char_indices().find_map(|(i, c)| {
        let after = &line[i + c.len_utf8()..];
        let next = after.trim_start().chars().next()?;
        let ends = matches!(c, '.' | '!' | '?') && after.starts_with(char::is_whitespace);
        let choice = |w: &str| {
            let w = w.trim_end_matches('.');
            w.chars().count() == 1 || w.bytes().all(|b| b.is_ascii_digit())
        };
        let only_choice = c == '.' && line[..i].split_whitespace().all(choice);
        (ends && !next.is_lowercase() && !only_choice).then_some(i + c.len_utf8())
    });
    line[..end.unwrap_or(line.len())].to_owned()
}

/// An AI that can't go on before the person answers (see [`Task::waiting`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waiting<'a> {
    pub note: &'a Note,
    /// May be empty: some only say that they wait.
    pub question: &'a str,
}

/// One entry in a task's note log.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub at: i64,
    /// "me" for the person, or the agent's name (e.g. "agent", "claude").
    pub author: String,
    pub text: String,
    /// The device it arrived from, if it wasn't written on this one (T-154). Set by the
    /// receiver and never shared, so a sender can't claim otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_device: Option<String>,
}

/// A picture attached to a task (e.g. a pasted screenshot). The PNG itself is a file in
/// the plugin's `images/` folder named after `id` (see `images.rs`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Image {
    /// Hash of the PNG bytes (16 hex characters), also its file name.
    pub id: String,
    pub w: u32,
    pub h: u32,
    /// Unix seconds when it was added.
    pub at: i64,
    /// Removed by someone. Kept (like deleted tasks) so the removal reaches other devices.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// It is a copy of this picture, on which the person drew a ring around what they mean
    /// (T-257). An older hubba drops this, and still shows the ring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_on: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The log. Show one with [`Task::note_text`]: it may have a shorter text.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Pictures, oldest first. Use [`Task::images`] for the ones not removed.
    #[serde(default, rename = "images", skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Image>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Stable id that is the same on every device (the number can change if two
    /// devices both made a "T-5"). Filled in by sync; empty for brand-new tasks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// When and where each field was last changed (see `sync.rs`), and the task's steps,
    /// AI notes and short notes (see `steps.rs`; read them with [`Task::steps`],
    /// [`Task::ai_notes`] and [`Task::note_text`]).
    #[serde(default, skip_serializing_if = "Clocks::nothing")]
    pub clocks: Clocks,
    /// The task's key on its board (T-158), e.g. "T-12" on hubba or "TFM-3": every
    /// board has its own prefix and numbers ([`BoardDef::prefix`]). Empty in data from
    /// before boards had their own numbers, until [`Board::settle_keys`] gives it one.
    /// `id` stays the same on every board and is only used inside hubba.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Keys the task had before (T-158): its old "T-" key when its board got its own
    /// numbers, or its key on a board it was moved away from. Mentions of these in the
    /// board's descriptions and notes are changed to the new key. Never reused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
    /// Put away in the archive (T-159), or taken back out (`false`). Any task can be: a
    /// finished one, or an idea nobody went on with (T-186; a hubba before that only
    /// knows finished ones and keeps showing the others on the board). `None`: never
    /// archived, or an older hubba dropped the value (`sync.rs` gets it back from its
    /// clock).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    /// Notes taken back with "Undo" right after they were added (their
    /// [`crate::sync::note_hash`]), so another device that already got one drops it too.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub taken_back: BTreeSet<u64>,
}

impl Task {
    /// Is it in the archive instead of its column?
    pub fn is_archived(&self) -> bool {
        self.archived == Some(true)
    }

    /// Move it to another column. A task in the archive comes back to the board with it.
    pub fn set_status(&mut self, status: Status) {
        if self.status != status {
            self.status = status;
            if self.archived == Some(true) {
                self.archived = Some(false);
            }
        }
    }

    /// Put it in the archive or take it back out, to the column it was in. Not an edit of
    /// the task: `updated_at` stays. Returns whether anything changed.
    pub fn set_archived(&mut self, on: bool) -> bool {
        if self.is_archived() == on {
            return false;
        }
        self.archived = Some(on);
        true
    }

    /// Since when it has been lying in Done: when it was finished, or taken back out of
    /// the archive if that was later (so it isn't put away again right after).
    pub fn in_done_since(&self) -> i64 {
        let back = self.clocks.get(crate::sync::ARCHIVED).map_or(0, |c| c.at);
        self.status_changed_at().max(back)
    }

    /// The time that says where an archived task belongs in the archive: when it was
    /// finished, or when it was put away if it never was (`i64::MAX`: just now, not
    /// stamped yet).
    pub fn archive_time(&self) -> i64 {
        if self.status == Status::Done {
            return self.status_changed_at();
        }
        let c = self.clocks.get(crate::sync::ARCHIVED);
        c.filter(|c| c.h == crate::sync::archived_hash())
            .map_or(i64::MAX, |c| c.at)
    }

    /// Human-friendly key, e.g. "T-12" or "TFM-3" (see [`Task::key`] the field).
    pub fn key(&self) -> String {
        if self.key.is_empty() {
            format!("T-{}", self.id)
        } else {
            self.key.clone()
        }
    }

    /// Is its key `key` (any case)? Like `key() == key`, without making a string.
    pub fn has_key(&self, key: &str) -> bool {
        if self.key.is_empty() {
            key.rsplit_once('-')
                .is_some_and(|(p, n)| p.eq_ignore_ascii_case("T") && n.parse() == Ok(self.id))
        } else {
            self.key.eq_ignore_ascii_case(key)
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = now_unix();
    }

    /// The pictures on the task (removed ones left out), oldest first.
    pub fn images(&self) -> impl Iterator<Item = &Image> {
        self.pictures.iter().filter(|i| !i.removed)
    }

    /// Attach a picture. Adding one that is already there does nothing (it is only
    /// brought back if it had been removed). Returns false if nothing changed.
    pub fn add_image(&mut self, img: Image) -> bool {
        match self.pictures.iter_mut().find(|i| i.id == img.id) {
            Some(i) if !i.removed => return false,
            Some(i) => {
                // Removed before: bring it back as a new picture. Always later than the
                // removal, which wins on other devices if the two are from the same second.
                let at = img.at.max(i.at + 1);
                *i = Image { at, ..img };
            }
            None => self.pictures.push(img),
        }
        self.touch();
        true
    }

    /// Remove a picture. Returns false if the task has no such picture.
    pub fn remove_image(&mut self, id: &str) -> bool {
        match self.pictures.iter_mut().find(|i| i.id == id && !i.removed) {
            Some(i) => {
                i.removed = true;
                // Not before it was added, if the clock was set back since.
                i.at = now_unix().max(i.at);
                self.touch();
                true
            }
            None => false,
        }
    }

    /// Undo [`Task::remove_image`].
    pub fn restore_image(&mut self, id: &str) -> bool {
        match self.pictures.iter_mut().find(|i| i.id == id && i.removed) {
            Some(i) => {
                i.removed = false;
                i.at = now_unix().max(i.at + 1);
                self.touch();
                true
            }
            None => false,
        }
    }

    /// Does an AI wait for the person? Yes while the newest note is an AI's "Waiting for
    /// you: …" (T-196). Anyone's next note ends it, and so does finishing the task.
    pub fn waiting(&self) -> Option<Waiting<'_>> {
        (self.status != Status::Done && !self.is_archived())
            .then(|| self.last_question())
            .flatten()
    }

    /// The question of [`Task::waiting`], also when the task is done.
    pub fn last_question(&self) -> Option<Waiting<'_>> {
        let note = self.notes.last().filter(|n| n.author != "me")?;
        let question = question(self.note_text(note))?;
        Some(Waiting { note, question })
    }

    /// The time for a note written at `now`: never before the question it may answer. The
    /// clock of the device that asked can be ahead, and sync sorts the notes by time.
    pub(crate) fn next_note_at(&self, now: i64) -> i64 {
        self.waiting().map_or(now, |w| now.max(w.note.at + 1))
    }

    /// Whole days it has been In progress. `None` in the other columns.
    pub fn days_in_progress(&self, now: i64) -> Option<i64> {
        (self.status == Status::InProgress && !self.is_archived())
            .then(|| (now - self.status_changed_at()).max(0) / 86_400)
    }

    /// The newest note's first sentence, for the card (T-232). `None`: there is no note, or
    /// it is a question to the person, which a card shows in its own way ([`Task::waiting`]).
    pub fn news(&self) -> Option<String> {
        let note = self.notes.last()?;
        let text = self.note_text(note);
        if note.author != "me" && question(text).is_some() {
            return None;
        }
        Some(first_sentence(text)).filter(|s| !s.is_empty())
    }

    /// Has an AI written a note since the task last changed column? Before sync has
    /// stamped it nobody knows when that was, and any note counts.
    pub fn told_since_move(&self) -> bool {
        let moved = self.clocks.get("status").map_or(0, |c| c.at);
        self.notes.iter().any(|n| n.author != "me" && n.at >= moved)
    }

    /// Has every tag in `tags` (compared with [`tag_key`]). An empty list matches all.
    pub fn has_tags(&self, tags: &[String]) -> bool {
        tags.iter()
            .all(|w| self.tags.iter().any(|t| same_tag(t, w)))
    }

    /// Issue (tag "issue" or "bug") or feature (tag "feature"); issue wins if both.
    pub fn kind(&self) -> Option<Kind> {
        let has = |name| self.tags.iter().any(|t| same_tag(t, name));
        if has("issue") || has("bug") {
            Some(Kind::Issue)
        } else if has("feature") {
            Some(Kind::Feature)
        } else {
            None
        }
    }

    /// When the task last changed column (for "recently done"). Known once sync has
    /// stamped it; until then, when it was last changed at all.
    pub fn status_changed_at(&self) -> i64 {
        self.clocks.get("status").map_or(self.updated_at, |c| c.at)
    }
}

/// From how many days In progress on a card says so, and from when it stands out (T-202).
pub const DAYS_SHOWN: i64 = 3;
pub const DAYS_LONG: i64 = 7;

/// Order of the cards in a column.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// High first, then most recently changed.
    #[default]
    Priority,
    /// Most recently changed first.
    Recent,
    /// Oldest (created) first.
    Oldest,
    /// Most recently moved into this column first (made for Done).
    Finished,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Priority, Sort::Recent, Sort::Oldest, Sort::Finished];

    pub fn label(self, status: Status) -> &'static str {
        match (self, status) {
            (Sort::Priority, _) => "Priority",
            (Sort::Recent, _) => "Last changed",
            (Sort::Oldest, _) => "Oldest first",
            (Sort::Finished, Status::Done) => "Recently done",
            (Sort::Finished, _) => "Recently moved here",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Sort::Priority => "priority",
            Sort::Recent => "recent",
            Sort::Oldest => "oldest",
            Sort::Finished => "finished",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "priority" | "prio" => Some(Sort::Priority),
            "recent" | "last_changed" | "updated" | "newest" => Some(Sort::Recent),
            "oldest" | "oldest_first" | "created" => Some(Sort::Oldest),
            "finished" | "recently_done" | "done" | "moved" => Some(Sort::Finished),
            _ => None,
        }
    }

    /// What a column is sorted by until the person picks something else.
    pub fn default_for(status: Status) -> Self {
        match status {
            Status::Done => Sort::Finished,
            _ => Sort::Priority,
        }
    }
}

/// Everything the tasks plugin stores (saved as `tasks.json`).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Board {
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// Deleted tasks, kept so the deletion can reach other devices (and nothing is
    /// ever really lost).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted: Vec<Task>,
    /// Fields that were changed on two devices before they could sync.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
    /// Colours the person picked for tags, by [`tag_key`]. Tags not in here get an
    /// automatic colour ([`Board::tag_color`]). Synced: the newest choice wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tag_colors: BTreeMap<String, TagColor>,
    /// Task boards (separate workspaces), by [`tag_key`] of their name. A board shows
    /// the tasks that have its name as a tag. Synced: the newest change wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub boards: BTreeMap<String, BoardDef>,
    /// Unix seconds when the trash was last emptied: tasks deleted before then are no
    /// longer shown in the trash (they stay in [`Board::deleted`] so the deletion
    /// syncs). Synced: the latest wins.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trash_emptied: i64,
    /// Tag presets the person made or changed, by [`tag_key`] of their name (see
    /// [`Board::presets`]). Synced: the newest change wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tag_presets: BTreeMap<String, TagPreset>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes &T"
)]
fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// The board tasks go to when there is none yet (T-59: Filip's old tasks all belong
/// to hubba). Two devices making it at once agree, since boards are keyed by name.
pub const DEFAULT_BOARD: &str = "hubba";

/// Days a task stays in Done before it is archived, unless its board says otherwise.
pub const ARCHIVE_DAYS: u32 = 14;

/// Days a deleted task stays in the trash.
pub const TRASH_DAYS: i64 = 30;

/// Did deleted task `t` go to the trash with the board `key`, deleted at `at`? It has
/// the board's tag and was deleted then or later (sync may stamp it a little later).
fn went_with_board(t: &Task, key: &str, at: i64) -> bool {
    deleted_at(t) >= at && t.tags.iter().any(|x| tag_key(x) == key)
}

/// When a deleted task was deleted (unix seconds).
pub fn deleted_at(t: &Task) -> i64 {
    t.clocks
        .get("deleted")
        .map_or(t.updated_at, |c| c.at)
        .max(t.updated_at)
}

/// A task board. A removed one stays here (`removed`) so the removal syncs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BoardDef {
    /// As the person wrote it, e.g. "hubba".
    pub name: String,
    /// Unix seconds of the last change.
    pub at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// Deleted together with its tasks ([`Board::delete_board`]): when its tasks went to
    /// the trash. The board and those tasks are restored together
    /// ([`Board::restore_deleted_board`]). `None` for a board that is in use, and for
    /// one removed the old way (by renaming it, or by a hubba before 0.2.23), whose
    /// tasks moved to another board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<i64>,
    /// The board's own tags besides the ones on its tasks (T-143): picked when it was
    /// made (presets) or added in its settings, so they are offered before any task
    /// has them. See [`Board::board_tags`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Hidden from AI agents (T-144): the agent tools don't show it, its tasks or its
    /// tags. Only the person can change this, in the app.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// The start of its tasks' keys (T-158), e.g. "TFM" for "TFM-1", "TFM-2"…: every
    /// board numbers its own tasks. Chosen when the board is made; hubba's first board
    /// keeps "T". Empty in older data until [`Board::settle_keys`] picks one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// Days a task stays in Done before it is archived by itself (T-159). `None` =
    /// [`ARCHIVE_DAYS`], 0 = never. See [`Board::archive_days`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_days: Option<u32>,
}

impl BoardDef {
    pub(crate) fn new(name: String, at: i64) -> Self {
        Self {
            name,
            at,
            removed: false,
            trashed: None,
            tags: Vec::new(),
            private: false,
            prefix: String::new(),
            archive_days: None,
        }
    }
}

/// A ready-made set of tags to start a new board with (T-144), e.g. "Development".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TagPreset {
    pub name: String,
    pub tags: Vec<String>,
    /// Unix seconds of the last change (synced: the newest wins).
    pub at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// The presets hubba comes with. Changing or deleting one stores the person's version
/// in [`Board::tag_presets`] under the same key.
pub const BUILT_IN_PRESETS: [(&str, &[&str]); 2] = [
    (
        "Development",
        &["issue", "feature", "QOL", "perf", "UI", "docs"],
    ),
    ("Everyday", &["home", "idea", "errands", "someday"]),
];

/// A board in the trash ([`Board::deleted_boards`]): deleted with its tasks.
#[derive(Debug)]
pub struct DeletedBoard<'a> {
    pub name: &'a str,
    /// When it was deleted (unix seconds).
    pub at: i64,
    /// Its tasks, which come back with it.
    pub tasks: Vec<&'a Task>,
}

/// A colour picked for a tag. `color: None` means "back to automatic" (kept so the
/// reset reaches other devices).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TagColor {
    pub color: Option<u32>,
    /// Unix seconds of the choice.
    pub at: i64,
}

/// The tag colours people can pick from, as `(name, 0xRRGGBB)`.
pub const TAG_COLORS: [(&str, u32); 8] = [
    ("red", 0xe5484d),
    ("orange", 0xf08c3a),
    ("yellow", 0xd9b72b),
    ("green", 0x3fb27f),
    ("teal", 0x2bb3b3),
    ("blue", 0x3e9bff),
    ("purple", 0xa371f7),
    ("pink", 0xe05fa6),
];

pub const RED: u32 = TAG_COLORS[0].1;
pub const BLUE: u32 = TAG_COLORS[5].1;

/// How tags are compared: "Issue", "#issue" and "issue" are the same tag.
pub fn tag_key(tag: &str) -> String {
    tag_name(tag).to_lowercase()
}

/// A tag without spaces around it and without its "#".
fn tag_name(tag: &str) -> &str {
    tag.trim().trim_start_matches('#')
}

/// Whether two names are the same tag ([`tag_key`]). Asked for every task in every frame, so
/// names in plain letters are compared where they are.
pub fn same_tag(a: &str, b: &str) -> bool {
    let (x, y) = (tag_name(a), tag_name(b));
    if x.is_ascii() && y.is_ascii() {
        x.eq_ignore_ascii_case(y)
    } else {
        x.to_lowercase() == y.to_lowercase()
    }
}

/// What kind of work a task is, from its tags. An issue has a red edge on its card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Issue,
    Feature,
}

impl Kind {
    /// The tag that marks this kind (its colour is the card's edge colour).
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Issue => "issue",
            Kind::Feature => "feature",
        }
    }
}

/// Parse a colour: a name from [`TAG_COLORS`] or "#rrggbb". `Ok(None)` = "auto".
pub fn parse_color(s: &str) -> Result<Option<u32>, String> {
    let s = s.trim().to_lowercase();
    if matches!(s.as_str(), "auto" | "automatic" | "default" | "") {
        return Ok(None);
    }
    if let Some((_, c)) = TAG_COLORS.iter().find(|(n, _)| *n == s) {
        return Ok(Some(*c));
    }
    let hex = s.trim_start_matches('#');
    if hex.len() == 6 {
        if let Ok(c) = u32::from_str_radix(hex, 16) {
            return Ok(Some(c));
        }
    }
    let names: Vec<&str> = TAG_COLORS.iter().map(|(n, _)| *n).collect();
    Err(format!(
        "unknown colour `{s}`: use {}, \"#rrggbb\" or \"auto\"",
        names.join(", ")
    ))
}

/// "#e5484d", or the colour's name if it is one of [`TAG_COLORS`].
pub fn color_name(c: u32) -> String {
    TAG_COLORS
        .iter()
        .find(|(_, x)| *x == c)
        .map_or_else(|| format!("#{c:06x}"), |(n, _)| (*n).to_owned())
}

/// What [`Board::rename_tag`] did.
#[derive(Debug, PartialEq)]
pub struct RenamedTag {
    /// The new name as stored.
    pub name: String,
    /// Tasks that had the old tag.
    pub tasks: usize,
    /// Joined with a tag that already existed.
    pub merged: bool,
}

/// A tag or board name as the person typed it, without spaces around it or a "#".
fn clean_tag(s: &str) -> String {
    s.trim().trim_start_matches('#').trim().to_owned()
}

/// One tag on the board, for the tag list and agents.
#[derive(Clone, Debug, PartialEq)]
pub struct TagInfo {
    /// As first written on a task.
    pub name: String,
    /// Tasks that have it.
    pub count: usize,
    pub color: u32,
    /// Picked by the person (not automatic).
    pub custom: bool,
}

/// One side of a [`Conflict`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Version {
    pub value: Value,
    /// Unix seconds.
    pub at: i64,
    /// Device name.
    pub name: String,
}

/// A field changed on two devices without either seeing the other's change.
/// The newest change is applied; this keeps both so a person (or agent) can choose.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Conflict {
    /// The same on every device that finds this conflict.
    pub id: String,
    /// The task's `uid`.
    pub task: String,
    /// "title", "description", "status", "priority", "tags" or "deleted".
    pub field: String,
    /// `[applied, other]`. For "deleted": `[edited, deleted]` and the task is kept.
    pub versions: [Version; 2],
    #[serde(default)]
    pub resolved: bool,
    /// When it was settled (unix seconds), on which device and how, e.g. "Kept both:
    /// the other version is now T-92". Missing for conflicts settled before 0.2.17, and
    /// for ones that ended because the task was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
}

/// How a conflict was settled (see [`Conflict::outcome`]).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Outcome {
    pub at: i64,
    /// Device name.
    pub name: String,
    pub how: String,
}

impl Board {
    pub fn create(&mut self, title: &str) -> &mut Task {
        self.next_id = self.next_id.max(self.max_id()) + 1;
        let now = now_unix();
        self.tasks.push(Task {
            id: self.next_id,
            title: title.trim().to_owned(),
            description: String::new(),
            status: Status::Todo,
            priority: Priority::Medium,
            tags: Vec::new(),
            notes: Vec::new(),
            pictures: Vec::new(),
            created_at: now,
            updated_at: now,
            uid: String::new(),
            clocks: Clocks::default(),
            key: String::new(),
            was: Vec::new(),
            archived: None,
            taken_back: BTreeSet::new(),
        });
        self.tasks.last_mut().expect("just pushed")
    }

    pub fn get(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// Add a note the person wrote to task `id` (T-92). A task deleted while the note
    /// was being written gets it in the trash, so it is back if the task is restored.
    /// Blank text adds nothing. Returns the note, if one was added.
    pub fn add_my_note(&mut self, id: u64, text: &str, at: i64) -> Option<Note> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let t = self
            .tasks
            .iter_mut()
            .chain(self.deleted.iter_mut())
            .find(|t| t.id == id)?;
        let mut note = Note {
            at: t.next_note_at(at),
            author: "me".into(),
            text: text.to_owned(),
            from_device: None,
        };
        // Taken back and added again within the same second: it must be another note.
        while t.taken_back.contains(&crate::sync::note_hash(&note)) {
            note.at += 1;
        }
        t.notes.push(note.clone());
        t.touch();
        Some(note)
    }

    /// "Undo" right after [`Board::add_my_note`]: the note goes, on every device.
    /// Returns whether the task (not in the trash) had it.
    pub fn take_back_note(&mut self, id: u64, note: &Note) -> bool {
        let Some(t) = self.get_mut(id) else {
            return false;
        };
        let hash = crate::sync::note_hash(note);
        let had = t.notes.len();
        t.notes.retain(|n| crate::sync::note_hash(n) != hash);
        if t.notes.len() == had {
            return false;
        }
        t.taken_back.insert(hash);
        t.touch();
        true
    }

    /// Highest number used by any task, deleted ones included (numbers aren't reused).
    pub fn max_id(&self) -> u64 {
        self.tasks
            .iter()
            .chain(&self.deleted)
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// Delete a task. It moves to [`Board::deleted`] so other devices learn about it.
    pub fn remove(&mut self, id: u64) -> Option<Task> {
        let i = self.tasks.iter().position(|t| t.id == id)?;
        let mut t = self.tasks.remove(i);
        t.touch();
        self.deleted.push(t.clone());
        Some(t)
    }

    /// What is older than this is no longer in the trash: [`TRASH_DAYS`] days ago, or
    /// when the trash was last emptied.
    fn trash_since(&self, now: i64) -> i64 {
        (now - TRASH_DAYS * 86_400).max(self.trash_emptied)
    }

    /// Deleted tasks that can still be restored one by one, newest first: deleted in
    /// the last [`TRASH_DAYS`] days and after the trash was last emptied. Tasks deleted
    /// together with their board are not in here: they come back with the board
    /// ([`Board::deleted_boards`]).
    pub fn trash(&self, now: i64) -> Vec<&Task> {
        let since = self.trash_since(now);
        let boards = self.deleted_board_keys(now);
        let mut list: Vec<&Task> = self
            .deleted
            .iter()
            .filter(|t| deleted_at(t) > since)
            .filter(|t| !boards.iter().any(|(k, at)| went_with_board(t, k, *at)))
            .collect();
        list.sort_by_key(|t| std::cmp::Reverse((deleted_at(t), t.id)));
        list
    }

    /// Boards deleted with their tasks that can still be restored, newest first.
    pub fn deleted_boards(&self, now: i64) -> Vec<DeletedBoard<'_>> {
        let since = self.trash_since(now);
        let mut list: Vec<DeletedBoard<'_>> = self
            .boards
            .iter()
            .filter_map(|(key, b)| {
                let at = b.trashed.filter(|&at| b.removed && at > since)?;
                let mut tasks: Vec<&Task> = self
                    .deleted
                    .iter()
                    .filter(|t| went_with_board(t, key, at))
                    .collect();
                tasks.sort_by_key(|t| t.id);
                Some(DeletedBoard {
                    name: &b.name,
                    at,
                    tasks,
                })
            })
            .collect();
        list.sort_by_key(|b| std::cmp::Reverse(b.at));
        list
    }

    /// [`Board::deleted_boards`] as (key, when deleted), for filtering.
    fn deleted_board_keys(&self, now: i64) -> Vec<(&str, i64)> {
        let since = self.trash_since(now);
        self.boards
            .iter()
            .filter_map(|(k, b)| {
                let at = b.trashed.filter(|&at| b.removed && at > since)?;
                Some((k.as_str(), at))
            })
            .collect()
    }

    /// Everything in the trash: loose tasks plus the tasks of deleted boards.
    pub fn trash_len(&self, now: i64) -> usize {
        self.trash(now).len()
            + self
                .deleted_boards(now)
                .iter()
                .map(|b| b.tasks.len())
                .sum::<usize>()
    }

    /// Bring a deleted task back, as it was. `None` if it isn't in the trash (a task
    /// deleted with its board comes back only with the board).
    pub fn restore(&mut self, id: u64) -> Option<&Task> {
        let now = now_unix();
        let uid = self
            .trash(now)
            .into_iter()
            .find(|t| t.id == id)?
            .uid
            .clone();
        let i = self
            .deleted
            .iter()
            .position(|t| t.id == id && t.uid == uid)?;
        let mut t = self.deleted.remove(i);
        t.touch();
        self.tasks.push(t);
        self.tasks.last()
    }

    /// The board a deleted task went to the trash with, if it did.
    pub fn deleted_with_board(&self, t: &Task) -> Option<&str> {
        self.deleted_board_keys(now_unix())
            .into_iter()
            .find(|(k, at)| went_with_board(t, k, *at))
            .and_then(|(k, _)| self.boards.get(k))
            .map(|b| b.name.as_str())
    }

    /// Empty the trash. Returns how many tasks it held.
    pub fn empty_trash(&mut self) -> usize {
        let now = now_unix();
        let n = self.trash_len(now);
        self.trash_emptied = now;
        n
    }

    /// Delete a board and every task on it (T-142): they all go to the trash, and
    /// [`Board::restore_deleted_board`] brings them back together for [`TRASH_DAYS`]
    /// days. A task that is also on another board stays there. The last board can't be
    /// deleted (one board is always open). Returns how many tasks went to the trash.
    pub fn delete_board(&mut self, name: &str) -> Result<usize, String> {
        let key = tag_key(name);
        if self.find_board(&key).is_none() {
            return Err(format!("no board called “{}”", name.trim()));
        }
        if self.board_list().len() < 2 {
            return Err("the last board can't be deleted (make another one first)".into());
        }
        let now = now_unix();
        let at = self.next_board_at(&key);
        // A task goes when this board is its only board.
        let gone: Vec<usize> = (0..self.tasks.len())
            .filter(|&i| {
                let t = &self.tasks[i];
                let mut boards = t.tags.iter().filter(|x| self.is_board(x));
                boards.clone().any(|x| tag_key(x) == key) && boards.all(|x| tag_key(x) == key)
            })
            .collect();
        for &i in gone.iter().rev() {
            let mut t = self.tasks.remove(i);
            t.updated_at = now;
            self.deleted.push(t);
        }
        let b = self.boards.get_mut(&key).expect("found above");
        b.removed = true;
        b.at = at;
        // Its tasks were deleted at `now` (or later, once sync stamps them).
        b.trashed = Some(now);
        Ok(gone.len())
    }

    /// Undo [`Board::delete_board`]: the board and the tasks that went with it come
    /// back. Returns the board's name and how many tasks came back.
    pub fn restore_deleted_board(&mut self, name: &str) -> Result<(String, usize), String> {
        let now = now_unix();
        let key = tag_key(name);
        let Some(at) = self
            .deleted_board_keys(now)
            .into_iter()
            .find(|(k, _)| *k == key)
            .map(|(_, at)| at)
        else {
            return Err(format!("there is no board “{}” in the trash", name.trim()));
        };
        let mut n = 0;
        let mut i = 0;
        while i < self.deleted.len() {
            if went_with_board(&self.deleted[i], &key, at) {
                let mut t = self.deleted.remove(i);
                t.touch();
                self.tasks.push(t);
                n += 1;
            } else {
                i += 1;
            }
        }
        let at = self.next_board_at(&key);
        let b = self.boards.get_mut(&key).expect("in deleted_board_keys");
        b.removed = false;
        b.trashed = None;
        b.at = at;
        Ok((b.name.clone(), n))
    }

    pub fn by_uid(&self, uid: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| !uid.is_empty() && t.uid == uid)
    }

    /// Conflicts still waiting for a choice, for one task (by uid) or all.
    pub fn open_conflicts<'a>(
        &'a self,
        uid: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Conflict> {
        self.conflicts
            .iter()
            .filter(move |c| !c.resolved && uid.is_none_or(|u| c.task == u))
    }

    pub fn has_conflict(&self, t: &Task) -> bool {
        !t.uid.is_empty() && self.open_conflicts(Some(&t.uid)).next().is_some()
    }

    /// The tasks on `board` that have been Done for at least `days` days (0 = all of
    /// them) and aren't archived yet, by inside number.
    pub fn done_for(&self, board: &str, days: u32, now: i64) -> Vec<u64> {
        let key = tag_key(board);
        let until = now - i64::from(days) * 86_400;
        self.tasks
            .iter()
            .filter(|t| {
                t.status == Status::Done
                    && !t.is_archived()
                    && (days == 0 || t.in_done_since() <= until)
                    && self.on_board(t, &key)
            })
            .map(|t| t.id)
            .collect()
    }

    /// The tasks to archive now, on every board that archives by itself.
    pub fn to_archive(&self, now: i64) -> Vec<u64> {
        self.boards
            .values()
            .filter(|b| !b.removed)
            .map(|b| (b, b.archive_days.unwrap_or(ARCHIVE_DAYS)))
            .filter(|(_, days)| *days > 0)
            .flat_map(|(b, days)| self.done_for(&b.name, days, now))
            .collect()
    }

    /// Put these tasks in the archive, or take them back out.
    pub fn set_archived(&mut self, ids: &[u64], on: bool) {
        for t in self.tasks.iter_mut().filter(|t| ids.contains(&t.id)) {
            t.set_archived(on);
        }
    }

    /// Days a task stays in Done on `board` before it is archived by itself; 0 = never.
    pub fn archive_days(&self, board: &str) -> u32 {
        self.find_board(board)
            .and_then(|b| b.archive_days)
            .unwrap_or(ARCHIVE_DAYS)
    }

    /// Change [`Board::archive_days`]. Returns false if there is no such board.
    pub fn set_archive_days(&mut self, board: &str, days: u32) -> bool {
        let key = tag_key(board);
        let at = self.next_board_at(&key);
        match self.boards.get_mut(&key) {
            Some(b) if !b.removed => {
                b.archive_days = Some(days);
                b.at = at;
                true
            }
            _ => false,
        }
    }

    /// The archived tasks on `board`, whatever their column, the latest first
    /// ([`Task::archive_time`]).
    pub fn archive(&self, board: &str) -> Vec<&Task> {
        let key = tag_key(board);
        let mut v: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|t| t.is_archived() && self.on_board(t, &key))
            .collect();
        v.sort_by_key(|t| std::cmp::Reverse((t.archive_time(), t.id)));
        v
    }

    /// Whether there is any task on `board` (None = on any board), archived ones included.
    pub fn has_tasks(&self, board: Option<&str>) -> bool {
        let Some(board) = board else {
            return !self.tasks.is_empty();
        };
        let key = tag_key(board);
        self.tasks.iter().any(|t| self.on_board(t, &key))
    }

    /// How many tasks `board` has on its columns, and in its archive.
    pub fn board_counts(&self, board: &str) -> (usize, usize) {
        let key = tag_key(board);
        let on = self.tasks.iter().filter(|t| self.on_board(t, &key));
        on.fold((0, 0), |(shown, archived), t| {
            if t.is_archived() {
                (shown, archived + 1)
            } else {
                (shown + 1, archived)
            }
        })
    }

    /// How many tasks in this column of `board` lack a tag in `filter`, so aren't shown.
    pub fn hidden_by(&self, board: &str, status: Status, filter: &[String]) -> usize {
        let key = tag_key(board);
        let hidden = |t: &&Task| t.status == status && !t.is_archived() && !t.has_tags(filter);
        let on = |t: &&Task| self.on_board(t, &key);
        self.tasks.iter().filter(hidden).filter(on).count()
    }

    /// Tasks in one column, in the given order, that have every tag in `filter`.
    /// Archived tasks are in no column.
    pub fn column(&self, status: Status, sort: Sort, filter: &[String]) -> Vec<&Task> {
        let mut v: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|t| t.status == status && !t.is_archived() && t.has_tags(filter))
            .collect();
        let recent = |a: &&Task, b: &&Task| b.updated_at.cmp(&a.updated_at);
        match sort {
            // Issues (bugs) always come first, whatever their priority (T-55).
            Sort::Priority => v.sort_by_cached_key(|t| {
                let issue = t.kind() == Some(Kind::Issue);
                Reverse((issue, t.priority, t.updated_at))
            }),
            Sort::Recent => v.sort_by(recent),
            Sort::Oldest => v.sort_by_key(|t| (t.created_at, t.id)),
            Sort::Finished => v.sort_by(|a, b| {
                b.status_changed_at()
                    .cmp(&a.status_changed_at())
                    .then(recent(a, b))
            }),
        }
        v
    }

    /// The tag's colour: the one picked for it, else red for "issue"/"bug", blue for
    /// "feature", else a fixed colour chosen from the tag's name.
    pub fn tag_color(&self, tag: &str) -> u32 {
        let key = tag_key(tag);
        if let Some(c) = self.tag_colors.get(&key).and_then(|c| c.color) {
            return c;
        }
        match key.as_str() {
            "issue" | "bug" => RED,
            "feature" => BLUE,
            _ => {
                // Red and blue are left out so issue and feature stand out.
                let auto = [1, 2, 3, 4, 6, 7];
                let h = hubba_core::sync::hash64(key.as_bytes());
                TAG_COLORS[auto[(h % auto.len() as u64) as usize]].1
            }
        }
    }

    /// Pick a colour for a tag (`None` = automatic again).
    pub fn set_tag_color(&mut self, tag: &str, color: Option<u32>) {
        let key = tag_key(tag);
        if key.is_empty() {
            return;
        }
        // Stay newer than an earlier choice even if the clock went back.
        let at = self
            .tag_colors
            .get(&key)
            .map_or(now_unix(), |c| now_unix().max(c.at + 1));
        self.tag_colors.insert(key, TagColor { color, at });
    }

    /// Remove a tag from every task (and forget its colour). Returns how many tasks had it.
    pub fn delete_tag(&mut self, tag: &str) -> usize {
        let key = tag_key(tag);
        let mut n = 0;
        for t in &mut self.tasks {
            let before = t.tags.len();
            t.tags.retain(|x| tag_key(x) != key);
            if t.tags.len() != before {
                t.touch();
                n += 1;
            }
        }
        if self.tag_colors.contains_key(&key) {
            self.set_tag_color(tag, None);
        }
        self.retag_board_lists(&key, None);
        n
    }

    /// Take tag `key` out of every board's own tag list, or rename it there to `new`.
    fn retag_board_lists(&mut self, key: &str, new: Option<&str>) {
        let keys: Vec<String> = self
            .boards
            .iter()
            .filter(|(_, b)| b.tags.iter().any(|x| tag_key(x) == key))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            let at = self.next_board_at(&k);
            let b = self.boards.get_mut(&k).expect("listed above");
            b.tags.retain(|x| tag_key(x) != key);
            if let Some(n) = new {
                if !b.tags.iter().any(|x| tag_key(x) == tag_key(n)) {
                    b.tags.push(n.to_owned());
                }
            }
            b.at = at;
        }
    }

    /// The boards, sorted by name.
    pub fn board_list(&self) -> Vec<&BoardDef> {
        let mut v: Vec<&BoardDef> = self.boards.values().filter(|b| !b.removed).collect();
        v.sort_by_key(|b| b.name.to_lowercase());
        v
    }

    /// The board called `name` (any case), if there is one.
    pub fn find_board(&self, name: &str) -> Option<&BoardDef> {
        self.boards.get(&tag_key(name)).filter(|b| !b.removed)
    }

    /// Add a board. Its name is also the tag its tasks get. Returns the name as stored.
    pub fn create_board(&mut self, name: &str) -> Result<String, String> {
        let name = clean_tag(name);
        let key = tag_key(&name);
        if key.is_empty() {
            return Err("a board needs a name".into());
        }
        if self.find_board(&name).is_some() {
            return Err(format!("there is already a board called “{name}”"));
        }
        let at = self.next_board_at(&key);
        self.boards
            .insert(key.clone(), BoardDef::new(name.clone(), at));
        // Its own task keys (T-158). Picked here so they are the same on every device.
        let prefix = self.pick_prefix(&key);
        if let Some(d) = self.boards.get_mut(&key) {
            d.prefix = prefix;
        }
        Ok(name)
    }

    /// Rename a board, and the tag on all its tasks with it.
    pub fn rename_board(&mut self, old: &str, new: &str) -> Result<String, String> {
        let from = self
            .find_board(old)
            .ok_or_else(|| format!("no board called “{old}”"))?
            .name
            .clone();
        let new = clean_tag(new);
        if tag_key(&new).is_empty() {
            return Err("a board needs a name".into());
        }
        if tag_key(&new) != tag_key(&from) && self.find_board(&new).is_some() {
            return Err(format!("there is already a board called “{new}”"));
        }
        Ok(self.rename_tag(&from, &new)?.name)
    }

    /// Would renaming `old` to `new` join it with another tag that already exists
    /// (on a task or as a board)? Then the UI asks first.
    pub fn rename_merges(&self, old: &str, new: &str) -> bool {
        let (fk, nk) = (tag_key(old), tag_key(new));
        fk != nk
            && !nk.is_empty()
            && (self.find_board(&nk).is_some()
                || self
                    .tasks
                    .iter()
                    .any(|t| t.tags.iter().any(|x| tag_key(x) == nk)))
    }

    /// Rename a tag on every task (e.g. "hubba" → "Hubba"). The tag keeps its colour,
    /// and a board with that name is renamed with it. Renaming onto a tag that
    /// already exists joins the two: their tasks all get `new` (see
    /// [`Board::rename_merges`]). Synced like any other change to a task's tags.
    pub fn rename_tag(&mut self, old: &str, new: &str) -> Result<RenamedTag, String> {
        let new = clean_tag(new);
        let (fk, nk) = (tag_key(old), tag_key(&new));
        if nk.is_empty() {
            return Err("a tag needs a name".into());
        }
        // Each task is on one board.
        let elsewhere = |t: &Task| {
            t.tags.iter().any(|x| tag_key(x) == fk)
                && t.tags.iter().any(|x| tag_key(x) != nk && self.is_board(x))
        };
        if fk != nk && self.is_board(&nk) && self.tasks.iter().any(elsewhere) {
            return Err(format!(
                "“{new}” is a board, and tasks with “{}” are on another one: move them there instead",
                old.trim()
            ));
        }
        let old_def = self.find_board(&fk).cloned();
        let old_board = old_def.is_some();
        let in_lists = self
            .boards
            .values()
            .any(|b| b.tags.iter().any(|x| tag_key(x) == fk));
        if !old_board
            && !in_lists
            && !self
                .tasks
                .iter()
                .any(|t| t.tags.iter().any(|x| tag_key(x) == fk))
        {
            return Err(format!("no tag called “{}”", old.trim()));
        }
        let merged = self.rename_merges(&fk, &nk);
        let mut n = 0;
        for t in &mut self.tasks {
            let had_old = t.tags.iter().any(|x| tag_key(x) == fk);
            let differs = t
                .tags
                .iter()
                .any(|x| (tag_key(x) == fk || tag_key(x) == nk) && *x != new);
            if !differs {
                n += usize::from(had_old);
                continue;
            }
            // Keep the tag where it was in the list; drop a second copy.
            let mut seen = false;
            t.tags.retain_mut(|x| {
                if tag_key(x) != fk && tag_key(x) != nk {
                    return true;
                }
                if seen {
                    return false;
                }
                seen = true;
                x.clone_from(&new);
                true
            });
            t.touch();
            n += usize::from(had_old);
        }
        if fk != nk || !old_board {
            self.retag_board_lists(&fk, Some(&new));
        }
        if fk != nk {
            let old_color = self.tag_colors.get(&fk).and_then(|c| c.color);
            let new_color = self.tag_colors.get(&nk).and_then(|c| c.color);
            if new_color.is_none() && old_color.is_some() {
                self.set_tag_color(&new, old_color);
            }
            if self.tag_colors.contains_key(&fk) {
                self.set_tag_color(&fk, None);
            }
            if old_board {
                self.remove_board(&fk);
            }
        }
        let target = self.find_board(&nk).cloned();
        if old_board || target.as_ref().is_some_and(|b| b.name != new) {
            let at = self.next_board_at(&nk);
            // The board keeps its settings; joined with another board, it takes that
            // one's and adds its own tags.
            let mut d = BoardDef::new(new.clone(), at);
            if let Some(t) = &target {
                d.tags.clone_from(&t.tags);
                d.private = t.private;
                d.archive_days = t.archive_days;
                d.prefix.clone_from(&t.prefix);
            }
            if let Some(o) = &old_def {
                for tag in &o.tags {
                    if !d.tags.iter().any(|x| tag_key(x) == tag_key(tag)) {
                        d.tags.push(tag.clone());
                    }
                }
                if target.is_none() {
                    d.private = o.private;
                    d.archive_days = o.archive_days;
                    // Renamed, not joined: its tasks keep their keys.
                    d.prefix.clone_from(&o.prefix);
                }
            }
            self.boards.insert(nk, d);
        }
        Ok(RenamedTag {
            name: new,
            tasks: n,
            merged,
        })
    }

    /// Remove a board. Its tasks (and their tags) stay, so nothing is lost.
    pub fn remove_board(&mut self, name: &str) -> bool {
        let key = tag_key(name);
        let at = self.next_board_at(&key);
        match self.boards.get_mut(&key) {
            Some(b) if !b.removed => {
                b.removed = true;
                b.at = at;
                true
            }
            _ => false,
        }
    }

    /// A time newer than the board's last change, even if the clock went back.
    /// Undo [`Board::remove_board`].
    pub fn restore_board(&mut self, name: &str) -> bool {
        let key = tag_key(name);
        let at = self.next_board_at(&key);
        match self.boards.get_mut(&key) {
            Some(b) if b.removed => {
                b.removed = false;
                b.trashed = None;
                b.at = at;
                true
            }
            _ => false,
        }
    }

    /// Undo [`Board::delete_tag`]: put `tag` back on these tasks and its colour back.
    pub fn restore_tag(&mut self, tag: &str, tasks: &[u64], color: Option<u32>) {
        for t in self.tasks.iter_mut().filter(|t| tasks.contains(&t.id)) {
            if !t.tags.iter().any(|x| tag_key(x) == tag_key(tag)) {
                t.tags.push(tag.to_owned());
                t.touch();
            }
        }
        if color.is_some() {
            self.set_tag_color(tag, color);
        }
    }

    /// Is `tag` the name of a board?
    pub fn is_board(&self, tag: &str) -> bool {
        self.find_board(tag).is_some()
    }

    /// The board tags a task has (normally exactly one).
    pub fn boards_of<'a>(&'a self, t: &'a Task) -> impl Iterator<Item = &'a String> + 'a {
        t.tags.iter().filter(|x| self.is_board(x))
    }

    /// A task's tags as the person reads them next to `other`, another version of them
    /// (T-184). The board's tag is left out, unless only one of them has it: then the
    /// task was moved, and that must be seen.
    pub fn tags_text(&self, tags: &[String], other: &[String]) -> String {
        let same = |x: &String| other.iter().any(|o| tag_key(o) == tag_key(x));
        tags.iter()
            .filter(|x| !(self.is_board(x) && same(x)))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// T-59: a task's board tag is locked to its board. Turns the tags a person or agent
    /// asked for (`new`) into the tags the task gets, given what it had (`old`):
    /// - a new board tag moves the task: its other board tags go;
    /// - taking away its last board tag is not possible (it keeps its board), so the
    ///   task never drops off every board.
    pub fn board_locked_tags(&self, old: &[String], new: Vec<String>) -> Vec<String> {
        let had = |x: &String| old.iter().any(|o| tag_key(o) == tag_key(x));
        let mut out = new;
        if out.iter().any(|x| self.is_board(x) && !had(x)) {
            out.retain(|x| !(self.is_board(x) && had(x)));
        } else if !out.iter().any(|x| self.is_board(x)) {
            out.extend(old.iter().filter(|x| self.is_board(x)).cloned());
        }
        out
    }

    /// Move task `id` to `board` (T-184): the board's tag takes the place of its old one,
    /// its other tags, notes and pictures stay, and it gets a new key on that board.
    /// Returns the key.
    pub fn move_to_board(&mut self, id: u64, board: &str) -> Result<String, String> {
        let home = self
            .find_board(board)
            .ok_or_else(|| format!("no board called “{}”", board.trim()))?
            .name
            .clone();
        let t = self.get(id).ok_or("the task is gone")?;
        if self.boards_of(t).map(|x| tag_key(x)).eq([tag_key(&home)]) {
            return Err(format!("{} is on the board “{home}” already", t.key()));
        }
        let mut tags = t.tags.clone();
        let at = tags.iter().position(|x| self.is_board(x)).unwrap_or(0);
        tags.retain(|x| !self.is_board(x));
        tags.insert(at.min(tags.len()), home);
        let t = self.get_mut(id).expect("found above");
        t.tags = tags;
        t.touch();
        self.give_key(id);
        Ok(self.get(id).map_or_default(Task::key))
    }

    /// Undo [`Board::move_to_board`]: back to `board`, with the key it had there (still
    /// its own: numbers are never given to another task).
    pub fn undo_move_to_board(&mut self, id: u64, board: &str, key: &str) -> Result<(), String> {
        self.move_to_board(id, board)?;
        let mut others = self.tasks.iter().chain(&self.deleted);
        if others.any(|t| t.id != id && t.has_key(key)) {
            return Ok(());
        }
        let t = self.get_mut(id).expect("just moved");
        // The number it was just given is dropped: nobody has seen it.
        key.clone_into(&mut t.key);
        t.was.retain(|w| w != key);
        Ok(())
    }

    /// T-59: every task is on a board (there is no "all tasks" view). Gives each task
    /// without a board tag its board back, so nothing ever goes missing: old tasks, tasks
    /// of a removed board, tasks from an older version on another device. That is the
    /// board it was on under an earlier name ([`Board::renamed_home`]), else the first
    /// board: the same one on every device, whatever is open there, or two devices doing
    /// this at once would ask the person which one is right. With tasks but no boards,
    /// board [`DEFAULT_BOARD`] is made.
    /// Only ever takes away the board's old name; safe to run any number of times.
    /// Returns how many tasks got a board.
    pub fn home_tasks(&mut self) -> usize {
        let lost: Vec<usize> = (0..self.tasks.len())
            .filter(|&i| self.boards_of(&self.tasks[i]).next().is_none())
            .collect();
        for &i in &lost {
            // No touch(): the task itself didn't change, and sync stamps the new tag.
            if let Some((home, old_name)) = self.renamed_home(&self.tasks[i]) {
                match old_name {
                    Some(at) => self.tasks[i].tags[at] = home,
                    None => self.tasks[i].tags.push(home),
                }
                continue;
            }
            let home = match self.board_list().first() {
                Some(b) => b.name.clone(),
                None => match self.create_board(DEFAULT_BOARD) {
                    Ok(n) => n,
                    Err(_) => return 0,
                },
            };
            self.tasks[i].tags.push(home);
        }
        lost.len()
    }

    /// The board task `t` belongs to although none of its tags says so (T-184): its board
    /// was renamed on one device while the task was made or changed on another. A board
    /// keeps its key prefix when it is renamed, so that finds it: the prefix of the old
    /// board one of its tags names (with that tag's place), else the one in its key.
    fn renamed_home(&self, t: &Task) -> Option<(String, Option<usize>)> {
        let named = |prefix: &str| self.board_by_prefix(prefix).map(|d| d.name.clone());
        let by_tag = t.tags.iter().enumerate().find_map(|(i, x)| {
            let old = self.boards.get(&tag_key(x))?;
            Some((named(&old.prefix)?, Some(i)))
        });
        by_tag.or_else(|| {
            let (prefix, _) = t.key.rsplit_once('-')?;
            Some((named(prefix)?, None))
        })
    }

    /// Is task `t` on the board `key` ([`tag_key`] of its name)?
    pub fn on_board(&self, t: &Task, key: &str) -> bool {
        t.tags.iter().any(|x| same_tag(x, key)) && self.boards.contains_key(key)
    }

    /// A board's tags (T-143), most used first: the tags on its tasks (Done included,
    /// board names left out) and then the ones it has without tasks yet
    /// ([`BoardDef::tags`]). Ties go by name.
    pub fn board_tags(&self, board: &str) -> Vec<TagInfo> {
        let key = tag_key(board);
        let mut v: Vec<TagInfo> = Vec::new();
        let info = |b: &Board, tag: &String, count| TagInfo {
            name: tag.clone(),
            count,
            color: b.tag_color(tag),
            custom: b
                .tag_colors
                .get(&tag_key(tag))
                .is_some_and(|c| c.color.is_some()),
        };
        for t in self.tasks.iter().filter(|t| self.on_board(t, &key)) {
            for tag in t.tags.iter().filter(|x| !self.is_board(x)) {
                match v.iter_mut().find(|x| same_tag(&x.name, tag)) {
                    Some(x) => x.count += 1,
                    None => v.push(info(self, tag, 1)),
                }
            }
        }
        if let Some(b) = self.boards.get(&key) {
            for tag in &b.tags {
                if !self.is_board(tag) && !v.iter().any(|x| same_tag(&x.name, tag)) {
                    v.push(info(self, tag, 0));
                }
            }
        }
        v.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        v
    }

    /// Give board `board` the tag `tag` without putting it on a task (T-143). Adding
    /// one it has already changes nothing. Returns the tag as stored.
    pub fn add_board_tag(&mut self, board: &str, tag: &str) -> Result<String, String> {
        let tag = clean_tag(tag);
        if tag_key(&tag).is_empty() {
            return Err("a tag needs a name".into());
        }
        if self.is_board(&tag) {
            return Err(format!("“{tag}” is a board's name"));
        }
        let key = tag_key(board);
        if self.find_board(&key).is_none() {
            return Err(format!("no board called “{}”", board.trim()));
        }
        if let Some(have) = self
            .board_tags(&key)
            .into_iter()
            .find(|x| tag_key(&x.name) == tag_key(&tag))
        {
            return Ok(have.name);
        }
        let at = self.next_board_at(&key);
        let b = self.boards.get_mut(&key).expect("found above");
        b.tags.push(tag.clone());
        b.at = at;
        Ok(tag)
    }

    /// Take a tag off one board (T-143): off its tasks there and out of its list. Other
    /// boards keep theirs, and the colour stays (it belongs to the tag's name).
    /// Returns how many tasks had it.
    pub fn delete_board_tag(&mut self, board: &str, tag: &str) -> Result<usize, String> {
        let key = tag_key(board);
        let tk = tag_key(tag);
        if self.find_board(&key).is_none() {
            return Err(format!("no board called “{}”", board.trim()));
        }
        if self.is_board(&tk) {
            return Err(format!("“{}” is a board, not a tag", tag.trim()));
        }
        let mut n = 0;
        let on: Vec<usize> = (0..self.tasks.len())
            .filter(|&i| self.on_board(&self.tasks[i], &key))
            .collect();
        for i in on {
            let t = &mut self.tasks[i];
            let before = t.tags.len();
            t.tags.retain(|x| tag_key(x) != tk);
            if t.tags.len() != before {
                t.touch();
                n += 1;
            }
        }
        let at = self.next_board_at(&key);
        let b = self.boards.get_mut(&key).expect("found above");
        if b.tags.iter().any(|x| tag_key(x) == tk) {
            b.tags.retain(|x| tag_key(x) != tk);
            b.at = at;
        }
        Ok(n)
    }

    /// Rename a tag on one board (T-143): on its tasks there and in its list. Renaming
    /// onto a tag the board already has joins the two. The new name gets the old one's
    /// colour if it has none of its own.
    pub fn rename_board_tag(
        &mut self,
        board: &str,
        old: &str,
        new: &str,
    ) -> Result<RenamedTag, String> {
        let key = tag_key(board);
        let new = clean_tag(new);
        let (fk, nk) = (tag_key(old), tag_key(&new));
        if nk.is_empty() {
            return Err("a tag needs a name".into());
        }
        if self.find_board(&key).is_none() {
            return Err(format!("no board called “{}”", board.trim()));
        }
        if self.is_board(&fk) || self.is_board(&nk) {
            return Err("a board's name can't be renamed here (rename the board)".into());
        }
        let have = self.board_tags(&key);
        if !have.iter().any(|x| tag_key(&x.name) == fk) {
            return Err(format!("the board has no tag “{}”", old.trim()));
        }
        let merged = fk != nk && have.iter().any(|x| tag_key(&x.name) == nk);
        let mut n = 0;
        let on: Vec<usize> = (0..self.tasks.len())
            .filter(|&i| self.on_board(&self.tasks[i], &key))
            .collect();
        for i in on {
            let t = &mut self.tasks[i];
            let had_old = t.tags.iter().any(|x| tag_key(x) == fk);
            let differs = t
                .tags
                .iter()
                .any(|x| (tag_key(x) == fk || tag_key(x) == nk) && *x != new);
            n += usize::from(had_old);
            if !had_old || !differs {
                continue;
            }
            let mut seen = false;
            t.tags.retain_mut(|x| {
                if tag_key(x) != fk && tag_key(x) != nk {
                    return true;
                }
                if seen {
                    return false;
                }
                seen = true;
                x.clone_from(&new);
                true
            });
            t.touch();
        }
        let at = self.next_board_at(&key);
        let b = self.boards.get_mut(&key).expect("found above");
        if b.tags
            .iter()
            .any(|x| tag_key(x) == fk || (tag_key(x) == nk && *x != new))
        {
            b.tags.retain(|x| tag_key(x) != fk && tag_key(x) != nk);
            b.tags.push(new.clone());
            b.at = at;
        }
        if fk != nk {
            let old_color = self.tag_colors.get(&fk).and_then(|c| c.color);
            let new_color = self.tag_colors.get(&nk).and_then(|c| c.color);
            if new_color.is_none() && old_color.is_some() {
                self.set_tag_color(&new, old_color);
            }
        }
        Ok(RenamedTag {
            name: new,
            tasks: n,
            merged,
        })
    }

    /// [`tag_key`]s of the private boards (T-144), removed ones included (their tasks
    /// may be in the trash).
    pub fn private_keys(&self) -> Vec<String> {
        self.boards
            .iter()
            .filter(|(_, b)| b.private)
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// The board as an AI agent may see it (T-144): without private boards, their tasks
    /// (also in the trash) and those tasks' conflicts.
    pub fn without_private(&self) -> Board {
        let private = self.private_keys();
        if private.is_empty() {
            return self.clone();
        }
        let hidden = |t: &Task| t.tags.iter().any(|x| private.contains(&tag_key(x)));
        let uids: Vec<&str> = self
            .tasks
            .iter()
            .chain(&self.deleted)
            .filter(|t| hidden(t) && !t.uid.is_empty())
            .map(|t| t.uid.as_str())
            .collect();
        Board {
            next_id: self.next_id,
            tasks: self.tasks.iter().filter(|t| !hidden(t)).cloned().collect(),
            deleted: self
                .deleted
                .iter()
                .filter(|t| !hidden(t))
                .cloned()
                .collect(),
            conflicts: self
                .conflicts
                .iter()
                .filter(|c| !uids.contains(&c.task.as_str()))
                .cloned()
                .collect(),
            tag_colors: self.tag_colors.clone(),
            boards: self
                .boards
                .iter()
                .filter(|(_, b)| !b.private)
                .map(|(k, b)| (k.clone(), b.clone()))
                .collect(),
            trash_emptied: self.trash_emptied,
            tag_presets: self.tag_presets.clone(),
        }
    }

    /// Is task `t` on a private board (T-144)?
    pub fn is_private(&self, t: &Task) -> bool {
        t.tags
            .iter()
            .any(|x| self.boards.get(&tag_key(x)).is_some_and(|b| b.private))
    }

    /// Make board `key` private or not (T-144). Only the person does this, in the app.
    pub fn set_board_private(&mut self, key: &str, private: bool) -> bool {
        let key = tag_key(key);
        let at = self.next_board_at(&key);
        match self.boards.get_mut(&key) {
            Some(b) if !b.removed && b.private != private => {
                b.private = private;
                b.at = at;
                true
            }
            _ => false,
        }
    }

    /// Make a board that starts with these tags (T-144: from presets, another board, or
    /// picked one by one) and is private or not. Returns its name as stored.
    /// `prefix`: its tasks' keys (T-158), e.g. "WEB" for "WEB-1"; `None` = one made from
    /// its name. A prefix that isn't allowed or is taken makes no board.
    pub fn create_board_with(
        &mut self,
        name: &str,
        tags: &[String],
        private: bool,
        prefix: Option<&str>,
    ) -> Result<String, String> {
        if let Some(p) = prefix {
            let p = crate::keys::clean_prefix(p)?;
            if self.prefix_taken(&p, name) {
                return Err(format!(
                    "another board already uses the task key “{p}”: pick another one"
                ));
            }
        }
        let name = self.create_board(name)?;
        if let Some(p) = prefix {
            self.set_new_board_prefix(&name, p)?;
        }
        let key = tag_key(&name);
        let mut list: Vec<String> = Vec::new();
        for t in tags.iter().map(|t| clean_tag(t)) {
            let k = tag_key(&t);
            if !k.is_empty() && !self.is_board(&k) && !list.iter().any(|x| tag_key(x) == k) {
                list.push(t);
            }
        }
        let b = self.boards.get_mut(&key).expect("just made");
        b.tags = list;
        b.private = private;
        Ok(name)
    }

    /// The tag presets (T-144): hubba's own ones first (as the person changed them, and
    /// not the ones they deleted), then their own, by name.
    pub fn presets(&self) -> Vec<TagPreset> {
        let mut v: Vec<TagPreset> = BUILT_IN_PRESETS
            .iter()
            .map(|(name, tags)| {
                self.tag_presets
                    .get(&tag_key(name))
                    .cloned()
                    .unwrap_or_else(|| TagPreset {
                        name: (*name).to_owned(),
                        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
                        at: 0,
                        removed: false,
                    })
            })
            .collect();
        let mut own: Vec<&TagPreset> = self
            .tag_presets
            .iter()
            .filter(|(k, _)| !BUILT_IN_PRESETS.iter().any(|(n, _)| tag_key(n) == **k))
            .map(|(_, p)| p)
            .collect();
        own.sort_by_key(|p| p.name.to_lowercase());
        v.extend(own.into_iter().cloned());
        v.retain(|p| !p.removed);
        v
    }

    /// The preset called `name` (any case).
    pub fn find_preset(&self, name: &str) -> Option<TagPreset> {
        self.presets()
            .into_iter()
            .find(|p| tag_key(&p.name) == tag_key(name))
    }

    /// Make or change a preset. `old`: the preset being renamed, if it is. Returns the
    /// name as stored.
    pub fn save_preset(
        &mut self,
        old: Option<&str>,
        name: &str,
        tags: &[String],
    ) -> Result<String, String> {
        let name = clean_tag(name);
        let key = tag_key(&name);
        if key.is_empty() {
            return Err("a preset needs a name".into());
        }
        let renamed = old.is_some_and(|o| tag_key(o) != key);
        if (old.is_none() || renamed) && self.find_preset(&key).is_some() {
            return Err(format!("there is already a preset called “{name}”"));
        }
        if renamed {
            self.delete_preset(old.unwrap_or_default());
        }
        let mut list: Vec<String> = Vec::new();
        for t in tags.iter().map(|t| clean_tag(t)) {
            let k = tag_key(&t);
            if !k.is_empty() && !list.iter().any(|x| tag_key(x) == k) {
                list.push(t);
            }
        }
        let at = self.next_preset_at(&key);
        self.tag_presets.insert(
            key,
            TagPreset {
                name: name.clone(),
                tags: list,
                at,
                removed: false,
            },
        );
        Ok(name)
    }

    /// Delete a preset (kept as removed so it syncs). Boards made from it keep their tags.
    pub fn delete_preset(&mut self, name: &str) -> bool {
        let Some(p) = self.find_preset(name) else {
            return false;
        };
        let key = tag_key(&p.name);
        let at = self.next_preset_at(&key);
        self.tag_presets.insert(
            key,
            TagPreset {
                removed: true,
                at,
                ..p
            },
        );
        true
    }

    fn next_preset_at(&self, key: &str) -> i64 {
        self.tag_presets
            .get(key)
            .map_or(now_unix(), |p| now_unix().max(p.at + 1))
    }

    fn next_board_at(&self, key: &str) -> i64 {
        self.boards
            .get(key)
            .map_or(now_unix(), |b| now_unix().max(b.at + 1))
    }

    /// Every tag used on a task (deleted tasks not counted), most used first.
    pub fn tags(&self) -> Vec<TagInfo> {
        let mut v: Vec<TagInfo> = Vec::new();
        for tag in self.tasks.iter().flat_map(|t| &t.tags) {
            match v.iter_mut().find(|x| same_tag(&x.name, tag)) {
                Some(x) => x.count += 1,
                None => v.push(TagInfo {
                    name: tag.clone(),
                    count: 1,
                    color: self.tag_color(tag),
                    custom: self
                        .tag_colors
                        .get(&tag_key(tag))
                        .is_some_and(|c| c.color.is_some()),
                }),
            }
        }
        v.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
        v
    }
}

/// Split `"rust, ui  agent"` into `["rust", "ui", "agent"]`.
pub fn parse_tags(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s
        .split([',', ' '])
        .map(|t| t.trim().trim_start_matches('#').to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    v.dedup();
    v
}

/// What the two kinds of notes are for (T-232), also said where the person switches between
/// them.
pub const NOTES_HELP: &str = "A quick overview for you: short notes on what happened, with who \
     and when. You and your AI both write here.";
pub const AI_NOTES_HELP: &str = "The full context for your AI: goals, decisions and instructions \
     it needs to carry on with the work. You never have to read them, but you can.";

/// What the "?" in the task panel explains, as (heading, text). Also given to agents by
/// the `help` tool, so keep it short and true.
pub const TASK_HELP: [(&str, &str); 8] = [
    (
        "Description",
        "What needs to be done. Included when you copy the task for Claude. Web links and task \
         numbers can be clicked, here and in notes.",
    ),
    (
        "Steps",
        "The parts of a bigger task. You and your AI tick them off, and the card shows how far \
         it has come.",
    ),
    ("Notes", NOTES_HELP),
    ("AI notes", AI_NOTES_HELP),
    (
        "Tags",
        "Write #tag or !high in a new task's title to set it right away. Click a tag on the board to show only those tasks, Ctrl+click to add more, \
         right-click to change its colour. Tasks tagged issue or bug have a red edge.",
    ),
    (
        "Priority",
        "High comes first in each column (you can change a column's sort).",
    ),
    (
        "Pictures",
        "Paste a screenshot with Ctrl+V, or drop a picture file here. Click it to see it \
         full size.",
    ),
    (
        "Copy for Claude",
        "Copies a ready prompt for this task. Clicking the task number on a card does the same.",
    ),
];

/// "(This task has 2 pictures …)": tells Claude the pictures exist and how to see them.
fn pictures_line(t: &Task) -> Option<String> {
    let what = match t.images().count() {
        0 => return None,
        1 => "1 picture: see it".to_owned(),
        n => format!("{n} pictures: see them"),
    };
    Some(format!(
        "(This task has {what} with the hubba tool tasks_get_image.)"
    ))
}

/// The task's steps, as "- [x] Read the forecast", to work through and tick.
fn steps_list(t: &Task) -> Option<String> {
    t.steps_done()?;
    let mut s = String::from("Steps (tick each one with tasks_update_step when it is done):");
    for (i, x) in t.steps().enumerate() {
        let tick = if x.done { 'x' } else { ' ' };
        let _ = write!(s, "\n{}. [{tick}] {}", i + 1, x.text);
    }
    Some(s)
}

/// "(This task has 2 AI notes …)": tells Claude that there is more to read.
fn ai_notes_line(t: &Task) -> Option<String> {
    let what = match t.ai_notes().count() {
        0 => return None,
        1 => "1 AI note".to_owned(),
        n => format!("{n} AI notes"),
    };
    Some(format!(
        "(This task has {what} with context from earlier work: read it all with the hubba tool \
         tasks_get_task first.)"
    ))
}

/// How Claude keeps the board up to date while it works: the same loop as the
/// AI guide (plugins/tasks/AGENT_GUIDE.md), in short. `it` is "it" or "each task".
fn working_loop(it: &str) -> String {
    format!(
        "Move {it} to In progress when you start. At each meaningful step, add a note for me \
         with tasks_add_note: one or two plain sentences on what you did, what you found and what is left. \
         Save the details an AI needs to carry on with tasks_save_ai_note. Can't you go on without \
         my answer (my choice, something that can't be undone, something only I can do)? Ask with \
         tasks_ask_person, don't guess, and do something else meanwhile. Otherwise go on, and say \
         in a note what you chose. When {it} is finished, \
         add a last note and move {it} to Done."
    )
}

/// The text "Copy for Claude" puts on the clipboard: what to do, each task's key,
/// title, description, steps and pictures, and how to keep the board up to date.
pub fn claude_prompt(tasks: &[&Task]) -> String {
    match tasks {
        [] => String::new(),
        [t] => {
            let mut s = format!("Work on hubba task {}: {}\n", t.key(), t.title.trim());
            let d = t.description.trim();
            if !d.is_empty() {
                let _ = write!(s, "\n{d}\n");
            }
            if let Some(steps) = steps_list(t) {
                let _ = write!(s, "\n{steps}\n");
            }
            for line in [pictures_line(t), ai_notes_line(t)].into_iter().flatten() {
                let _ = write!(s, "\n{line}\n");
            }
            let _ = write!(s, "\n{}", working_loop("it"));
            s
        }
        _ => {
            let mut s = String::from("Work on these hubba tasks, one at a time:\n\n");
            for t in tasks {
                let _ = writeln!(s, "- {}: {}", t.key(), t.title.trim());
                for line in t.description.trim().lines() {
                    let _ = writeln!(s, "  {}", line.trim_end());
                }
                for line in steps_list(t).unwrap_or_default().lines() {
                    let _ = writeln!(s, "  {line}");
                }
                for line in [pictures_line(t), ai_notes_line(t)].into_iter().flatten() {
                    let _ = writeln!(s, "  {line}");
                }
            }
            let _ = write!(s, "\n{}", working_loop("each task"));
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_shows_the_first_sentence_of_the_newest_note() {
        for (text, first) in [
            ("Done: login works. Left: tests.", "Done: login works."),
            (
                "Released in 0.3.0 today, e.g. for you",
                "Released in 0.3.0 today, e.g. for you",
            ),
            ("\n\n**Klart!** Allt fungerar", "Klart!"),
            ("- Är det bra? Ja.", "Är det bra?"),
            ("One line\nand another.", "One line"),
            ("B. Keep the words. They help.", "B. Keep the words."),
            ("**2.** Blå, tack! Bra jobbat.", "2. Blå, tack!"),
            ("10. A. Both", "10. A. Both"),
            ("A.", "A."),
            ("Vi tar B. Den är bäst.", "Vi tar B."),
            (" \n", ""),
        ] {
            assert_eq!(first_sentence(text), first, "{text}");
        }
        let mut b = Board::default();
        let t = b.create("x");
        assert_eq!(t.news(), None);
        let mut say = |author: &str, text: &str| {
            t.notes.push(Note {
                at: 1,
                author: author.into(),
                text: text.into(),
                from_device: None,
            });
            t.news()
        };
        assert_eq!(say("Claude", "Found it.").as_deref(), Some("Found it."));
        assert_eq!(say("Claude", "Waiting for you: A or B?"), None);
        assert_eq!(say("me", "B. Go on.").as_deref(), Some("B. Go on."));
    }

    #[test]
    fn a_task_waits_until_someone_answers() {
        let mut b = Board::default();
        let t = b.create("a");
        let asks = |t: &Task| t.waiting().map(|w| w.question.to_owned());
        let say = |t: &mut Task, author: &str, text: &str| {
            t.notes.push(Note {
                at: 1,
                author: author.into(),
                text: text.into(),
                from_device: None,
            });
            asks(t)
        };
        for (text, asked) in [
            (
                "Waiting for you: move old accounts?",
                Some("move old accounts?"),
            ),
            ("**Waiting for you:** which one?", Some("which one?")),
            ("waiting for you - A or B?", Some("A or B?")),
            (
                "Waiting for you to test it",
                Some("Waiting for you to test it"),
            ),
            ("Waiting for you.", Some("")),
            ("Waiting for your bank", None),
            ("Done. Waiting for you: no", None),
            ("Väntar på dig: då?", None),
            ("", None),
        ] {
            assert_eq!(say(t, "Claude", text).as_deref(), asked, "{text}");
        }
        assert!(say(t, "Claude", "Waiting for you: now?").is_some());
        assert_eq!(say(t, "me", "Yes"), None, "answered");
        assert_eq!(say(t, "me", "Waiting for you: hello?"), None, "not an AI");
        assert!(say(t, "Codex", "Waiting for you: sure?").is_some());
        t.set_archived(true);
        assert_eq!(asks(t), None, "put away");
        t.set_archived(false);
        assert!(asks(t).is_some());
        t.set_status(Status::Done);
        assert_eq!(asks(t), None, "finished");
    }

    #[test]
    fn days_in_progress_are_whole_days_since_it_moved_there() {
        let mut b = Board::default();
        let t = b.create("a");
        assert_eq!(t.days_in_progress(t.updated_at + 400_000), None);
        t.set_status(Status::InProgress);
        let at = t.updated_at;
        assert_eq!(t.days_in_progress(at - 5), Some(0));
        assert_eq!(t.days_in_progress(at + 3 * 86_400 - 1), Some(2));
        assert_eq!(t.days_in_progress(at + 3 * 86_400), Some(3));
    }

    #[test]
    fn ids_and_keys() {
        let mut b = Board::default();
        assert_eq!(b.create("a").id, 1);
        assert_eq!(b.create("b").key(), "T-2");
        b.remove(2);
        assert_eq!(b.create("c").id, 3, "ids are never reused");
        let split = |s: &str| crate::keys::split_key(s);
        assert_eq!(split("T-3"), Some(("T".into(), 3)));
        assert_eq!(split("tfm-12"), Some(("TFM".into(), 12)));
        assert_eq!(split("TFM12"), Some(("TFM".into(), 12)));
        assert_eq!(split("#3"), Some((String::new(), 3)));
        assert_eq!(split("3"), Some((String::new(), 3)));
        assert_eq!(split("T-"), None);
        assert_eq!(split("Ä-3"), None);
    }

    #[test]
    fn my_notes_reach_deleted_tasks_but_never_blank_ones() {
        let mut b = Board::default();
        b.create("a");
        b.create("b");
        assert_eq!(b.add_my_note(1, "  \n ", 5), None, "blank text is no note");
        assert!(b.add_my_note(1, " half a thought\n", 5).is_some());
        assert_eq!(b.get(1).unwrap().notes[0].text, "half a thought");
        assert_eq!(b.get(1).unwrap().notes[0].author, "me");
        // Deleted while the note was being written: it waits in the trash.
        b.remove(2);
        assert!(b.add_my_note(2, "still kept", 6).is_some());
        assert_eq!(b.restore(2).unwrap().notes.len(), 1);
        assert_eq!(b.add_my_note(9, "no such task", 7), None);
    }

    #[test]
    fn tag_colors_and_kinds() {
        let mut b = Board::default();
        b.create("a").tags = vec!["Issue".into(), "HA".into()];
        b.create("b").tags = vec!["feature".into(), "ha".into()];
        assert_eq!(b.tag_color("#issue"), RED);
        assert_eq!(b.tag_color("Feature"), BLUE);
        let auto = b.tag_color("HA");
        assert_eq!(auto, b.tag_color("ha"), "same colour every time");
        assert!(auto != RED && auto != BLUE);
        b.set_tag_color("ha", Some(0x123456));
        assert_eq!(b.tag_color("HA"), 0x123456);
        b.set_tag_color("HA", None);
        assert_eq!(b.tag_color("HA"), auto);
        let tags = b.tags();
        assert_eq!(tags[0].name, "HA");
        assert_eq!(tags[0].count, 2);
        assert_eq!(b.get(1).unwrap().kind(), Some(Kind::Issue));
        assert_eq!(b.get(2).unwrap().kind(), Some(Kind::Feature));
        assert_eq!(parse_color("Blue"), Ok(Some(BLUE)));
        assert_eq!(parse_color("#00ff00"), Ok(Some(0x00ff00)));
        assert_eq!(parse_color("auto"), Ok(None));
        assert!(parse_color("plaid").is_err());
    }

    #[test]
    fn columns_sort_and_filter() {
        let mut b = Board::default();
        for (title, pr, tags, at) in [
            ("low new", Priority::Low, vec!["issue"], 30),
            ("high old", Priority::High, vec!["issue", "ui"], 10),
            ("med", Priority::Medium, vec!["feature"], 20),
        ] {
            let t = b.create(title);
            t.priority = pr;
            t.tags = tags.into_iter().map(String::from).collect();
            t.created_at = at;
            t.updated_at = at;
        }
        let titles = |v: Vec<&Task>| v.iter().map(|t| t.title.clone()).collect::<Vec<_>>();
        assert_eq!(
            titles(b.column(Status::Todo, Sort::Priority, &[])),
            // Issues first even when a feature has higher priority (T-55).
            ["high old", "low new", "med"]
        );
        assert_eq!(
            titles(b.column(Status::Todo, Sort::Recent, &[])),
            ["low new", "med", "high old"]
        );
        assert_eq!(
            titles(b.column(Status::Todo, Sort::Oldest, &[])),
            ["high old", "med", "low new"]
        );
        let f = vec!["ISSUE".to_owned()];
        assert_eq!(titles(b.column(Status::Todo, Sort::Priority, &f)).len(), 2);
        let f = vec!["issue".to_owned(), "ui".to_owned()];
        assert_eq!(
            titles(b.column(Status::Todo, Sort::Priority, &f)),
            ["high old"]
        );
        assert_eq!(Sort::default_for(Status::Done), Sort::Finished);
        assert_eq!(Sort::parse("Recently done"), Some(Sort::Finished));
    }

    #[test]
    fn delete_a_tag_everywhere() {
        let mut b = Board::default();
        b.create("a").tags = vec!["Hubba".into(), "issue".into()];
        b.create("b").tags = vec!["hubba".into()];
        b.create("c").tags = vec!["feature".into()];
        b.set_tag_color("hubba", Some(RED));
        assert_eq!(b.delete_tag("HUBBA"), 2);
        assert_eq!(b.get(1).unwrap().tags, vec!["issue".to_owned()]);
        assert!(b.get(2).unwrap().tags.is_empty());
        assert!(b.tags().iter().all(|t| tag_key(&t.name) != "hubba"));
        assert_eq!(b.tag_colors["hubba"].color, None);
        assert_eq!(b.delete_tag("nope"), 0);
    }

    #[test]
    fn rename_a_tag_everywhere() {
        let mut b = Board::default();
        let t = b.create("a");
        t.tags = vec!["hubba".into(), "ui".into()];
        let a = t.id;
        let t = b.create("c");
        t.tags = vec!["Hubba".into()];
        let c = t.id;
        b.create("d").tags = vec!["other".into()];
        b.set_tag_color("hubba", Some(RED));
        b.create_board("hubba").unwrap();
        // Only the capital letter changes: same tag, colour and board stay.
        let r = b.rename_tag("hubba", "#Hubba ").unwrap();
        assert_eq!((r.name.as_str(), r.tasks, r.merged), ("Hubba", 2, false));
        assert_eq!(b.get(a).unwrap().tags, vec!["Hubba", "ui"]);
        assert_eq!(b.get(c).unwrap().tags, vec!["Hubba"]);
        assert_eq!(b.tag_color("Hubba"), RED);
        assert_eq!(b.find_board("hubba").unwrap().name, "Hubba");
        // A new name: colour and board move with it.
        b.rename_tag("Hubba", "app").unwrap();
        assert_eq!(b.get(a).unwrap().tags, vec!["app", "ui"]);
        assert_eq!(b.tag_color("app"), RED);
        assert_eq!(b.tag_colors["hubba"].color, None);
        assert!(b.find_board("hubba").is_none());
        assert_eq!(b.find_board("app").unwrap().name, "app");
        // Onto an existing tag: the two join, no task gets it twice.
        assert!(b.rename_merges("ui", "App"));
        assert!(!b.rename_merges("ui", "UI"));
        let r = b.rename_tag("ui", "App").unwrap();
        assert!(r.merged);
        assert_eq!(b.get(a).unwrap().tags, vec!["App"]);
        assert_eq!(b.get(c).unwrap().tags, vec!["App"]);
        assert!(b.rename_tag("nope", "x").is_err());
        assert!(b.rename_tag("other", " ").is_err());
        // Never onto a second board: a task is on one.
        b.create_board("Web").unwrap();
        b.create("d").tags = vec!["Web".into(), "bug".into()];
        assert!(b.rename_tag("bug", "app").is_err());
        assert!(b.rename_tag("Web", "App").is_err());
    }

    #[test]
    fn the_same_tag() {
        let all = [
            "bug", " #Bug ", "##BUG", "bugs", "", "#", "Å", "å", "#Å ", "İ", "i", "\u{212a}", "k",
            "ß", "ΟΔΟΣ", "οδος", "a b", "A b",
        ];
        for a in all {
            for b in all {
                assert_eq!(same_tag(a, b), tag_key(a) == tag_key(b), "{a:?} {b:?}");
            }
        }
    }

    /// Added again in the second it was removed: a removal wins a tie on other devices, so
    /// the picture was there on one and gone on the other.
    #[test]
    fn a_picture_added_again_is_newer_than_its_removal() {
        let mut t = Board::default().create("a").clone();
        let img = |at| Image {
            id: "x".into(),
            w: 1,
            h: 1,
            at,
            removed: false,
            ring_on: None,
        };
        let now = now_unix() + 100; // as if the clock was set back since
        t.add_image(img(now));
        t.remove_image("x");
        let removed = t.pictures[0].at;
        assert!(removed >= now);
        t.add_image(img(now_unix()));
        assert!(t.pictures[0].at > removed);
    }

    #[test]
    fn boards_are_tags() {
        let mut b = Board::default();
        b.create("a").tags = vec!["Hubba".into(), "issue".into()];
        b.create("b").tags = vec!["ideas".into()];
        assert_eq!(b.create_board(" hubba ").unwrap(), "hubba");
        assert!(b.create_board("HUBBA").is_err());
        assert!(b.create_board("  ").is_err());
        b.create_board("ideas").unwrap();
        let names: Vec<&str> = b.board_list().iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["hubba", "ideas"]);

        b.rename_board("hubba", "Hubba app").unwrap();
        assert_eq!(b.get(1).unwrap().tags, ["Hubba app", "issue"]);
        assert!(b.find_board("hubba").is_none());
        assert!(b.find_board("hubba app").is_some());

        assert!(b.remove_board("ideas"));
        assert!(!b.remove_board("ideas"));
        assert_eq!(b.get(2).unwrap().tags, ["ideas"], "tasks keep their tag");
        assert_eq!(b.board_list().len(), 1);
        b.create_board("ideas").unwrap();
        assert_eq!(b.board_list().len(), 2, "a removed board can be made again");
    }

    #[test]
    fn deleting_a_board_sends_it_and_its_tasks_to_the_trash_together() {
        let mut b = Board::default();
        b.create_board("hubba").unwrap();
        b.create_board("TFM").unwrap();
        b.create("Stays").tags = vec!["hubba".into()];
        b.create("Goes").tags = vec!["TFM".into(), "issue".into()];
        b.create("Goes too").tags = vec!["tfm".into()];
        b.create("Deleted before").tags = vec!["TFM".into()];
        b.remove(4);
        b.deleted[0].updated_at -= 100;
        assert!(b.delete_board("nope").is_err());
        assert_eq!(b.delete_board("tfm"), Ok(2));
        assert!(b.find_board("TFM").is_none());
        assert_eq!(b.tasks.len(), 1);
        assert!(
            b.delete_board("hubba").is_err(),
            "the last board can't be deleted"
        );
        let now = now_unix();
        // The board is one entry in the trash with its tasks; the task deleted before
        // it stays a loose one.
        let boards = b.deleted_boards(now);
        assert_eq!(boards.len(), 1);
        assert_eq!(boards[0].name, "TFM");
        let ids: Vec<u64> = boards[0].tasks.iter().map(|t| t.id).collect();
        assert_eq!(ids, [2, 3]);
        let loose: Vec<u64> = b.trash(now).iter().map(|t| t.id).collect();
        assert_eq!(loose, [4]);
        assert_eq!(b.trash_len(now), 3);
        assert_eq!(b.deleted_with_board(b.deleted.last().unwrap()), Some("TFM"));
        // Its tasks come back only with the board.
        assert!(b.restore(2).is_none());
        assert!(b.restore_deleted_board("hubba").is_err());
        assert_eq!(b.restore_deleted_board("tfm"), Ok(("TFM".into(), 2)));
        assert!(b.find_board("TFM").is_some());
        assert_eq!(b.get(2).unwrap().tags, ["TFM", "issue"], "as it was");
        assert!(b.deleted_boards(now).is_empty());
        assert_eq!(
            b.trash(now).len(),
            1,
            "the loose task is still in the trash"
        );
        assert!(b.restore_deleted_board("tfm").is_err());
        // Emptying the trash takes deleted boards too.
        b.delete_board("TFM").unwrap();
        assert_eq!(b.empty_trash(), 3);
        assert!(b.deleted_boards(now_unix() + 1).is_empty());
    }

    #[test]
    fn each_board_has_its_own_tags_most_used_first() {
        let mut b = Board::default();
        b.create_board_with("hubba", &["docs".into(), "Issue".into()], false, None)
            .unwrap();
        b.create_board("TFM").unwrap();
        let tags = |b: &Board, board: &str| -> Vec<(String, usize)> {
            b.board_tags(board)
                .into_iter()
                .map(|t| (t.name, t.count))
                .collect()
        };
        b.create("a").tags = vec!["hubba".into(), "feature".into()];
        b.create("b").tags = vec!["hubba".into(), "issue".into(), "feature".into()];
        b.create("c").tags = vec!["hubba".into(), "issue".into()];
        b.get_mut(3).unwrap().status = Status::Done;
        b.create("d").tags = vec!["TFM".into(), "api".into()];
        // Done counts too; tags with no task yet come last; no board names.
        assert_eq!(
            tags(&b, "hubba"),
            [
                ("feature".into(), 2),
                ("issue".into(), 2),
                ("docs".into(), 0)
            ]
        );
        assert_eq!(tags(&b, "tfm"), [("api".into(), 1)]);
        // Add, rename (only on that board), delete (only on that board).
        assert_eq!(b.add_board_tag("TFM", "#UI ").unwrap(), "UI");
        assert_eq!(b.add_board_tag("TFM", "ui").unwrap(), "UI", "already there");
        assert!(b.add_board_tag("TFM", "hubba").is_err(), "a board's name");
        b.create("e").tags = vec!["TFM".into(), "feature".into()];
        let r = b.rename_board_tag("hubba", "feature", "Feature").unwrap();
        assert_eq!((r.tasks, r.merged), (2, false));
        assert_eq!(
            b.get(5).unwrap().tags,
            ["TFM", "feature"],
            "other board untouched"
        );
        let r = b.rename_board_tag("hubba", "docs", "issue").unwrap();
        assert!(r.merged);
        assert_eq!(b.delete_board_tag("hubba", "issue"), Ok(2));
        assert_eq!(tags(&b, "hubba"), [("Feature".into(), 2)]);
        assert!(b.board_tags("tfm").iter().any(|t| t.name == "UI"));
        // Renaming the board keeps its tags and settings.
        b.boards.get_mut("tfm").unwrap().private = true;
        b.rename_board("TFM", "tfm").unwrap();
        let d = b.find_board("tfm").unwrap();
        assert!(d.private && d.tags == ["UI"]);
        b.rename_board("tfm", "Terra").unwrap();
        let d = b.find_board("terra").unwrap();
        assert!(d.private && d.tags == ["UI"]);
    }

    #[test]
    fn tag_presets() {
        let mut b = Board::default();
        let names =
            |b: &Board| -> Vec<String> { b.presets().into_iter().map(|p| p.name).collect() };
        assert_eq!(names(&b), ["Development", "Everyday"]);
        assert!(b.save_preset(None, "everyday", &[]).is_err());
        b.save_preset(None, "Games", &["co-op".into(), "Co-op".into(), " ".into()])
            .unwrap();
        assert_eq!(b.find_preset("games").unwrap().tags, ["co-op"]);
        b.save_preset(Some("Everyday"), "Home life", &["home".into()])
            .unwrap();
        assert_eq!(names(&b), ["Development", "Games", "Home life"]);
        assert!(b.delete_preset("development"));
        assert!(!b.delete_preset("development"));
        assert_eq!(names(&b), ["Games", "Home life"]);
    }

    #[test]
    fn a_task_on_two_boards_stays_on_the_other() {
        let mut b = Board::default();
        b.create_board("a").unwrap();
        b.create_board("b").unwrap();
        b.create("Both").tags = vec!["a".into(), "b".into()];
        assert_eq!(b.delete_board("a"), Ok(0));
        assert_eq!(b.tasks.len(), 1);
    }

    #[test]
    fn parse_status_and_tags() {
        assert_eq!(Status::parse("In progress"), Some(Status::InProgress));
        assert_eq!(Status::parse("doing"), Some(Status::InProgress));
        assert_eq!(parse_tags("rust, ui #agent"), vec!["rust", "ui", "agent"]);
    }
}

#[cfg(test)]
mod move_to_board_tests {
    use super::*;

    #[test]
    fn a_moved_task_keeps_everything_but_its_board_and_key() {
        let mut b = Board::default();
        b.create_board("hubba").unwrap();
        b.create_board("Web").unwrap();
        for title in ["One", "Two"] {
            let id = b.create(title).id;
            b.get_mut(id).unwrap().tags = vec!["ui".into(), "hubba".into(), "bug".into()];
            b.give_key(id);
        }
        b.get_mut(1).unwrap().description = "See T-2".into();
        let before = b.get(1).unwrap().clone();
        assert_eq!(b.move_to_board(1, "web").unwrap(), "WEB-1");
        let t = b.get(1).unwrap().clone();
        assert_eq!(t.tags, ["ui", "Web", "bug"]);
        assert_eq!(
            (&t.description, t.status),
            (&before.description, before.status)
        );
        assert_eq!(t.was, ["T-1"]);
        assert!(b.move_to_board(1, "Web").is_err(), "it is there already");
        assert!(b.move_to_board(1, "nowhere").is_err());
        // A task made meanwhile doesn't take its number, so undo gives it back.
        let id = b.create("Three").id;
        b.get_mut(id).unwrap().tags = vec!["hubba".into()];
        b.give_key(id);
        assert_eq!(b.get(id).unwrap().key(), "T-3");
        b.undo_move_to_board(1, "hubba", "T-1").unwrap();
        let t = b.get(1).unwrap();
        assert_eq!(t.key(), "T-1");
        assert_eq!((&t.tags, &t.uid), (&before.tags, &before.uid));
        assert_eq!(t.was, ["WEB-1"]);
        assert!(!b.settle_keys(), "nothing left to put right");
        assert_eq!(b.move_to_board(1, "Web").unwrap(), "WEB-2");
        assert_eq!(b.move_to_board(1, "hubba").unwrap(), "T-4", "a new number");
    }
}

#[cfg(test)]
mod tags_text_tests {
    use super::*;

    #[test]
    fn the_board_is_only_named_when_the_task_moved() {
        let mut b = Board::default();
        b.create_board("Web").unwrap();
        b.create_board("Garden").unwrap();
        let tags = |v: &[&str]| -> Vec<String> { v.iter().map(ToString::to_string).collect() };
        let (web, web2) = (tags(&["Web", "ui"]), tags(&["bug", "web"]));
        assert_eq!(b.tags_text(&web, &web), "ui");
        assert_eq!(b.tags_text(&web, &web2), "ui");
        assert_eq!(b.tags_text(&web2, &web), "bug");
        let moved = tags(&["Garden", "ui"]);
        assert_eq!(b.tags_text(&web, &moved), "Web, ui");
        assert_eq!(b.tags_text(&moved, &web), "Garden, ui");
    }
}

#[cfg(test)]
mod claude_prompt_tests {
    use super::*;

    #[test]
    fn one_and_many_tasks() {
        let mut b = Board::default();
        b.create("Fix the tray").description = "Icon is blurry\non Linux".into();
        b.create("Copy button");
        let one = claude_prompt(&[b.get(1).unwrap()]);
        assert!(one.starts_with("Work on hubba task T-1: Fix the tray\n\nIcon is blurry"));
        assert!(one.contains("Move it to In progress") && one.contains("tasks_add_note"));
        assert!(one.contains("tasks_ask_person") && one.ends_with("move it to Done."));
        let all: Vec<&Task> = b.tasks.iter().collect();
        let many = claude_prompt(&all);
        assert!(many
            .contains("- T-1: Fix the tray\n  Icon is blurry\n  on Linux\n- T-2: Copy button\n"));
        assert!(many.starts_with("Work on these hubba tasks, one at a time:\n\n"));
        assert!(many.ends_with("move each task to Done."));
        assert!(claude_prompt(&[]).is_empty());

        // Pictures are mentioned so Claude knows to look at them.
        let img = Image {
            id: "0123456789abcdef".into(),
            w: 1,
            h: 1,
            at: 1,
            removed: false,
            ring_on: None,
        };
        let t = b.get_mut(2).unwrap();
        assert!(t.add_image(img.clone()));
        assert!(!t.add_image(img));
        let one = claude_prompt(&[b.get(2).unwrap()]);
        assert!(
            one.contains("(This task has 1 picture: see it with the hubba tool tasks_get_image.)")
        );
        assert!(b.get_mut(2).unwrap().remove_image("0123456789abcdef"));
        assert!(!claude_prompt(&[b.get(2).unwrap()]).contains("picture"));
    }

    #[test]
    fn every_task_gets_a_board_and_nothing_is_lost() {
        let mut b = Board::default();
        assert_eq!(b.home_tasks(), 0, "no tasks: no board is made");
        assert!(b.board_list().is_empty());
        b.create("Old").tags = vec!["issue".into()];
        b.create("Older");
        // No boards yet: "hubba" is made and both tasks join it, keeping their tags.
        assert_eq!(b.home_tasks(), 2);
        assert_eq!(b.get(1).unwrap().tags, ["issue", "hubba"]);
        assert_eq!(b.get(2).unwrap().tags, ["hubba"]);
        // Running again changes nothing.
        let before = serde_json::to_string(&b).unwrap();
        assert_eq!(b.home_tasks(), 0);
        assert_eq!(serde_json::to_string(&b).unwrap(), before);
        // Tasks of a removed board go to the first one there is; the old tag stays.
        b.create_board("app").unwrap();
        b.create("In app").tags = vec!["app".into()];
        b.remove_board("app");
        assert_eq!(b.home_tasks(), 1);
        assert_eq!(b.get(3).unwrap().tags, ["app", "hubba"]);
        assert_eq!(b.tasks.len(), 3);
    }

    #[test]
    fn board_tag_is_locked_to_the_board() {
        let mut b = Board::default();
        b.create_board("hubba").unwrap();
        b.create_board("home").unwrap();
        let v = |x: &[&str]| {
            x.iter()
                .map(std::string::ToString::to_string)
                .collect::<Vec<_>>()
        };
        let old = v(&["hubba", "issue"]);
        // Adding another board's tag moves the task there.
        assert_eq!(
            b.board_locked_tags(&old, v(&["hubba", "issue", "Home"])),
            v(&["issue", "Home"])
        );
        // Removing the only board tag is not possible.
        assert_eq!(
            b.board_locked_tags(&old, v(&["issue"])),
            v(&["issue", "hubba"])
        );
        // Other tags change freely.
        assert_eq!(
            b.board_locked_tags(&old, v(&["hubba", "x"])),
            v(&["hubba", "x"])
        );
    }

    #[test]
    fn a_filter_hides_tasks_in_each_column() {
        let mut b = Board::default();
        b.create_board("Web").unwrap();
        b.create_board("Garden").unwrap();
        for tags in [&["Web", "api"][..], &["Web"], &["Web", "docs"], &["Garden"]] {
            b.create("x").tags = tags.iter().map(|t| (*t).to_owned()).collect();
        }
        b.get_mut(3).unwrap().set_status(Status::Done);
        let hidden = |b: &Board, tags: &[&str]| {
            let tags: Vec<String> = tags.iter().map(|t| (*t).to_owned()).collect();
            Status::ALL.map(|s| b.hidden_by("web", s, &tags))
        };
        assert_eq!(hidden(&b, &["API"]), [1, 0, 1]);
        assert_eq!(hidden(&b, &["api", "docs"]), [2, 0, 1]);
        assert_eq!(hidden(&b, &[]), [0, 0, 0]);
        // One in the archive is in no column, with or without the filter.
        b.get_mut(3).unwrap().archived = Some(true);
        assert_eq!(hidden(&b, &["api"]), [1, 0, 0]);
    }

    #[test]
    fn archiving_tasks() {
        let day = 86_400;
        let mut b = Board::default();
        b.create_board("one").unwrap();
        b.create_board("two").unwrap();
        for (board, status, at) in [
            ("one", Status::Done, 0),
            ("one", Status::Done, 9 * day),
            ("one", Status::InProgress, 0),
            ("two", Status::Done, 0),
        ] {
            let t = b.create("x");
            t.tags = vec![board.into()];
            t.status = status;
            t.updated_at = at;
        }
        let one = ["one".to_owned()];
        assert_eq!(b.done_for("One", 0, 10 * day), [1, 2]);
        assert_eq!(b.done_for("one", 5, 10 * day), [1]);
        // By themselves: after 14 days, or what the board says.
        assert_eq!(b.to_archive(10 * day), [0; 0]);
        assert_eq!(b.to_archive(14 * day), [1, 4]);
        assert!(b.set_archive_days("two", 0));
        assert_eq!(b.to_archive(14 * day), [1]);
        b.rename_board("two", "three").unwrap();
        assert_eq!((b.archive_days("three"), b.archive_days("one")), (0, 14));
        b.rename_board("three", "two").unwrap();
        b.set_archived(&[1], true);
        assert_eq!(b.column(Status::Done, Sort::Finished, &one).len(), 1);
        b.set_archived(&[2], true);
        assert_eq!(b.done_for("one", 0, 10 * day), [0; 0]);
        assert_eq!(b.board_counts("one"), (1, 2));
        assert_eq!(b.board_counts("two"), (1, 0));
        let ids: Vec<u64> = b.archive("one").iter().map(|t| t.id).collect();
        assert_eq!(ids, [2, 1]);
        assert_eq!(b.get(1).unwrap().updated_at, 0, "not an edit");
        // Any task can be put away, and comes back to the column it was in.
        assert!(b.get_mut(3).unwrap().set_archived(true));
        assert_eq!(b.column(Status::InProgress, Sort::Priority, &one).len(), 0);
        assert_eq!(b.board_counts("one"), (0, 3));
        let ids: Vec<u64> = b.archive("one").iter().map(|t| t.id).collect();
        assert_eq!(ids, [3, 2, 1], "put away just now comes first");
        assert!(b.get_mut(3).unwrap().set_archived(false));
        assert_eq!(b.column(Status::InProgress, Sort::Priority, &one).len(), 1);
        assert_eq!(b.to_archive(99 * day), [0; 0], "never by itself");
        // One taken up again is out of the archive for good.
        let t = b.get_mut(1).unwrap();
        t.set_status(Status::Todo);
        t.set_status(Status::Done);
        assert!(!t.is_archived());
    }
}
