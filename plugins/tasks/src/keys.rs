//! Task keys (T-158): every board numbers its own tasks. hubba's first board
//! keeps "T-1", "T-2"…; a board called "TFM Leaderboard" has "TFM-1", "TFM-2"… Before
//! this, all boards shared one "T-" counter, so the numbers of one project ran on into
//! another's and an agent could mix them up.
//!
//! - A board's prefix ([`BoardDef::prefix`]) is picked when it is made and is unique.
//! - A task's key ([`Task::key`]) is stored on the task and synced like its other fields
//!   (field "key"). New numbers are the board's highest number so far plus one, and
//!   numbers are never reused (deleted tasks and old keys count).
//! - [`Board::settle_keys`] makes the data follow these rules. It only ever changes keys
//!   and prefixes (and mentions of old keys in the board's text), never removes a task or
//!   a note, gives the same result on every device for the same data, and does nothing
//!   when everything is in order, so it can run any number of times:
//!   - data from before (no keys): hubba's board keeps "T-<number>", the tasks of other
//!     boards get their board's prefix, numbered in the order they were made, and
//!     remember their old key in [`Task::was`];
//!   - a task moved to another board gets a key on that board;
//!   - two devices that made the same key at once: the task made later gets the next
//!     free number;
//!   - a key lost on the way (an older hubba on another device drops the field) is found
//!     again from the field's clock, which that hubba keeps.

use std::collections::{HashMap, HashSet};

use hubba_core::serde_json::json;

use crate::model::{tag_key, Board, Task, DEFAULT_BOARD};
use crate::sync::note_hash;

/// The prefix of hubba's first board: its tasks were "T-1", "T-2"… before boards had
/// their own numbers, and they keep them.
pub const FIRST_PREFIX: &str = "T";

/// The longest prefix.
pub const MAX_PREFIX: usize = 8;

/// Split a key someone typed: "TFM-4", "tfm-4" and "TFM4" give ("TFM", 4); "#4" and "4"
/// give ("", 4).
pub fn split_key(s: &str) -> Option<(String, u64)> {
    let s = s.trim().trim_start_matches('#').trim();
    let head = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let n = s[head.len()..].parse().ok()?;
    let head = head.strip_suffix('-').unwrap_or(head).trim();
    if !head.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((head.to_ascii_uppercase(), n))
}

/// A stored key's prefix and number, e.g. ("TFM", 4) for "TFM-4".
fn parts(key: &str) -> Option<(&str, u64)> {
    let (p, n) = key.rsplit_once('-')?;
    Some((p, n.parse().ok()?))
}

/// Check a prefix someone typed and write it the way it is stored ("tfm" → "TFM").
pub fn clean_prefix(s: &str) -> Result<String, String> {
    let p = s.trim().trim_end_matches('-').trim().to_ascii_uppercase();
    if p.is_empty() {
        return Err("the task key needs a letter or a few, e.g. “WEB”".into());
    }
    if !p.starts_with(|c: char| c.is_ascii_uppercase()) {
        return Err("the task key must start with a letter (A–Z)".into());
    }
    if !p
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Err("the task key can only have the letters A–Z and digits".into());
    }
    if p.len() > MAX_PREFIX {
        return Err(format!(
            "the task key can be at most {MAX_PREFIX} letters long"
        ));
    }
    Ok(p)
}

fn is_clean(p: &str) -> bool {
    clean_prefix(p).is_ok_and(|c| c == p)
}

/// A word in plain A–Z, e.g. "Ärenden" → "ARENDEN".
fn ascii_word(w: &str) -> String {
    w.chars()
        .filter_map(|c| match c {
            'å' | 'ä' | 'á' | 'à' | 'â' | 'ã' | 'æ' | 'Å' | 'Ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Æ' => {
                Some('A')
            }
            'ö' | 'ø' | 'ó' | 'ò' | 'ô' | 'õ' | 'Ö' | 'Ø' | 'Ó' | 'Ò' | 'Ô' | 'Õ' => {
                Some('O')
            }
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => Some('E'),
            'ü' | 'ú' | 'ù' | 'û' | 'Ü' | 'Ú' | 'Ù' | 'Û' => Some('U'),
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => Some('I'),
            'ç' | 'Ç' => Some('C'),
            'ñ' | 'Ñ' => Some('N'),
            'ß' => Some('S'),
            c if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase()),
            _ => None,
        })
        .collect()
}

/// A prefix made from a board's name (not checked against other boards): a first word
/// in capitals is kept ("TFM Leaderboard" → "TFM"), several words give their first
/// letters ("my side project" → "MSP"), one word its first four letters ("Home" →
/// "HOME").
pub fn derive_prefix(name: &str) -> String {
    let words: Vec<(&str, String)> = name
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| (w, ascii_word(w)))
        .filter(|(_, a)| !a.is_empty())
        .collect();
    let mut p = match words.as_slice() {
        [] => String::new(),
        [(first, a), ..]
            if a.len() >= 2
                && a.len() <= MAX_PREFIX
                && first.chars().any(char::is_alphabetic)
                && first.chars().all(|c| !c.is_lowercase()) =>
        {
            a.clone()
        }
        [(_, a)] => a.chars().take(4).collect(),
        many => many
            .iter()
            .filter_map(|(_, a)| a.chars().next())
            .take(4)
            .collect(),
    };
    if !p.starts_with(|c: char| c.is_ascii_uppercase()) {
        p.insert(0, 'B');
    }
    p.truncate(MAX_PREFIX);
    p
}

/// Replace whole mentions of `old` ("T-115", not "T-1150" or "XT-115") with `new`. One in a
/// web address stays: that page is still called the same.
fn replace_key(text: &str, old: &str, new: &str) -> Option<String> {
    if !text.contains(old) {
        return None;
    }
    let addresses = crate::links::find(text, |_| None);
    let in_address = |at: usize| addresses.iter().any(|l| l.at.contains(&at));
    let mut out = String::new();
    let mut rest = text;
    let mut found = false;
    while let Some(i) = rest.find(old) {
        let before = rest[..i].chars().next_back();
        let after = rest[i + old.len()..].chars().next();
        let whole = !before.is_some_and(|c| c.is_alphanumeric() || c == '-')
            && !after.is_some_and(|c| c.is_ascii_digit())
            && !in_address(text.len() - rest.len() + i);
        out.push_str(&rest[..i]);
        out.push_str(if whole { new } else { old });
        found |= whole;
        rest = &rest[i + old.len()..];
    }
    found.then(|| {
        out.push_str(rest);
        out
    })
}

impl Board {
    /// The prefix of board `name` (any case), if it has one.
    pub fn prefix_of(&self, name: &str) -> Option<&str> {
        self.find_board(name)
            .map(|d| d.prefix.as_str())
            .filter(|p| !p.is_empty())
    }

    /// The board (not deleted) whose tasks' keys start with `prefix` (any case).
    pub fn board_by_prefix(&self, prefix: &str) -> Option<&crate::model::BoardDef> {
        self.boards
            .values()
            .find(|d| !d.removed && !d.prefix.is_empty() && d.prefix.eq_ignore_ascii_case(prefix))
    }

    /// Is `prefix` in use by a board other than `board` (its [`tag_key`]), or by a key a
    /// task has or had that isn't on `board`? Then a new board can't have it.
    pub fn prefix_taken(&self, prefix: &str, board: &str) -> bool {
        let board = tag_key(board);
        let other_board = self
            .boards
            .iter()
            .any(|(k, d)| *k != board && d.prefix.eq_ignore_ascii_case(prefix));
        other_board
            || self.tasks.iter().chain(&self.deleted).any(|t| {
                let uses = std::iter::once(&t.key)
                    .chain(&t.was)
                    .filter_map(|k| parts(k))
                    .any(|(p, _)| p.eq_ignore_ascii_case(prefix));
                uses && !t.tags.iter().any(|x| tag_key(x) == board)
            })
    }

    /// A free prefix for a board called `name`, e.g. "TFM" (or "TFM2" if that is taken).
    pub fn suggest_prefix(&self, name: &str) -> String {
        let base = derive_prefix(name);
        if !self.prefix_taken(&base, name) {
            return base;
        }
        // Ends: at most every board and task holds one of them.
        (2u32..=u32::MAX)
            .map(|n| {
                let n = n.to_string();
                let mut p = base.clone();
                p.truncate(MAX_PREFIX - n.len());
                p + &n
            })
            .find(|p| !self.prefix_taken(p, name))
            .expect("there is always a free number")
    }

    /// Give board `name` the prefix someone picked: checked and unique.
    pub fn set_new_board_prefix(&mut self, name: &str, prefix: &str) -> Result<String, String> {
        let p = clean_prefix(prefix)?;
        if self.prefix_taken(&p, name) {
            return Err(format!(
                "another board already uses the task key “{p}”: pick another one"
            ));
        }
        let d = self
            .boards
            .get_mut(&tag_key(name))
            .ok_or_else(|| format!("no board called “{}”", name.trim()))?;
        d.prefix.clone_from(&p);
        Ok(p)
    }

    /// The prefix a board without one gets (also one made just now): the one its tasks' keys already use (data
    /// from a hubba that dropped it), else "T" for hubba's first board (its tasks keep
    /// their numbers), else one made from its name.
    pub(crate) fn pick_prefix(&self, key: &str) -> String {
        let Some(d) = self.boards.get(key) else {
            return String::new();
        };
        let taken_by_board = |p: &str| {
            self.boards
                .iter()
                .any(|(k, o)| k != key && !o.removed && o.prefix.eq_ignore_ascii_case(p))
        };
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for t in self.tasks.iter().chain(&self.deleted) {
            if t.tags.iter().any(|x| tag_key(x) == key) {
                if let Some((p, _)) = parts(&t.key) {
                    *counts.entry(p).or_default() += 1;
                }
            }
        }
        let mut counts: Vec<(&str, usize)> = counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        if let Some((p, _)) = counts
            .into_iter()
            .find(|(p, _)| is_clean(p) && !taken_by_board(p))
        {
            return p.to_owned();
        }
        if !d.removed && !taken_by_board(FIRST_PREFIX) && self.first_board() == Some(key) {
            return FIRST_PREFIX.to_owned();
        }
        self.suggest_prefix(&d.name)
    }

    /// The board that keeps "T": "hubba" (every task was put there when boards came),
    /// else the board with the most tasks from before boards had their own numbers.
    fn first_board(&self) -> Option<&str> {
        let live = |k: &str| self.boards.get(k).is_some_and(|d| !d.removed);
        if live(DEFAULT_BOARD) {
            return Some(DEFAULT_BOARD);
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for t in self.tasks.iter().filter(|t| t.key.is_empty()) {
            for x in &t.tags {
                let k = tag_key(x);
                if live(&k) {
                    *counts.entry(k).or_default() += 1;
                }
            }
        }
        let (k, _) = counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
        self.boards.get_key_value(&k).map(|(k, _)| k.as_str())
    }

    /// Every board gets a prefix, and no two boards in use share one.
    fn settle_prefixes(&mut self) -> bool {
        let mut changed = false;
        let mut todo: Vec<String> = self
            .boards
            .iter()
            .filter(|(_, d)| !is_clean(&d.prefix))
            .map(|(k, _)| k.clone())
            .collect();
        // Boards in use first: "T" and a prefix their tasks use go to them.
        todo.sort_by_key(|k| self.boards[k].removed);
        for k in todo {
            let p = self.pick_prefix(&k);
            if let Some(d) = self.boards.get_mut(&k) {
                d.prefix = p;
                changed = true;
            }
        }
        // Two boards with one prefix (made on two devices at once, or a deleted board
        // brought back): the one whose tasks use it keeps it.
        loop {
            let live: Vec<(&String, &str)> = self
                .boards
                .iter()
                .filter(|(_, d)| !d.removed)
                .map(|(k, d)| (k, d.prefix.as_str()))
                .collect();
            let clash = live.iter().enumerate().find_map(|(i, a)| {
                live[i + 1..]
                    .iter()
                    .find(|b| a.1.eq_ignore_ascii_case(b.1))
                    .map(|b| (a.0.clone(), b.0.clone(), a.1.to_owned()))
            });
            let Some((a, b, p)) = clash else { break };
            let using = |k: &str| {
                self.tasks
                    .iter()
                    .chain(&self.deleted)
                    .filter(|t| t.tags.iter().any(|x| tag_key(x) == k))
                    .filter(|t| parts(&t.key).is_some_and(|(x, _)| x.eq_ignore_ascii_case(&p)))
                    .count()
            };
            // Ties: the board first by name keeps it.
            let loser = if using(&b) > using(&a) { a } else { b };
            let name = self.boards[&loser].name.clone();
            let new = self.suggest_prefix(&name);
            if let Some(d) = self.boards.get_mut(&loser) {
                d.prefix = new;
            }
            changed = true;
        }
        changed
    }

    /// The prefix of the board task `t` is on: of its board tags, the one its key
    /// already has, else the first. `None` if it is on no board (in use).
    fn home_prefix(&self, t: &Task) -> Option<String> {
        let mine = parts(&t.key).map(|(p, _)| p);
        let mut first = None;
        for x in &t.tags {
            let Some(d) = self.boards.get(&tag_key(x)) else {
                continue;
            };
            if d.removed || d.prefix.is_empty() {
                continue;
            }
            if Some(d.prefix.as_str()) == mine {
                return Some(d.prefix.clone());
            }
            first.get_or_insert_with(|| d.prefix.clone());
        }
        first
    }

    /// The prefix a deleted task without a key gets: its board's, even if that board
    /// was deleted too.
    fn deleted_home_prefix(&self, t: &Task) -> Option<String> {
        t.tags
            .iter()
            .filter_map(|x| self.boards.get(&tag_key(x)))
            .map(|d| d.prefix.clone())
            .find(|p| !p.is_empty())
    }

    /// The next free number for `prefix`: one more than any key that has it, ever had
    /// it, or that a deleted task has.
    pub fn next_number(&self, prefix: &str) -> u64 {
        self.tasks
            .iter()
            .chain(&self.deleted)
            .flat_map(|t| std::iter::once(&t.key).chain(&t.was))
            .filter_map(|k| parts(k))
            .filter(|(p, _)| p.eq_ignore_ascii_case(prefix))
            .map(|(_, n)| n)
            .max()
            .unwrap_or(0)
            + 1
    }

    /// The task (not deleted) with key `key`, e.g. "TFM-4" (any case).
    pub fn find_key(&self, key: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.has_key(key))
    }

    /// The task a key in some text means: the one that has it, else the one that had it
    /// before it was moved to another board.
    pub fn linked(&self, key: &str) -> Option<&Task> {
        let had = |t: &&Task| t.was.iter().any(|w| w.eq_ignore_ascii_case(key));
        self.find_key(key).or_else(|| self.tasks.iter().find(had))
    }

    /// Give task `id` its key now, if it has none or isn't numbered on its board yet
    /// (made a moment ago, or moved to another board). Cheaper than
    /// [`Board::settle_keys`]; that one also catches everything this leaves.
    pub fn give_key(&mut self, id: u64) {
        // Data from before keys (the window hasn't settled it yet): settle it all, so
        // this task's number can't be one an older task gets.
        let old_data = self.boards.values().any(|d| d.prefix.is_empty())
            || (!self.boards.is_empty()
                && self
                    .tasks
                    .iter()
                    .any(|t| t.key.is_empty() && t.id != id && !t.tags.is_empty()));
        if old_data {
            self.settle_keys();
            return;
        }
        let Some(t) = self.get(id) else { return };
        let Some(p) = self.home_prefix(t) else { return };
        if parts(&t.key).is_some_and(|(x, _)| x == p) {
            return;
        }
        let key = format!("{p}-{}", self.next_number(&p));
        let t = self.get_mut(id).expect("found above");
        if !t.key.is_empty() {
            let old = std::mem::take(&mut t.key);
            t.was.push(old);
        }
        t.key = key;
    }

    /// Make every key follow the rules (see the module's notes). Returns whether
    /// anything changed. Safe to run any number of times, on any device.
    pub fn settle_keys(&mut self) -> bool {
        let mut changed = self.settle_prefixes();

        // Where each task should be numbered: Some(prefix) to check, None to leave.
        let mut want: Vec<(bool, usize, Option<String>)> = Vec::new();
        for (i, t) in self.tasks.iter().enumerate() {
            want.push((false, i, self.home_prefix(t)));
        }
        for (i, t) in self.deleted.iter().enumerate() {
            // A deleted task keeps its key; only one without gets it.
            let p = if t.key.is_empty() {
                self.deleted_home_prefix(t)
            } else {
                None
            };
            want.push((true, i, p));
        }
        let mut used: HashSet<String> = HashSet::new();
        // Keys that are fine as they are, oldest task first: a key two tasks have stays
        // with the one made first.
        let mut order: Vec<usize> = (0..want.len()).collect();
        let sort_key = |b: &Board, w: &(bool, usize, Option<String>)| {
            let t = if w.0 { &b.deleted[w.1] } else { &b.tasks[w.1] };
            (t.created_at, t.uid.clone(), t.id)
        };
        order.sort_by_cached_key(|&j| sort_key(self, &want[j]));
        let mut fix: Vec<usize> = Vec::new();
        for &j in &order {
            let (deleted, i, p) = &want[j];
            let t = if *deleted {
                &self.deleted[*i]
            } else {
                &self.tasks[*i]
            };
            let fits = match p {
                _ if t.key.is_empty() => false,
                // Not on a board in use, or deleted: the key stays as it is.
                None => true,
                Some(p) => parts(&t.key).is_some_and(|(x, _)| x == p),
            };
            if fits && used.insert(t.key.to_ascii_uppercase()) {
                continue;
            }
            if p.is_some() || t.key.is_empty() {
                fix.push(j);
            }
        }
        // A key lost on the way: found again from its clock.
        fix.retain(|&j| {
            let (deleted, i, p) = &want[j];
            let t = if *deleted {
                &self.deleted[*i]
            } else {
                &self.tasks[*i]
            };
            if !t.key.is_empty() {
                return true;
            }
            match self.recover_key(t, p.as_deref(), &used) {
                Some(k) => {
                    used.insert(k.to_ascii_uppercase());
                    self.task_mut(*deleted, *i).key = k;
                    changed = true;
                    false
                }
                None => true,
            }
        });
        // New numbers, in the order the tasks were numbered before ("T-112" before
        // "T-113"), so a board's old tasks keep their order.
        fix.sort_by_key(|&j| {
            let (deleted, i, _) = &want[j];
            if *deleted {
                self.deleted[*i].id
            } else {
                self.tasks[*i].id
            }
        });
        // First the tasks that keep their old number: those of the board with "T" and
        // those on no board (their "T-" key, if nobody else has it).
        let mut rest = Vec::new();
        for j in fix {
            let (deleted, i, p) = &want[j];
            let t = if *deleted {
                &self.deleted[*i]
            } else {
                &self.tasks[*i]
            };
            let legacy = format!("{FIRST_PREFIX}-{}", t.id);
            let keeps = t.key.is_empty() && p.as_deref().is_none_or(|p| p == FIRST_PREFIX);
            if keeps && used.insert(legacy.to_ascii_uppercase()) {
                self.task_mut(*deleted, *i).key = legacy;
                changed = true;
            } else if p.is_some() {
                rest.push(j);
            }
        }
        let mut next: HashMap<String, u64> = HashMap::new();
        for j in rest {
            let (deleted, i, p) = want[j].clone();
            let Some(p) = p else { continue };
            let t = if deleted {
                &self.deleted[i]
            } else {
                &self.tasks[i]
            };
            // What the task was called before, so mentions of it can follow.
            let before = if t.key.is_empty() {
                format!("{FIRST_PREFIX}-{}", t.id)
            } else {
                t.key.clone()
            };
            // Same board, same key as an older task: only the number changes.
            let duplicate = parts(&t.key).is_some_and(|(x, _)| x == p);
            let n = next
                .entry(p.clone())
                .or_insert_with(|| self.next_number(&p) - 1);
            let key = loop {
                *n += 1;
                let k = format!("{p}-{n}");
                if !used.contains(&k.to_ascii_uppercase()) {
                    break k;
                }
            };
            used.insert(key.to_ascii_uppercase());
            let keep_old = !duplicate && !used.contains(&before.to_ascii_uppercase());
            let t = self.task_mut(deleted, i);
            if keep_old && !t.was.contains(&before) {
                t.was.push(before);
            }
            t.key = key;
            changed = true;
        }
        changed |= self.follow_old_keys();
        changed
    }

    fn task_mut(&mut self, deleted: bool, i: usize) -> &mut Task {
        if deleted {
            &mut self.deleted[i]
        } else {
            &mut self.tasks[i]
        }
    }

    /// The key a task had on another device, from the hash in its "key" clock: an older
    /// hubba drops the key itself but keeps the clock.
    fn recover_key(
        &self,
        t: &Task,
        prefix: Option<&str>,
        used: &HashSet<String>,
    ) -> Option<String> {
        let c = t.clocks.get(crate::sync::KEY)?;
        let fits = |k: &str| {
            !used.contains(&k.to_ascii_uppercase()) && crate::sync::value_hash(&json!(k)) == c.h
        };
        let legacy = format!("{FIRST_PREFIX}-{}", t.id);
        if fits(&legacy) {
            return Some(legacy);
        }
        let p = prefix?;
        let last = self.next_number(p) + self.tasks.len() as u64 + self.deleted.len() as u64;
        (1..=last).map(|n| format!("{p}-{n}")).find(|k| fits(k))
    }

    /// Mentions of a task's old keys in the descriptions, steps and (AI) notes of its board
    /// are changed to its key ("see T-115" → "see TFM-4"). Notes that became the same
    /// (the old text came back from a device that hadn't changed it yet) are kept once.
    fn follow_old_keys(&mut self) -> bool {
        let mut changed = false;
        let boards: Vec<String> = self.boards.keys().cloned().collect();
        for board in boards {
            let on = |t: &Task| t.tags.iter().any(|x| tag_key(x) == board);
            let map: Vec<(String, String)> = self
                .tasks
                .iter()
                .chain(&self.deleted)
                .filter(|t| on(t) && !t.key.is_empty())
                .flat_map(|t| t.was.iter().map(|w| (w.clone(), t.key.clone())))
                .filter(|(w, k)| w != k)
                .collect();
            if map.is_empty() {
                continue;
            }
            for t in self.tasks.iter_mut().chain(self.deleted.iter_mut()) {
                if !t.tags.iter().any(|x| tag_key(x) == board) {
                    continue;
                }
                for (old, new) in &map {
                    if let Some(d) = replace_key(&t.description, old, new) {
                        t.description = d;
                        changed = true;
                    }
                    changed |= t.rewrite_steps(|text| replace_key(text, old, new));
                    changed |= t.rewrite_ai_notes(|text| replace_key(text, old, new));
                    changed |= t.rewrite_short_notes(|text| replace_key(text, old, new));
                    for i in 0..t.notes.len() {
                        let n = &mut t.notes[i];
                        if let Some(x) = replace_key(&n.text, old, new) {
                            let before = note_hash(n);
                            n.text = x;
                            let after = note_hash(n);
                            t.note_hash_changed(before, after);
                            changed = true;
                        }
                    }
                }
                let before = t.notes.len();
                let mut seen = HashSet::new();
                t.notes
                    .retain(|n| seen.insert((n.at, n.author.clone(), n.text.clone())));
                changed |= t.notes.len() != before;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Note;
    use crate::sync::{merge, stamp, Me};
    use hubba_core::serde_json::{self, Value};

    fn me(id: &str) -> Me {
        Me {
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    fn note(at: i64, text: &str) -> Note {
        Note {
            at,
            author: "me".into(),
            text: text.into(),
            from_device: None,
        }
    }

    /// Data as an older hubba left it: one "T-" counter for all boards, no prefixes.
    /// hubba has T-1, T-2, T-4, T-6; "TFM Leaderboard" has T-3, T-5 (and T-7 in the
    /// trash), which mention each other and hubba's T-1.
    fn old_data() -> Board {
        let mut b = Board::default();
        b.create_board("hubba").unwrap();
        b.create_board("TFM Leaderboard").unwrap();
        for (title, board) in [
            ("App", "hubba"),
            ("Sync", "hubba"),
            ("Scores", "TFM Leaderboard"),
            ("Docs", "hubba"),
            ("Ranks", "TFM Leaderboard"),
            ("Tray", "hubba"),
            ("Old", "TFM Leaderboard"),
        ] {
            let t = b.create(title);
            t.tags = vec![board.into(), "issue".into()];
            t.created_at = t.id as i64;
        }
        b.get_mut(5).unwrap().description = "Needs T-3 first (and T-1 in hubba). Not T-30.".into();
        b.get_mut(3)
            .unwrap()
            .notes
            .push(note(100, "Split out T-5; see also T-7"));
        b.get_mut(2).unwrap().description = "Unrelated to T-3".into();
        b.remove(7);
        for d in b.boards.values_mut() {
            d.prefix.clear();
        }
        for t in b.tasks.iter_mut().chain(b.deleted.iter_mut()) {
            t.key.clear();
        }
        b
    }

    fn keys(b: &Board) -> Vec<(u64, String)> {
        let mut v: Vec<(u64, String)> = b
            .tasks
            .iter()
            .chain(&b.deleted)
            .map(|t| (t.id, t.key()))
            .collect();
        v.sort();
        v
    }

    fn texts(b: &Board) -> Vec<String> {
        let mut v: Vec<String> = b
            .tasks
            .iter()
            .chain(&b.deleted)
            .flat_map(|t| {
                std::iter::once(t.description.clone()).chain(t.notes.iter().map(|n| n.text.clone()))
            })
            .collect();
        v.sort();
        v
    }

    /// What an older hubba keeps of the data: it doesn't know keys or prefixes and
    /// drops them when it saves (but keeps every clock).
    fn through_old_hubba(b: &Board) -> Board {
        let mut v = serde_json::to_value(b).unwrap();
        for list in ["tasks", "deleted"] {
            for t in v[list].as_array_mut().into_iter().flatten() {
                let o = t.as_object_mut().unwrap();
                o.remove("key");
                o.remove("was");
            }
        }
        for d in v["boards"].as_object_mut().unwrap().values_mut() {
            d.as_object_mut().unwrap().remove("prefix");
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_new_key_is_not_written_into_web_addresses() {
        let text = "T-5: see (https://jira.se/T-5?a=T-5), T-5.";
        assert_eq!(
            replace_key(text, "T-5", "WEB-1").as_deref(),
            Some("WEB-1: see (https://jira.se/T-5?a=T-5), WEB-1.")
        );
        assert_eq!(replace_key("https://jira.se/T-5", "T-5", "WEB-1"), None);
        assert_eq!(replace_key("T-51 and XT-5", "T-5", "WEB-1"), None);
    }

    #[test]
    fn prefixes_from_names() {
        assert_eq!(derive_prefix("TFM Leaderboard"), "TFM");
        assert_eq!(derive_prefix("Home"), "HOME");
        assert_eq!(derive_prefix("hubba"), "HUBB");
        assert_eq!(derive_prefix("my side project"), "MSP");
        assert_eq!(derive_prefix("Ärenden"), "AREN");
        assert_eq!(derive_prefix("2025 plans"), "B2P");
        assert_eq!(derive_prefix("!!!"), "B");
        assert_eq!(clean_prefix(" web- "), Ok("WEB".into()));
        assert!(clean_prefix("").is_err());
        assert!(clean_prefix("1AB").is_err());
        assert!(clean_prefix("A-B").is_err());
        assert!(clean_prefix("ÅÄÖ").is_err());
        assert!(clean_prefix("ABCDEFGHI").is_err());
        assert_eq!(
            replace_key("T-3, T-30, XT-3, T-3.", "T-3", "TFM-1").unwrap(),
            "TFM-1, T-30, XT-3, TFM-1."
        );
        assert_eq!(replace_key("T-30", "T-3", "TFM-1"), None);
    }

    #[test]
    fn new_boards_get_their_own_unique_prefix() {
        let mut b = Board::default();
        b.create_board("hubba").unwrap();
        assert_eq!(
            b.prefix_of("hubba"),
            Some("T"),
            "hubba's first board keeps T"
        );
        b.create_board("Home").unwrap();
        assert_eq!(b.prefix_of("home"), Some("HOME"));
        b.create_board("Home stuff").unwrap();
        assert_eq!(b.prefix_of("home stuff"), Some("HS"));
        b.create_board("homework").unwrap();
        assert_eq!(b.prefix_of("homework"), Some("HOME2"), "HOME is taken");
        let e = b
            .create_board_with("Web", &[], false, Some("home"))
            .unwrap_err();
        assert!(e.contains("already uses"), "{e}");
        assert!(b.find_board("web").is_none(), "nothing made");
        let e = b
            .create_board_with("Web", &[], false, Some("1x"))
            .unwrap_err();
        assert!(e.contains("start with a letter"), "{e}");
        b.create_board_with("Web", &[], false, Some("site"))
            .unwrap();
        assert_eq!(b.prefix_of("web"), Some("SITE"));
        // Renamed: same prefix, so its tasks keep their keys.
        let t = b.create("Page");
        t.tags = vec!["Web".into()];
        let id = t.id;
        b.give_key(id);
        assert_eq!(b.get(id).unwrap().key(), "SITE-1");
        b.rename_board("web", "Website").unwrap();
        assert_eq!(b.prefix_of("website"), Some("SITE"));
        assert!(!b.settle_keys(), "nothing to do");
        assert_eq!(b.get(id).unwrap().key(), "SITE-1");
    }

    /// Filip's case: the old data is moved over once, nothing is lost, and the numbers
    /// of each board go on from their own highest.
    #[test]
    fn old_data_gets_one_prefix_per_board() {
        let mut b = old_data();
        let (tasks, notes) = (
            b.tasks.len(),
            b.tasks.iter().map(|t| t.notes.len()).sum::<usize>(),
        );
        assert!(b.settle_keys());
        assert_eq!(b.prefix_of("hubba"), Some("T"));
        assert_eq!(b.prefix_of("tfm leaderboard"), Some("TFM"));
        assert_eq!(
            keys(&b),
            [
                (1, "T-1".into()),
                (2, "T-2".into()),
                (3, "TFM-1".into()),
                (4, "T-4".into()),
                (5, "TFM-2".into()),
                (6, "T-6".into()),
                (7, "TFM-3".into()),
            ]
        );
        assert_eq!(b.get(3).unwrap().was, ["T-3"]);
        // Mentions on the TFM board follow; hubba's own T-1 and the unrelated T-30 don't.
        assert_eq!(
            b.get(5).unwrap().description,
            "Needs TFM-1 first (and T-1 in hubba). Not T-30."
        );
        assert_eq!(
            b.get(3).unwrap().notes[0].text,
            "Split out TFM-2; see also TFM-3"
        );
        assert_eq!(
            b.get(2).unwrap().description,
            "Unrelated to T-3",
            "another board's text stays"
        );
        assert_eq!(b.tasks.len(), tasks);
        assert_eq!(b.tasks.iter().map(|t| t.notes.len()).sum::<usize>(), notes);
        // Done once: nothing changes the second time.
        let before = serde_json::to_string(&b).unwrap();
        assert!(!b.settle_keys());
        assert_eq!(serde_json::to_string(&b).unwrap(), before);
        // New tasks go on from each board's own highest number (old keys count too).
        let t = b.create("Next");
        t.tags = vec!["hubba".into()];
        let id = t.id;
        b.give_key(id);
        assert_eq!(b.get(id).unwrap().key(), "T-8", "T-7 was used before");
        let t = b.create("Board");
        t.tags = vec!["TFM Leaderboard".into()];
        let id = t.id;
        b.give_key(id);
        assert_eq!(b.get(id).unwrap().key(), "TFM-4");
        assert_eq!(b.find_key("tfm-4").unwrap().title, "Board");
    }

    #[test]
    fn a_moved_task_is_numbered_on_its_new_board() {
        let mut b = old_data();
        b.settle_keys();
        // T-2 moves to TFM; a TFM task mentioned it.
        b.get_mut(5)
            .unwrap()
            .notes
            .push(note(200, "Blocked by T-2"));
        b.get_mut(2).unwrap().tags = vec!["TFM Leaderboard".into()];
        assert!(b.settle_keys());
        let t = b.get(2).unwrap();
        assert_eq!(
            (t.key(), t.was.clone()),
            ("TFM-4".into(), vec!["T-2".into()])
        );
        assert_eq!(b.get(5).unwrap().notes[0].text, "Blocked by TFM-4");
        assert!(!b.settle_keys());
        // Back again: a new number there too, never an old one.
        b.get_mut(2).unwrap().tags = vec!["hubba".into()];
        b.give_key(2);
        assert_eq!(b.get(2).unwrap().key(), "T-8");
        assert!(!b.settle_keys());
    }

    /// Two computers with the same old data update at the same time: both move it over
    /// the same way, and syncing finds no conflicts and loses nothing.
    #[test]
    fn two_devices_moving_over_at_once_agree() {
        let (ma, mb) = (me("a"), me("b"));
        let mut a = old_data();
        stamp(&mut a, &ma);
        let mut b = a.clone();
        stamp(&mut b, &mb);
        a.settle_keys();
        stamp(&mut a, &ma);
        b.settle_keys();
        stamp(&mut b, &mb);
        merge(&mut a, b.clone());
        stamp(&mut a, &ma);
        merge(&mut b, a.clone());
        stamp(&mut b, &mb);
        assert_eq!(keys(&a), keys(&b));
        assert_eq!(keys(&a)[2], (3, "TFM-1".into()));
        assert_eq!(texts(&a), texts(&b));
        assert!(a.open_conflicts(None).next().is_none(), "{:?}", a.conflicts);
        assert_eq!(a.get(3).unwrap().notes.len(), 1, "no note twice");
    }

    /// One computer has the new hubba, the other still the old one: keys survive the
    /// trip through the old one, old text from it doesn't come back twice, and a third
    /// (new) computer that only hears of the tasks through the old one gets the same keys.
    #[test]
    fn keys_survive_an_older_hubba_in_between() {
        let (ma, mo, mc) = (me("a"), me("old"), me("c"));
        let mut a = old_data();
        stamp(&mut a, &ma);
        // The old computer has the data from before.
        let mut old = a.clone();
        stamp(&mut old, &mo);
        a.settle_keys();
        stamp(&mut a, &ma);
        let t = a.create("New one");
        t.tags = vec!["TFM Leaderboard".into()];
        let id = t.id;
        a.give_key(id);
        stamp(&mut a, &ma);
        assert_eq!(a.get(id).unwrap().key(), "TFM-4");
        // An older hubba takes in a's board: it has no idea of keys.
        let from_a = through_old_hubba(&a);
        // (What an older hubba's merge does is close enough to "take it whole": it
        // keeps the clocks and drops the fields it doesn't know.)
        old = through_old_hubba(&{
            let mut x = old.clone();
            merge(&mut x, from_a.clone());
            x
        });
        // a hears back from the old computer, which still has the old notes too.
        let mut back = through_old_hubba(&old);
        back.get_mut(3)
            .unwrap()
            .notes
            .push(note(100, "Split out T-5; see also T-7"));
        merge(&mut a, back);
        stamp(&mut a, &ma);
        assert_eq!(a.get(id).unwrap().key(), "TFM-4");
        assert_eq!(a.get(3).unwrap().key(), "TFM-1");
        assert_eq!(
            a.get(3).unwrap().notes.len(),
            1,
            "the old text is kept once"
        );
        assert_eq!(
            a.get(3).unwrap().notes[0].text,
            "Split out TFM-2; see also TFM-3"
        );
        // A new computer that only meets the old one.
        let mut c = Board::default();
        merge(&mut c, through_old_hubba(&a));
        stamp(&mut c, &mc);
        assert_eq!(keys(&c), keys(&a), "keys found again from their clocks");
        assert_eq!(c.prefix_of("tfm leaderboard"), Some("TFM"));
        merge(&mut a, c.clone());
        assert!(a.open_conflicts(None).next().is_none(), "{:?}", a.conflicts);
    }

    /// Two computers make a task on the same board before they sync: both are kept,
    /// the one made later gets the next number, on both computers.
    #[test]
    fn the_same_key_made_twice_is_told_apart() {
        let (ma, mb) = (me("a"), me("b"));
        let mut a = old_data();
        a.settle_keys();
        stamp(&mut a, &ma);
        let mut b = a.clone();
        stamp(&mut b, &mb);
        for (x, title, at) in [(&mut a, "From A", 1000), (&mut b, "From B", 2000)] {
            let t = x.create(title);
            t.tags = vec!["TFM Leaderboard".into()];
            t.created_at = at;
            let id = t.id;
            x.give_key(id);
            assert_eq!(x.get(id).unwrap().key(), "TFM-4");
        }
        stamp(&mut a, &ma);
        stamp(&mut b, &mb);
        for _ in 0..3 {
            merge(&mut a, b.clone());
            stamp(&mut a, &ma);
            merge(&mut b, a.clone());
            stamp(&mut b, &mb);
        }
        let key = |x: &Board, title: &str| x.tasks.iter().find(|t| t.title == title).unwrap().key();
        for x in [&a, &b] {
            assert_eq!(key(x, "From A"), "TFM-4", "made first, keeps it");
            assert_eq!(key(x, "From B"), "TFM-5");
        }
        assert!(a.open_conflicts(None).next().is_none(), "{:?}", a.conflicts);
        assert_eq!(a.tasks.len(), b.tasks.len());
    }

    /// Two computers make a board with the same prefix before they sync: one keeps it,
    /// the other gets another one, the same on both computers.
    #[test]
    fn the_same_prefix_made_twice_is_told_apart() {
        let (ma, mb) = (me("a"), me("b"));
        let mut a = old_data();
        a.settle_keys();
        let mut b = a.clone();
        a.create_board_with("Web", &[], false, Some("WEB")).unwrap();
        b.create_board_with("Website", &[], false, Some("WEB"))
            .unwrap();
        stamp(&mut a, &ma);
        stamp(&mut b, &mb);
        merge(&mut a, b.clone());
        merge(&mut b, a.clone());
        assert_eq!(a.prefix_of("web"), Some("WEB"));
        assert_eq!(a.prefix_of("website"), Some("WEBS"));
        assert_eq!(b.prefix_of("web"), Some("WEB"));
        assert_eq!(b.prefix_of("website"), Some("WEBS"));
    }

    /// An older hubba renames a board (newer than the prefix): the prefix comes back
    /// from its tasks' keys, so nothing is renumbered.
    #[test]
    fn a_board_from_an_older_hubba_finds_its_prefix_again() {
        let mut a = old_data();
        a.settle_keys();
        let mut old = through_old_hubba(&a);
        let d = old.boards.get_mut("tfm leaderboard").unwrap();
        d.at += 10;
        merge(&mut a, old);
        assert_eq!(a.prefix_of("tfm leaderboard"), Some("TFM"));
        assert_eq!(keys(&a)[2], (3, "TFM-1".into()));
        let v: Value = serde_json::to_value(&a).unwrap();
        assert_eq!(v["boards"]["hubba"]["prefix"], "T");
    }
}
