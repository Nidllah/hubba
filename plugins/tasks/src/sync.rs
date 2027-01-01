//! Keeping the task board the same on every paired device.
//!
//! The rules (decided with Filip):
//!
//! - Every task has a `uid` that is the same everywhere, and each field (title,
//!   description, status, priority, tags, number) remembers when and where it was last
//!   changed ([`Clock`]).
//! - A field changed on one device: the change is taken everywhere.
//! - The same field changed on two devices before they could sync: the newest change is
//!   applied, and a [`Conflict`] keeps both versions until someone picks one.
//! - Tasks made on two devices are never a conflict: both are kept. If both got the same
//!   number, the later one gets the next free number.
//! - Deleted on one device but changed on another: the task is kept, with a conflict.
//! - Archived or not: the newest choice wins (no conflict), but a task whose status was
//!   changed by someone who hadn't seen it archived comes back to the board.
//! - Notes are only ever added, so they are simply combined. A shorter text for one is kept
//!   beside it (`short_notes.rs`), and the newest wins.
//! - Steps and AI notes are combined, and each one is merged on its own (see `entries.rs`).
//! - Pictures are combined too; for each picture the newest add/remove wins.
//! - Tag colours: the newest choice wins (no conflict; it's only a colour).
//! - Boards (create, rename, remove, their own tags and settings): the newest change
//!   wins. Tag presets too.
//!
//! [`stamp`] records local changes (it compares each field with the hash in its clock, so
//! it also catches changes made by agents through `hubba mcp`). [`merge`] takes in
//! another device's board. Both are pure functions on [`Board`], so they are easy to test.

use std::collections::{HashMap, HashSet};

use hubba_core::serde_json::{self, json, Value};
use hubba_core::sync::{
    compare, covers, hash64, join, json_hash64, new_uid, Causality, Clock, VersionVector,
};
use hubba_core::time::now_unix;

use crate::model::{Board, Conflict, Note, Task, Version};

/// Name of the synced document.
pub const DOC: &str = "tasks";
/// Fields with their own clock. "id" is the task's number inside hubba, "key" its key on
/// its board ("TFM-5", see `keys.rs`).
pub const FIELDS: [&str; 7] = [
    "title",
    "description",
    "status",
    "priority",
    "tags",
    "id",
    KEY,
];
/// The field with the task's key on its board. An older hubba doesn't know it: it drops
/// the value but keeps its clock (see [`crate::keys`]).
pub const KEY: &str = "key";

/// The field for "in the archive" (T-159). Kept apart from [`FIELDS`]: a task that was
/// never archived has no clock for it. Like [`KEY`], an older hubba drops the value but
/// keeps the clock.
pub const ARCHIVED: &str = "archived";

/// Fields that aren't the task's contents (its numbers, archived or not): two devices
/// disagreeing is not worth asking about (the newest wins), and changing one is not an
/// edit that brings a deleted task back.
fn is_quiet(field: &str) -> bool {
    field == "id" || field == KEY || field == ARCHIVED
}
/// Pseudo-field for "this task is deleted".
pub const DELETED: &str = "deleted";

/// This device, for clocks.
#[derive(Clone, Debug)]
pub struct Me {
    pub id: String,
    pub name: String,
}

pub fn get(t: &Task, field: &str) -> Value {
    match field {
        "title" => json!(t.title),
        "description" => json!(t.description),
        "status" => json!(t.status),
        "priority" => json!(t.priority),
        "tags" => json!(t.tags),
        "id" => json!(t.id),
        KEY => json!(t.key),
        ARCHIVED => json!(t.archived == Some(true)),
        _ => Value::Null,
    }
}

pub fn set(t: &mut Task, field: &str, v: &Value) {
    match field {
        "title" => {
            if let Some(s) = v.as_str() {
                s.clone_into(&mut t.title);
            }
        }
        "description" => {
            if let Some(s) = v.as_str() {
                s.clone_into(&mut t.description);
            }
        }
        "status" => {
            if let Ok(s) = serde_json::from_value(v.clone()) {
                t.status = s;
            }
        }
        "priority" => {
            if let Ok(p) = serde_json::from_value(v.clone()) {
                t.priority = p;
            }
        }
        "tags" => {
            if let Ok(tags) = serde_json::from_value(v.clone()) {
                t.tags = tags;
            }
        }
        "id" => {
            if let Some(n) = v.as_u64() {
                t.id = n;
            }
        }
        KEY => {
            if let Some(s) = v.as_str() {
                s.clone_into(&mut t.key);
            }
        }
        ARCHIVED => t.archived = v.as_bool(),
        _ => {}
    }
}

pub(crate) fn value_hash(v: &Value) -> u64 {
    json_hash64(v)
}

/// The [`value_hash`] of a field ([`get`]). Every save asks for all of them, so it makes no
/// copy of the text.
fn field_hash(t: &Task, field: &str) -> u64 {
    match field {
        "title" => json_hash64(&t.title),
        "description" => json_hash64(&t.description),
        "status" => json_hash64(&t.status),
        "priority" => json_hash64(&t.priority),
        "tags" => json_hash64(&t.tags),
        "id" => json_hash64(&t.id),
        KEY => json_hash64(&t.key),
        _ => value_hash(&get(t, field)),
    }
}

fn deleted_clock(t: &Task) -> Clock {
    t.clocks.get(DELETED).cloned().unwrap_or_else(|| Clock {
        h: value_hash(&json!(false)),
        ..Clock::default()
    })
}

fn all_clocks(t: &Task) -> VersionVector {
    t.clocks
        .values()
        .fold(VersionVector::new(), |acc, c| join(&acc, &c.vv))
}

/// What the clock of [`ARCHIVED`] holds for a task in the archive.
pub fn archived_hash() -> u64 {
    value_hash(&json!(true))
}

/// An older hubba dropped whether the task is archived but kept its clock, whose hash
/// says which it was. Without this, passing through such a device would look like
/// someone took the task out of the archive.
fn recover_archived(t: &mut Task) {
    if t.archived.is_none() {
        if let Some(c) = t.clocks.get(ARCHIVED) {
            t.archived = Some(c.h == archived_hash());
        }
    }
}

/// Stamp a change of [`Task::archived`], after the other fields. Archiving has seen every
/// change made to the task so far; if its status was changed since (here, or on a device
/// that hadn't heard of it or is too old to know archives), the task comes back.
fn stamp_archived(t: &mut Task, me: &Me, now: i64, counter: &mut u64) -> bool {
    recover_archived(t);
    if t.archived.is_none() {
        return false;
    }
    let old = t.clocks.get(ARCHIVED);
    let hash = |t: &Task| value_hash(&get(t, ARCHIVED));
    if let Some(c) = old.filter(|c| c.h == hash(t)) {
        let seen = t.clocks.get("status").is_none_or(|s| covers(&c.vv, &s.vv));
        if t.archived != Some(true) || seen {
            return false;
        }
        t.archived = Some(false);
    }
    *counter += 1;
    let mut vv = all_clocks(t);
    vv.insert(me.id.clone(), *counter);
    let clock = Clock {
        vv,
        at: old.map_or(now, |c| now.max(c.at)),
        by: me.id.clone(),
        name: me.name.clone(),
        h: hash(t),
    };
    t.clocks.insert(ARCHIVED.to_owned(), clock);
    true
}

fn conflict_id(uid: &str, field: &str, a: u64, b: u64) -> String {
    let (lo, hi) = (a.min(b), a.max(b));
    format!(
        "{:016x}",
        hash64(format!("{uid}/{field}/{lo}/{hi}").as_bytes())
    )
}

/// Record local changes: give new tasks a uid and bump the clock of every field whose
/// value changed since it was last stamped. Returns `true` if anything changed.
pub fn stamp(b: &mut Board, me: &Me) -> bool {
    stamp_at(b, me, now_unix())
}

fn stamp_at(b: &mut Board, me: &Me, now: i64) -> bool {
    let mut counter = b
        .tasks
        .iter()
        .chain(&b.deleted)
        .flat_map(|t| t.clocks.values())
        .filter_map(|c| c.vv.get(&me.id).copied())
        .max()
        .unwrap_or(0)
        // This device may have shared higher ones and forgotten it: its file was broken and
        // an old version took its place, or the whole computer was put back from a backup.
        // With numbers it used before, its next changes would look older than those.
        .max(u64::try_from(now).unwrap_or(0));
    let (alive, deleted_hash) = (value_hash(&json!(false)), value_hash(&json!(true)));
    let mut changed = false;
    let live = b.tasks.iter_mut().map(|t| (t, false));
    let gone = b.deleted.iter_mut().map(|t| (t, true));
    for (t, deleted) in live.chain(gone) {
        if t.uid.is_empty() {
            t.uid = new_uid();
            changed = true;
        }
        for f in FIELDS {
            let h = field_hash(t, f);
            let old = t.clocks.get(f);
            if old.is_some_and(|c| c.h == h) {
                continue;
            }
            counter += 1;
            let mut vv = old.map_or_default(|c| c.vv.clone());
            vv.insert(me.id.clone(), counter);
            // `updated_at` is when the person made the change; fall back to now if it
            // wasn't moved (e.g. a task renumbered by sync).
            let at = match old {
                Some(c) if t.updated_at <= c.at => now.max(c.at),
                _ => t.updated_at,
            };
            let clock = Clock {
                vv,
                at,
                by: me.id.clone(),
                name: me.name.clone(),
                h,
            };
            t.clocks.insert(f.to_owned(), clock);
            changed = true;
        }
        changed |= stamp_archived(t, me, now, &mut counter);
        let h = if deleted { deleted_hash } else { alive };
        let known = t.clocks.get(DELETED).map_or(alive, |c| c.h);
        if known != h {
            // A deletion has seen every change made to the task so far; a change it
            // hasn't seen (made elsewhere at the same time) turns it into a conflict.
            counter += 1;
            let mut vv = all_clocks(t);
            vv.insert(me.id.clone(), counter);
            let clock = Clock {
                vv,
                at: now,
                by: me.id.clone(),
                name: me.name.clone(),
                h,
            };
            t.clocks.insert(DELETED.to_owned(), clock);
            changed = true;
        }
    }
    // Conflicts of tasks that are gone need no answer any more.
    let gone: HashSet<&str> = b.deleted.iter().map(|t| t.uid.as_str()).collect();
    for c in &mut b.conflicts {
        if !c.resolved && gone.contains(c.task.as_str()) {
            c.resolved = true;
            changed = true;
        }
    }
    changed
}

/// Text in a board that just arrived from `device`: every note is marked with where it
/// came from (T-154), and every step and AI note. Fields need no mark, their [`Clock`] says it.
pub fn mark_arrived(b: &mut Board, device: &str) {
    for t in b.tasks.iter_mut().chain(&mut b.deleted) {
        for n in &mut t.notes {
            n.from_device = Some(device.to_owned());
        }
        for s in t.clocks.entries_mut() {
            s.from_device = Some(device.to_owned());
        }
    }
}

/// The board as it is shared: without the marks from [`mark_arrived`], which are only
/// true on this device. (Every device has the same data then, and the same hash.)
pub fn to_share(b: &Board) -> serde_json::Result<String> {
    let marked = |t: &Task| {
        t.notes.iter().any(|n| n.from_device.is_some())
            || t.clocks.entries().any(|s| s.from_device.is_some())
    };
    if !b.tasks.iter().chain(&b.deleted).any(marked) {
        return serde_json::to_string(b);
    }
    let mut b = b.clone();
    for t in b.tasks.iter_mut().chain(&mut b.deleted) {
        for n in &mut t.notes {
            n.from_device = None;
        }
        for s in t.clocks.entries_mut() {
            s.from_device = None;
        }
    }
    serde_json::to_string(&b)
}

/// The fields of a task whose value was last changed on another device than `me` (a
/// replica id), with that device's name. A value changed here since the last [`stamp`]
/// is ours, whatever its clock says.
pub fn from_others<'t>(t: &'t Task, me: &str) -> Vec<(&'static str, &'t str)> {
    FIELDS
        .into_iter()
        .filter(|f| !is_quiet(f))
        .filter_map(|f| {
            let c = t.clocks.get(f)?;
            (c.by != me && c.h == field_hash(t, f)).then_some((f, c.name.as_str()))
        })
        .collect()
}

/// Take in another device's board. Returns `true` if `local` changed.
/// Run [`stamp`] on `local` first, and again afterwards (renumbered tasks).
pub fn merge(local: &mut Board, remote: Board) -> bool {
    let mut changed = false;
    let mut all: Vec<(Task, bool)> = std::mem::take(&mut local.tasks)
        .into_iter()
        .map(|t| (t, false))
        .chain(
            std::mem::take(&mut local.deleted)
                .into_iter()
                .map(|t| (t, true)),
        )
        .collect();
    let mut pos: HashMap<String, usize> = all
        .iter()
        .enumerate()
        .filter(|(_, (t, _))| !t.uid.is_empty())
        .map(|(i, (t, _))| (t.uid.clone(), i))
        .collect();
    let mut found = Vec::new();
    let theirs = remote.tasks.into_iter().map(|t| (t, false));
    let theirs_gone = remote.deleted.into_iter().map(|t| (t, true));
    for (mut rt, rdel) in theirs.chain(theirs_gone) {
        if rt.uid.is_empty() {
            continue;
        }
        recover_archived(&mut rt);
        match pos.get(&rt.uid) {
            None => {
                pos.insert(rt.uid.clone(), all.len());
                all.push((rt, rdel));
                changed = true;
            }
            Some(&i) => {
                let (lt, ldel) = &mut all[i];
                changed |= merge_task(lt, ldel, &rt, rdel, &mut found);
            }
        }
    }
    for c in remote.conflicts.into_iter().chain(found) {
        match local.conflicts.iter_mut().find(|x| x.id == c.id) {
            Some(x) => {
                if c.resolved && !x.resolved {
                    x.resolved = true;
                    changed = true;
                }
                if x.outcome.is_none() && c.outcome.is_some() {
                    x.outcome = c.outcome;
                    changed = true;
                }
            }
            None => {
                local.conflicts.push(c);
                changed = true;
            }
        }
    }
    for (tag, rc) in remote.tag_colors {
        let newer = match local.tag_colors.get(&tag) {
            None => true,
            // Same second on two devices: pick the same one everywhere.
            Some(lc) => (rc.at, rc.color) > (lc.at, lc.color),
        };
        if newer {
            local.tag_colors.insert(tag, rc);
            changed = true;
        }
    }
    for (key, rp) in remote.tag_presets {
        let newer = match local.tag_presets.get(&key) {
            None => true,
            Some(lp) => (rp.at, rp.removed, whole(&rp)) > (lp.at, lp.removed, whole(lp)),
        };
        if newer {
            local.tag_presets.insert(key, rp);
            changed = true;
        }
    }
    if remote.trash_emptied > local.trash_emptied {
        local.trash_emptied = remote.trash_emptied;
        changed = true;
    }
    for (key, rb) in remote.boards {
        let newer = match local.boards.get(&key) {
            None => true,
            // Same time on two devices (both gave an old board its prefix, or both changed
            // it in the same second): pick the same one everywhere. A board from an older
            // hubba has no prefix: never newer at the same time.
            Some(lb) => {
                (rb.at, rb.removed, &rb.prefix, whole(&rb))
                    > (lb.at, lb.removed, &lb.prefix, whole(lb))
            }
        };
        if newer {
            local.boards.insert(key, rb);
            changed = true;
        }
    }
    changed |= renumber(&mut all);
    for (t, deleted) in all {
        if deleted {
            local.deleted.push(t);
        } else {
            local.tasks.push(t);
        }
    }
    local.next_id = local.next_id.max(local.max_id());
    // Keys made on two devices at once, keys an older hubba dropped, boards without a
    // prefix: see `keys.rs`.
    changed |= local.settle_keys();
    changed
}

/// Everything in it, as text: to choose between two that were changed at the same time, so
/// that every device ends up with the same one.
fn whole(v: &impl serde::Serialize) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

fn merge_task(
    lt: &mut Task,
    ldel: &mut bool,
    rt: &Task,
    rdel: bool,
    found: &mut Vec<Conflict>,
) -> bool {
    let mut changed = false;
    for f in FIELDS.into_iter().chain([ARCHIVED]) {
        let Some(r) = rt.clocks.get(f) else { continue };
        let Some(l) = lt.clocks.get(f).cloned() else {
            set(lt, f, &get(rt, f));
            lt.clocks.insert(f.to_owned(), r.clone());
            changed = true;
            continue;
        };
        match compare(&l.vv, &r.vv) {
            // One history, two values: before hubba's own processes took turns (T-204), a
            // change could be undone on one device after it was shared, and the next one
            // there got the same number. Settle it like any change made on two devices.
            Causality::Same if l.h != r.h => {
                let remote_wins = r.wins_over(&l);
                note_conflict(lt, rt, f, (&l, r), remote_wins, found);
                if remote_wins {
                    set(lt, f, &get(rt, f));
                    lt.clocks.insert(f.to_owned(), r.clone());
                    changed = true;
                }
            }
            Causality::Same | Causality::After => {}
            Causality::Before => {
                set(lt, f, &get(rt, f));
                lt.clocks.insert(f.to_owned(), r.clone());
                changed = true;
            }
            Causality::Concurrent => {
                let remote_wins = r.wins_over(&l);
                let mut clock = if remote_wins { r.clone() } else { l.clone() };
                clock.vv = join(&l.vv, &r.vv);
                if l.h != r.h {
                    note_conflict(lt, rt, f, (&l, r), remote_wins, found);
                    if remote_wins {
                        set(lt, f, &get(rt, f));
                    }
                }
                lt.clocks.insert(f.to_owned(), clock);
                changed = true;
            }
        }
    }

    changed |= lt.clocks.merge_lists(&rt.clocks);

    // Pictures: per picture, the newest add or remove wins (a removal wins a tie).
    for r in &rt.pictures {
        match lt.pictures.iter_mut().find(|x| x.id == r.id) {
            None => {
                lt.pictures.push(r.clone());
                lt.pictures.sort_by_key(|i| i.at);
                changed = true;
            }
            Some(l) => {
                if (r.at, r.removed) > (l.at, l.removed) {
                    *l = r.clone();
                    changed = true;
                }
            }
        }
    }

    // Old keys are only ever added.
    for w in &rt.was {
        if !lt.was.contains(w) {
            lt.was.push(w.clone());
            changed = true;
        }
    }

    // Notes taken back with "Undo" (T-172) go on every device, and don't come back from
    // one that still has them.
    for h in &rt.taken_back {
        if lt.taken_back.insert(*h) {
            lt.notes.retain(|n| note_hash(n) != *h);
            changed = true;
        }
    }
    let gone = |n: &Note| !lt.taken_back.is_empty() && lt.taken_back.contains(&note_hash(n));
    for n in &rt.notes {
        if !lt.notes.iter().any(|x| same_note(x, n)) && !gone(n) {
            lt.notes.push(n.clone());
            lt.notes.sort_by_key(|n| n.at);
            changed = true;
        }
    }
    if rt.created_at < lt.created_at {
        lt.created_at = rt.created_at;
        changed = true;
    }
    if rt.updated_at > lt.updated_at {
        lt.updated_at = rt.updated_at;
        changed = true;
    }

    // Deleted or not.
    let (lc, rc) = (deleted_clock(lt), deleted_clock(rt));
    match compare(&lc.vv, &rc.vv) {
        // Both have seen the same changes but settled them in another order: two devices
        // deleted the task while a third changed it. Kept, like below, or it would be
        // deleted on one device and on the board of another for good.
        Causality::Same if *ldel && !rdel => {
            *ldel = false;
            lt.clocks.insert(DELETED.to_owned(), rc);
            changed = true;
        }
        Causality::Same | Causality::After => {}
        Causality::Before => {
            *ldel = rdel;
            lt.clocks.insert(DELETED.to_owned(), rc);
            changed = true;
        }
        Causality::Concurrent => {
            let mut c = if rc.wins_over(&lc) {
                rc.clone()
            } else {
                lc.clone()
            };
            c.vv = join(&lc.vv, &rc.vv);
            if lc.h == rc.h {
                *ldel = rdel;
            } else {
                // Deleted on one side, brought back on the other: keep it.
                c.h = value_hash(&json!(false));
                *ldel = false;
            }
            lt.clocks.insert(DELETED.to_owned(), c);
            changed = true;
        }
    }
    if *ldel {
        let d = deleted_clock(lt);
        let unseen = FIELDS
            .iter()
            .filter(|f| !is_quiet(f))
            .filter_map(|f| lt.clocks.get(*f))
            .filter(|c| !covers(&d.vv, &c.vv))
            .max_by(|a, b| (a.at, &a.by).cmp(&(b.at, &b.by)))
            .cloned();
        if let Some(e) = unseen {
            // Someone changed the task while someone else deleted it: keep it and ask.
            let restored = Clock {
                vv: all_clocks(lt),
                at: d.at.max(e.at),
                by: d.by.clone(),
                name: d.name.clone(),
                h: value_hash(&json!(false)),
            };
            lt.clocks.insert(DELETED.to_owned(), restored);
            *ldel = false;
            found.push(Conflict {
                id: conflict_id(&lt.uid, DELETED, d.at as u64, hash64(d.by.as_bytes())),
                task: lt.uid.clone(),
                field: DELETED.to_owned(),
                versions: [version(json!("changed"), &e), version(json!("deleted"), &d)],
                resolved: false,
                outcome: None,
            });
            changed = true;
        }
    }
    changed
}

/// Field `f` was changed on two devices at once (`clocks`: here, there): keep both versions
/// until someone picks one. Not worth asking about for some fields: the newest wins.
fn note_conflict(
    lt: &Task,
    rt: &Task,
    f: &str,
    (l, r): (&Clock, &Clock),
    remote_wins: bool,
    found: &mut Vec<Conflict>,
) {
    if is_quiet(f) {
        return;
    }
    let (ours, theirs) = (version(get(lt, f), l), version(get(rt, f), r));
    found.push(Conflict {
        id: conflict_id(&lt.uid, f, l.h, r.h),
        task: lt.uid.clone(),
        field: f.to_owned(),
        versions: if remote_wins {
            [theirs, ours]
        } else {
            [ours, theirs]
        },
        resolved: false,
        outcome: None,
    });
}

/// Who wrote a value that no device has stamped: something else than the window changed the
/// file on this computer.
pub const AN_AI: &str = "An AI";

/// A field as it is now, and who wrote it: another device than `me`, or [`AN_AI`].
pub fn written(t: &Task, field: &str, me: &str) -> Version {
    let other = from_others(t, me).into_iter().find(|(f, _)| *f == field);
    Version {
        value: get(t, field),
        at: now_unix(),
        name: other.map_or(AN_AI, |(_, name)| name).to_owned(),
    }
}

/// `theirs` was written in a field while the person on this device (`name`) was writing in
/// it, who has not seen it: keep both until someone picks one. Theirs is not in use.
pub fn overlap(t: &Task, field: &str, name: &str, theirs: Version) -> Option<Conflict> {
    let ours = Version {
        value: get(t, field),
        at: now_unix(),
        name: name.to_owned(),
    };
    (ours.value != theirs.value && !t.uid.is_empty()).then(|| Conflict {
        id: conflict_id(
            &t.uid,
            field,
            value_hash(&ours.value),
            value_hash(&theirs.value),
        ),
        task: t.uid.clone(),
        field: field.to_owned(),
        versions: [ours, theirs],
        resolved: false,
        outcome: None,
    })
}

/// Which numbers ([`Task::id`]) [`merge`] changed, old to new: `before` is [`numbers`] from
/// just before it.
pub fn renumbered(before: &HashMap<String, u64>, b: &Board) -> HashMap<u64, u64> {
    b.tasks
        .iter()
        .chain(&b.deleted)
        .filter_map(|t| Some((*before.get(&t.uid)?, t.id)))
        .filter(|(old, new)| old != new)
        .collect()
}

/// Every task's number, by uid.
pub fn numbers(b: &Board) -> HashMap<String, u64> {
    let all = b.tasks.iter().chain(&b.deleted);
    all.map(|t| (t.uid.clone(), t.id)).collect()
}

fn version(value: Value, c: &Clock) -> Version {
    Version {
        value,
        at: c.at,
        name: c.name.clone(),
    }
}

fn same_note(a: &Note, b: &Note) -> bool {
    a.at == b.at && a.author == b.author && a.text == b.text
}

/// The same for the same note on every device (see [`same_note`]).
pub fn note_hash(n: &Note) -> u64 {
    hash64(format!("{}\n{}\n{}", n.at, n.author, n.text).as_bytes())
}

/// Two tasks with the same number: the one made later gets the next free number.
fn renumber(all: &mut [(Task, bool)]) -> bool {
    let mut changed = false;
    loop {
        let mut seen: HashMap<u64, usize> = HashMap::new();
        let mut clash = None;
        for (i, (t, _)) in all.iter().enumerate() {
            if let Some(&j) = seen.get(&t.id) {
                clash = Some((i, j));
                break;
            }
            seen.insert(t.id, i);
        }
        let Some((i, j)) = clash else { break };
        let key = |k: usize| (all[k].0.created_at, all[k].0.uid.clone());
        let later = if key(i) > key(j) { i } else { j };
        let next = all.iter().map(|(t, _)| t.id).max().unwrap_or(0) + 1;
        all[later].0.id = next;
        changed = true;
    }
    changed
}

// ---------------------------------------------------------------------------------------
// Answering conflicts

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The version in use now (the newest). For a delete conflict: keep the task.
    Current,
    /// The other version. For a delete conflict: delete the task.
    Other,
    /// Keep both: the other version becomes a new task.
    Both,
}

impl Keep {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "current" | "this" | "newest" | "applied" => Some(Keep::Current),
            "other" | "older" => Some(Keep::Other),
            "both" => Some(Keep::Both),
            _ => None,
        }
    }
}

/// Settle every open conflict of the task with this number. Returns a short summary.
/// `by`: who settled it, shown later (a device name, or "an agent").
pub fn resolve(b: &mut Board, id: u64, keep: Keep, by: &str) -> Result<String, String> {
    let t = b.get(id).ok_or("no such task")?.clone();
    let open: Vec<Conflict> = b.open_conflicts(Some(&t.uid)).cloned().collect();
    if open.is_empty() {
        return Err(format!("{} has no conflicts", t.key()));
    }
    let deleted = open.iter().any(|c| c.field == DELETED);
    let summary = match (keep, deleted) {
        (Keep::Other, true) => {
            b.remove(id);
            format!("Deleted {}", t.key())
        }
        (_, true) | (Keep::Current, false) => format!("Kept {} as it is", t.key()),
        (Keep::Other, false) => {
            if let Some(task) = b.get_mut(id) {
                for c in &open {
                    set(task, &c.field, &c.versions[1].value);
                }
                task.touch();
            }
            format!("{} now has the other version", t.key())
        }
        (Keep::Both, false) => {
            let mut copy = t.clone();
            for c in &open {
                set(&mut copy, &c.field, &c.versions[1].value);
            }
            let from = &open[0].versions[1].name;
            let new = b.create(&copy.title);
            new.description = copy.description;
            new.status = copy.status;
            new.priority = copy.priority;
            new.tags = copy.tags;
            new.notes.push(Note {
                at: now_unix(),
                author: "hubba".into(),
                text: format!(
                    "The other version of {} (from {from}), kept when both were edited at the same time.",
                    t.key()
                ),
                from_device: None,
            });
            let id = new.id;
            b.give_key(id);
            let key = b.get(id).map_or_default(Task::key);
            format!("Kept both: the other version is now {key}")
        }
    };
    let outcome = crate::model::Outcome {
        at: now_unix(),
        name: by.to_owned(),
        how: summary.clone(),
    };
    for c in &mut b.conflicts {
        if c.task == t.uid && !c.resolved {
            c.resolved = true;
            c.outcome = Some(outcome.clone());
        }
    }
    Ok(summary)
}

/// What [`undo_resolve`] needs to take an answer back.
#[derive(Clone, Debug)]
pub struct Settled {
    /// The task's number.
    pub id: u64,
    /// The new task, if both were kept.
    pub copy: Option<u64>,
    /// The questions, as they were.
    open: Vec<Conflict>,
    /// The fields asked about, as they were.
    was: Vec<(String, Value)>,
}

/// [`resolve`] for a person, who can take it back. Also returns what to tell them.
pub fn settle(b: &mut Board, id: u64, keep: Keep, by: &str) -> Result<(String, Settled), String> {
    let t = b.get(id).ok_or("no such task")?;
    let open: Vec<Conflict> = b.open_conflicts(Some(&t.uid)).cloned().collect();
    let fields = open.iter().filter(|c| c.field != DELETED);
    let was = fields
        .map(|c| (c.field.clone(), get(t, &c.field)))
        .collect();
    let newest = b.tasks.iter().map(|t| t.id).max();
    let mut text = resolve(b, id, keep, by)?;
    let copy = b.tasks.iter().find(|t| Some(t.id) > newest);
    if let Some(copy) = copy {
        text = format!("Kept both, the copy is {}", copy.key());
    }
    let copy = copy.map(|t| t.id);
    let settled = Settled {
        id,
        copy,
        open,
        was,
    };
    Ok((text, settled))
}

/// Take back [`settle`]: the task is as it was, and the question is open again. It is asked
/// as a new question, because other devices may know already that the old one was answered.
pub fn undo_resolve(b: &mut Board, s: &Settled) {
    if let Some(copy) = s.copy {
        b.remove(copy);
    }
    if b.get(s.id).is_none() {
        b.restore(s.id);
    }
    let Some(t) = b.get_mut(s.id) else { return };
    for (field, value) in &s.was {
        let picked = s.open.iter().find(|c| c.field == *field);
        // Not what has been written there since.
        if picked.is_some_and(|c| get(t, field) == c.versions[1].value) {
            set(t, field, value);
        }
    }
    t.touch();
    let now = now_unix();
    for c in &s.open {
        b.conflicts.push(Conflict {
            id: conflict_id(&c.task, &c.field, hash64(c.id.as_bytes()), now as u64),
            ..c.clone()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;

    fn me(id: &str) -> Me {
        Me {
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    /// Two devices exchange boards until nothing changes (like the real link does).
    fn sync(a: &mut Board, ma: &Me, b: &mut Board, mb: &Me) {
        for _ in 0..5 {
            stamp(a, ma);
            stamp(b, mb);
            let ca = merge(a, b.clone());
            stamp(a, ma);
            let cb = merge(b, a.clone());
            stamp(b, mb);
            if !ca && !cb {
                break;
            }
        }
        let strip = |x: &Board| {
            let mut v: Vec<String> = x
                .tasks
                .iter()
                .map(|t| format!("{} {} {:?} {}", t.id, t.title, t.status, t.notes.len()))
                .collect();
            v.sort();
            v
        };
        assert_eq!(strip(a), strip(b), "both devices end up the same");
    }

    /// Every task on every device has these hashes in its clocks: another one would look
    /// like a change of every field.
    #[test]
    fn a_hash_is_that_of_the_json_text() {
        let mut b = Board::default();
        let t = b.create("Quote \" slash \\ tab \t null \0 åäö 🙂");
        t.description = "line\nline\r\n".repeat(50);
        t.tags = vec!["a".into(), "ö \"b\"".into()];
        t.key = "WEB-3".into();
        t.archived = Some(true);
        for f in FIELDS.into_iter().chain([ARCHIVED]) {
            let text = get(t, f).to_string();
            assert_eq!(field_hash(t, f), hash64(text.as_bytes()), "{f}");
            assert_eq!(value_hash(&get(t, f)), hash64(text.as_bytes()), "{f}");
        }
    }

    /// The board went back to an old version of its file, after several changes were shared.
    /// What was written next had a lower number than those, and was thrown away.
    #[test]
    fn a_change_after_going_back_to_an_old_file_is_not_older() {
        let (ma, mb) = (me("a"), me("b"));
        let (mut a, mut b) = (Board::default(), Board::default());
        a.create("Start");
        stamp_at(&mut a, &ma, now_unix() - 1000);
        let old = a.clone();
        for (ago, title) in [(300, "First"), (200, "Second"), (100, "Third")] {
            a.tasks[0].title = title.into();
            stamp_at(&mut a, &ma, now_unix() - ago);
        }
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(b.tasks[0].title, "Third");
        a = old;
        a.tasks[0].title = "Written now".into();
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.tasks[0].title, "Written now");
    }

    /// A change that was shared and then undone on disk (T-204): the next change got the
    /// same number in its clock, and the devices never agreed again.
    #[test]
    fn a_change_undone_after_it_was_shared_is_settled() {
        let (mut a, ma, mut b, mb) = setup();
        let old = a.clone();
        a.tasks[0].title = "First".into();
        a.tasks[0].description = "Same on both".into();
        sync(&mut a, &ma, &mut b, &mb);
        a = old;
        a.tasks[0].title = "Second".into();
        a.tasks[0].description = "Same on both".into();
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.tasks[0].title, b.tasks[0].title);
        assert_eq!(a.open_conflicts(None).count(), 1);
        assert_eq!(b.open_conflicts(None).count(), 1);
        let c = a.open_conflicts(None).next().unwrap();
        let mut both = c.versions.clone().map(|v| v.value.to_string());
        both.sort();
        assert_eq!(both, ["\"First\"", "\"Second\""]);
        // Settled once, it stays settled.
        let id = a.tasks[0].id;
        resolve(&mut a, id, Keep::Other, "test").unwrap();
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(b.open_conflicts(None).count(), 0);
        assert_eq!(a.tasks[0].title, b.tasks[0].title);
    }

    fn setup() -> (Board, Me, Board, Me) {
        let (ma, mb) = (me("a"), me("b"));
        let mut a = Board::default();
        a.create("Shared task");
        stamp(&mut a, &ma);
        let mut b = Board::default();
        sync(&mut a, &ma, &mut b, &mb);
        (a, ma, b, mb)
    }

    #[test]
    fn new_tasks_on_both_sides_are_kept_and_renumbered() {
        let (ma, mb) = (me("a"), me("b"));
        let mut a = Board::default();
        let mut b = Board::default();
        a.create("Made on A").created_at = 100;
        b.create("Made on B").created_at = 200;
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.tasks.len(), 2);
        let on_b = a.tasks.iter().find(|t| t.title == "Made on B").unwrap();
        assert_eq!(on_b.id, 2, "the later one gets the next number");
        assert!(a.conflicts.is_empty());
        assert_eq!(b.create("next").id, 3);
    }

    #[test]
    fn one_sided_change_is_taken() {
        let (mut a, ma, mut b, mb) = setup();
        a.get_mut(1).unwrap().status = Status::Done;
        a.get_mut(1).unwrap().updated_at += 5;
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(b.get(1).unwrap().status, Status::Done);
        assert!(b.conflicts.is_empty());
    }

    #[test]
    fn same_field_on_both_is_a_conflict_newest_wins() {
        let (mut a, ma, mut b, mb) = setup();
        let t = a.get_mut(1).unwrap();
        t.description = "from A".into();
        t.updated_at += 10;
        let t = b.get_mut(1).unwrap();
        t.description = "from B".into();
        t.updated_at += 20;
        // Different fields changed at the same time merge without a conflict.
        a.get_mut(1).unwrap().priority = crate::model::Priority::High;
        sync(&mut a, &ma, &mut b, &mb);
        for x in [&a, &b] {
            let t = x.get(1).unwrap();
            assert_eq!(t.description, "from B");
            assert_eq!(t.priority, crate::model::Priority::High);
            assert_eq!(x.conflicts.len(), 1, "one conflict, same on both");
            let c = &x.conflicts[0];
            assert_eq!(c.versions[0].value, json!("from B"));
            assert_eq!(c.versions[1].value, json!("from A"));
            assert_eq!(c.versions[1].name, "A");
        }
        // A picks the other (older) version; B follows.
        resolve(&mut a, 1, Keep::Other, "A").unwrap();
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(b.get(1).unwrap().description, "from A");
        assert!(b.conflicts.iter().all(|c| c.resolved));
    }

    #[test]
    fn keep_both_makes_a_copy() {
        let (mut a, ma, mut b, mb) = setup();
        a.get_mut(1).unwrap().title = "A title".into();
        a.get_mut(1).unwrap().updated_at += 10;
        b.get_mut(1).unwrap().title = "B title".into();
        b.get_mut(1).unwrap().updated_at += 20;
        sync(&mut a, &ma, &mut b, &mb);
        let msg = resolve(&mut b, 1, Keep::Both, "B").unwrap();
        assert!(msg.contains("T-2"), "{msg}");
        sync(&mut a, &ma, &mut b, &mb);
        let titles: Vec<&str> = a.tasks.iter().map(|t| t.title.as_str()).collect();
        assert!(titles.contains(&"A title") && titles.contains(&"B title"));
        assert_eq!(a.open_conflicts(None).count(), 0);
        // The other device learns how and where it was settled (an agent asking about
        // it there can tell "already settled" from "not synced yet").
        let o = a.conflicts[0].outcome.as_ref().expect("outcome synced");
        assert_eq!(o.name, "B");
        assert_eq!(o.how, msg);
    }

    #[test]
    fn an_answer_can_be_taken_back_on_every_device() {
        for keep in [Keep::Current, Keep::Other, Keep::Both] {
            let (mut a, ma, mut b, mb) = setup();
            a.get_mut(1).unwrap().title = "A title".into();
            a.get_mut(1).unwrap().updated_at += 10;
            b.get_mut(1).unwrap().title = "B title".into();
            b.get_mut(1).unwrap().updated_at += 20;
            sync(&mut a, &ma, &mut b, &mb);
            let (text, settled) = settle(&mut b, 1, keep, "B").unwrap();
            assert_eq!(text.contains("the copy is T-2"), keep == Keep::Both);
            sync(&mut a, &ma, &mut b, &mb);
            assert_eq!(a.open_conflicts(None).count(), 0);
            undo_resolve(&mut b, &settled);
            sync(&mut a, &ma, &mut b, &mb);
            for x in [&a, &b] {
                assert_eq!(x.tasks.len(), 1, "{keep:?}");
                assert_eq!(x.get(1).unwrap().title, "B title", "{keep:?}");
                assert_eq!(x.open_conflicts(None).count(), 1, "{keep:?}");
            }
        }
    }

    #[test]
    fn deleting_as_the_answer_can_be_taken_back() {
        let (mut a, ma, mut b, mb) = setup();
        a.remove(1);
        let t = b.get_mut(1).unwrap();
        t.title = "Changed".into();
        t.updated_at += 20;
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.open_conflicts(None).count(), 1);
        let (_, settled) = settle(&mut a, 1, Keep::Other, "A").unwrap();
        sync(&mut a, &ma, &mut b, &mb);
        assert!(b.get(1).is_none());
        undo_resolve(&mut a, &settled);
        sync(&mut a, &ma, &mut b, &mb);
        for x in [&a, &b] {
            assert_eq!(x.get(1).unwrap().title, "Changed");
            assert_eq!(x.open_conflicts(None).count(), 1);
        }
    }

    #[test]
    fn delete_reaches_other_device() {
        let (mut a, ma, mut b, mb) = setup();
        a.remove(1);
        sync(&mut a, &ma, &mut b, &mb);
        assert!(b.tasks.is_empty());
        assert_eq!(b.deleted.len(), 1, "kept as deleted, never lost");
    }

    #[test]
    fn restore_from_trash_reaches_other_device() {
        let (mut a, ma, mut b, mb) = setup();
        a.remove(1);
        sync(&mut a, &ma, &mut b, &mb);
        assert!(b.tasks.is_empty());
        // B restores it from its trash; A gets it back too.
        assert!(b.restore(1).is_some());
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.tasks.len(), 1);
        assert!(a.deleted.is_empty() && b.deleted.is_empty());
        // Emptying the trash syncs.
        a.remove(1);
        a.empty_trash();
        sync(&mut a, &ma, &mut b, &mb);
        assert!(b.trash(hubba_core::time::now_unix()).is_empty());
        assert_eq!(b.trash_emptied, a.trash_emptied);
    }

    #[test]
    fn deleted_board_and_its_restore_reach_other_device() {
        let (mut a, ma, mut b, mb) = setup();
        a.create_board("keep").unwrap();
        a.create_board("old").unwrap();
        a.get_mut(1).unwrap().tags = vec!["old".into()];
        a.create("Kept").tags = vec!["keep".into()];
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.delete_board("old"), Ok(1));
        sync(&mut a, &ma, &mut b, &mb);
        let now = hubba_core::time::now_unix();
        assert!(b.find_board("old").is_none());
        assert_eq!(
            b.deleted_boards(now)[0].tasks.len(),
            1,
            "in B's trash as a board"
        );
        assert!(b.trash(now).is_empty());
        // B restores the board; A gets the board and its task back.
        b.restore_deleted_board("old").unwrap();
        sync(&mut a, &ma, &mut b, &mb);
        assert!(a.find_board("old").is_some());
        assert_eq!(a.tasks.len(), 2);
        assert!(a.deleted_boards(now).is_empty());
    }

    #[test]
    fn an_older_hubba_keeps_a_deleted_board_in_the_trash() {
        let (mut a, ma, _, _) = setup();
        a.create_board("keep").unwrap();
        a.create_board("old").unwrap();
        a.get_mut(1).unwrap().tags = vec!["old".into()];
        stamp(&mut a, &ma);
        a.delete_board("old").unwrap();
        stamp(&mut a, &ma);
        // An older hubba doesn't know `trashed`: it drops it when it saves and sends
        // its copy back. That must not take the board out of the trash here.
        let mut old: Value = serde_json::to_value(&a).unwrap();
        old["boards"]["old"]
            .as_object_mut()
            .unwrap()
            .remove("trashed");
        let old: Board = serde_json::from_value(old).unwrap();
        merge(&mut a, old);
        let now = hubba_core::time::now_unix();
        assert_eq!(a.deleted_boards(now).len(), 1);
    }

    #[test]
    fn a_task_moved_to_another_board_and_back_is_the_same_on_both() {
        let (mut a, ma, mut b, mb) = setup();
        a.create_board("hubba").unwrap();
        a.create_board("Web").unwrap();
        a.home_tasks();
        a.settle_keys();
        sync(&mut a, &ma, &mut b, &mb);
        let mut same = |a: &mut Board, board: &str, key: &str| {
            sync(a, &ma, &mut b, &mb);
            for x in [&*a, &b] {
                let t = x.get(1).unwrap();
                assert_eq!(
                    (t.key().as_str(), t.tags.as_slice()),
                    (key, &[board.to_owned()][..])
                );
                assert!(x.conflicts.is_empty());
            }
        };
        a.move_to_board(1, "Web").unwrap();
        same(&mut a, "Web", "WEB-1");
        a.undo_move_to_board(1, "hubba", "T-1").unwrap();
        same(&mut a, "hubba", "T-1");
        a.move_to_board(1, "Web").unwrap();
        same(&mut a, "Web", "WEB-2");
    }

    /// A board deleted on one device while the other makes a task on it: both find that the
    /// task has no board, at the same time. Nobody is asked which one it should have.
    #[test]
    fn a_task_that_lost_its_board_gets_the_same_one_on_both() {
        let (mut a, ma, mut b, mb) = setup();
        for name in ["Apples", "Pears", "Work"] {
            a.create_board(name).unwrap();
        }
        a.home_tasks();
        sync(&mut a, &ma, &mut b, &mb);
        a.delete_board("Work").unwrap();
        let id = b.create("New").id;
        b.get_mut(id).unwrap().tags = vec!["Work".into()];
        stamp(&mut a, &ma);
        stamp(&mut b, &mb);
        let (from_a, from_b) = (a.clone(), b.clone());
        for (x, me, other) in [(&mut a, &ma, from_b), (&mut b, &mb, from_a)] {
            merge(x, other);
            x.home_tasks();
            stamp(x, me);
        }
        sync(&mut a, &ma, &mut b, &mb);
        for x in [&a, &b] {
            let t = x.tasks.iter().find(|t| t.title == "New").unwrap();
            assert_eq!(x.boards_of(t).collect::<Vec<_>>(), ["Apples"]);
            assert!(x.conflicts.is_empty(), "{:?}", x.conflicts);
        }
    }

    /// A board renamed on one device while the other, which has another board open, makes a
    /// task on it and tags one: both stay on the renamed board (T-184).
    #[test]
    fn tasks_follow_a_board_renamed_on_another_device() {
        for old_hubba in [false, true] {
            let (mut a, ma, mut b, mb) = setup();
            a.create_board("Work").unwrap();
            a.home_tasks();
            a.create_board("Apples").unwrap();
            a.settle_keys();
            sync(&mut a, &ma, &mut b, &mb);
            a.rename_board("Work", "Job").unwrap();
            let id = b.create("New").id;
            b.get_mut(id).unwrap().tags = vec!["ui".into(), "Work".into()];
            let t = b.get_mut(1).unwrap();
            t.tags.push("bug".into());
            t.touch();
            if !old_hubba {
                b.give_key(id);
            }
            for _ in 0..3 {
                sync(&mut a, &ma, &mut b, &mb);
                for x in [&mut a, &mut b] {
                    x.home_tasks();
                    x.settle_keys();
                }
            }
            for x in [&a, &b] {
                assert_eq!(x.tasks.len(), 2);
                for t in &x.tasks {
                    assert!(x.on_board(t, "job"), "{:?}", t.tags);
                    assert_eq!(x.boards_of(t).count(), 1, "{:?}", t.tags);
                    assert!(!t.tags.contains(&"Work".to_owned()), "{:?}", t.tags);
                    assert!(t.key.starts_with("WORK-"), "{}", t.key);
                }
            }
        }
    }

    #[test]
    fn delete_versus_edit_keeps_the_task() {
        let (mut a, ma, mut b, mb) = setup();
        a.remove(1);
        let t = b.get_mut(1).unwrap();
        t.title = "Still needed".into();
        t.updated_at += 30;
        b.get_mut(1).unwrap().notes.push(Note {
            at: 1,
            author: "me".into(),
            text: "important".into(),
            from_device: None,
        });
        sync(&mut a, &ma, &mut b, &mb);
        for x in [&a, &b] {
            let t = x.get(1).expect("task kept on both");
            assert_eq!(t.title, "Still needed");
            assert_eq!(t.notes.len(), 1);
            let open: Vec<_> = x.open_conflicts(Some(&t.uid)).collect();
            assert_eq!(open.len(), 1);
            assert_eq!(open[0].field, DELETED);
        }
        // B decides to delete after all.
        resolve(&mut b, 1, Keep::Other, "B").unwrap();
        sync(&mut a, &ma, &mut b, &mb);
        assert!(a.tasks.is_empty() && b.tasks.is_empty());
    }

    #[test]
    fn pictures_are_combined_and_removal_syncs() {
        use crate::model::Image;
        let (mut a, ma, mut b, mb) = setup();
        let pic = |id: &str, at| Image {
            id: id.into(),
            w: 10,
            h: 10,
            at,
            removed: false,
            ring_on: None,
        };
        a.get_mut(1).unwrap().add_image(pic("aaaaaaaaaaaaaaaa", 1));
        b.get_mut(1).unwrap().add_image(pic("bbbbbbbbbbbbbbbb", 2));
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.get(1).unwrap().images().count(), 2);
        assert_eq!(b.get(1).unwrap().images().count(), 2);
        assert!(a.conflicts.is_empty());

        assert!(b.get_mut(1).unwrap().remove_image("aaaaaaaaaaaaaaaa"));
        sync(&mut a, &ma, &mut b, &mb);
        let ids: Vec<&str> = a.get(1).unwrap().images().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["bbbbbbbbbbbbbbbb"]);
    }

    #[test]
    fn a_note_taken_back_goes_everywhere_and_stays_gone() {
        let (mut a, ma, mut b, mb) = setup();
        let note = a.add_my_note(1, "half a thou", 5).unwrap();
        a.add_my_note(1, "kept", 6);
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(b.get(1).unwrap().notes.len(), 2);
        assert!(a.take_back_note(1, &note));
        assert!(!a.take_back_note(1, &note), "only once");
        sync(&mut a, &ma, &mut b, &mb);
        sync(&mut a, &ma, &mut b, &mb);
        for x in [&a, &b] {
            let notes: Vec<&str> = x
                .get(1)
                .unwrap()
                .notes
                .iter()
                .map(|n| n.text.as_str())
                .collect();
            assert_eq!(notes, ["kept"]);
        }
        // The same words again, in the same second: a new note.
        a.add_my_note(1, "half a thou", 5).unwrap();
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(b.get(1).unwrap().notes.len(), 2);
    }

    #[test]
    fn notes_are_combined() {
        let (mut a, ma, mut b, mb) = setup();
        let note = |text: &str, at| Note {
            at,
            author: "me".into(),
            text: text.into(),
            from_device: None,
        };
        a.get_mut(1).unwrap().notes.push(note("from A", 1));
        b.get_mut(1).unwrap().notes.push(note("from B", 2));
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.get(1).unwrap().notes.len(), 2);
        assert!(a.conflicts.is_empty());
    }

    #[test]
    fn tag_colors_newest_wins() {
        let (mut a, ma, mut b, mb) = setup();
        a.set_tag_color("HA", Some(0x111111));
        a.tag_colors.get_mut("ha").unwrap().at = 100;
        b.set_tag_color("ha", Some(0x222222));
        b.tag_colors.get_mut("ha").unwrap().at = 200;
        sync(&mut a, &ma, &mut b, &mb);
        assert_eq!(a.tag_color("ha"), 0x222222);
        assert_eq!(b.tag_color("ha"), 0x222222);
        // Back to automatic also reaches the other device.
        b.tag_colors.insert(
            "ha".into(),
            crate::model::TagColor {
                color: None,
                at: 300,
            },
        );
        sync(&mut a, &ma, &mut b, &mb);
        assert!(a.tag_colors["ha"].color.is_none());
    }

    #[test]
    fn three_devices_converge() {
        let (ma, mb, mc) = (me("a"), me("b"), me("c"));
        let (mut a, mut b, mut c) = (Board::default(), Board::default(), Board::default());
        a.create("one");
        sync(&mut a, &ma, &mut b, &mb);
        sync(&mut b, &mb, &mut c, &mc);
        c.get_mut(1).unwrap().title = "changed on C".into();
        c.get_mut(1).unwrap().updated_at += 5;
        sync(&mut b, &mb, &mut c, &mc);
        a.get_mut(1).unwrap().status = Status::Done;
        sync(&mut a, &ma, &mut b, &mb);
        sync(&mut b, &mb, &mut c, &mc);
        for x in [&a, &b, &c] {
            let t = x.get(1).unwrap();
            assert_eq!(t.title, "changed on C");
            assert_eq!(t.status, Status::Done);
            assert!(x.conflicts.is_empty());
        }
    }

    /// Two devices delete a task while a third changes it. It stayed deleted on one and on
    /// the board of the others for good, because all had seen the same changes.
    #[test]
    fn deleted_on_two_devices_and_changed_on_a_third_is_settled() {
        let (ma, mb, mc) = (me("a"), me("b"), me("c"));
        let (mut a, mut b, mut c) = (Board::default(), Board::default(), Board::default());
        a.create("one");
        sync(&mut a, &ma, &mut b, &mb);
        sync(&mut b, &mb, &mut c, &mc);
        a.remove(1);
        b.remove(1);
        c.get_mut(1).unwrap().title = "still needed".into();
        c.get_mut(1).unwrap().updated_at += 5;
        for (x, m) in [(&mut a, &ma), (&mut b, &mb), (&mut c, &mc)] {
            stamp(x, m);
        }
        let (was_a, was_b, was_c) = (a.clone(), b.clone(), c.clone());
        // A hears of the other delete first, C of both after its own change.
        for from in [&was_b, &was_c] {
            merge(&mut a, from.clone());
        }
        for from in [&was_a, &was_b] {
            merge(&mut c, from.clone());
        }
        sync(&mut a, &ma, &mut c, &mc);
        sync(&mut b, &mb, &mut a, &ma);
        for x in [&a, &b, &c] {
            assert_eq!(x.get(1).expect("kept").title, "still needed");
        }
        // The same clocks but deleted: how it is stored where it had already happened.
        let mut old = a.clone();
        old.deleted.extend(old.tasks.pop());
        assert!(!merge(&mut a, old.clone()));
        assert!(merge(&mut old, a));
        assert!(old.get(1).is_some());
    }

    #[test]
    fn a_board_changed_twice_in_the_same_second_ends_up_the_same() {
        let (mut a, _, mut b, _) = setup();
        for (x, private) in [(&mut a, true), (&mut b, false)] {
            x.create_board("Garden").unwrap();
            let g = x.boards.get_mut("garden").unwrap();
            (g.at, g.private) = (100, private);
        }
        let (was_a, was_b) = (a.clone(), b.clone());
        merge(&mut a, was_b);
        merge(&mut b, was_a);
        assert_eq!(a.boards["garden"].private, b.boards["garden"].private);
    }

    /// What an older hubba (before T-159) keeps of a board: not the archived value.
    fn through_old_hubba(b: &Board) -> Board {
        let mut b = b.clone();
        for t in b.tasks.iter_mut().chain(&mut b.deleted) {
            t.archived = None;
        }
        b
    }

    /// [`setup`] with the task Done on both and archived on A (not synced yet).
    fn archived_on_a() -> (Board, Me, Board, Me) {
        let (mut a, ma, mut b, mb) = setup();
        a.get_mut(1).unwrap().set_status(Status::Done);
        sync(&mut a, &ma, &mut b, &mb);
        assert!(!a.get(1).unwrap().clocks.contains_key(ARCHIVED));
        assert!(a.get_mut(1).unwrap().set_archived(true));
        (a, ma, b, mb)
    }

    #[test]
    fn archiving_and_putting_back_reach_the_other_device() {
        let (mut a, ma, mut b, mb) = archived_on_a();
        sync(&mut a, &ma, &mut b, &mb);
        assert!(b.get(1).unwrap().is_archived());
        assert!(b.get_mut(1).unwrap().set_archived(false));
        sync(&mut a, &ma, &mut b, &mb);
        assert!(!a.get(1).unwrap().is_archived());
        // Archived on both at once: agreed, nothing to ask.
        a.get_mut(1).unwrap().set_archived(true);
        b.get_mut(1).unwrap().set_archived(true);
        sync(&mut a, &ma, &mut b, &mb);
        assert!(a.get(1).unwrap().is_archived() && b.get(1).unwrap().is_archived());
        assert!(a.conflicts.is_empty() && b.conflicts.is_empty());
        assert!(!stamp(&mut a, &ma), "settled: nothing left to stamp");
    }

    #[test]
    fn a_task_put_back_stays_on_the_board_for_a_while() {
        let (mut a, ma, _, _) = archived_on_a();
        let t = a.get_mut(1).unwrap();
        t.tags = vec!["x".into()];
        t.updated_at -= 40 * 86_400;
        t.clocks.get_mut("status").unwrap().at -= 40 * 86_400;
        a.create_board("x").unwrap();
        stamp(&mut a, &ma);
        a.set_archived(&[1], false);
        stamp(&mut a, &ma);
        let now = now_unix();
        assert!(
            a.to_archive(now).is_empty(),
            "14 days from when it was put back"
        );
        assert_eq!(a.to_archive(now + 15 * 86_400), [1]);
    }

    #[test]
    fn a_task_taken_up_again_elsewhere_leaves_the_archive() {
        // B, not knowing A archived it, works on it more and finishes it again.
        let (mut a, ma, mut b, mb) = archived_on_a();
        stamp(&mut a, &ma);
        for s in [Status::InProgress, Status::Done] {
            b.get_mut(1).unwrap().set_status(s);
            stamp(&mut b, &mb);
        }
        sync(&mut a, &ma, &mut b, &mb);
        for x in [&a, &b] {
            let t = x.get(1).unwrap();
            assert_eq!(t.status, Status::Done);
            assert!(!t.is_archived());
        }
        // An edit that doesn't move it leaves it in the archive.
        a.get_mut(1).unwrap().set_archived(true);
        sync(&mut a, &ma, &mut b, &mb);
        b.get_mut(1).unwrap().title = "Better title".into();
        sync(&mut a, &ma, &mut b, &mb);
        assert!(a.get(1).unwrap().is_archived());
    }

    #[test]
    fn the_archive_survives_a_device_with_an_older_hubba() {
        let (mut a, ma, _, _) = archived_on_a();
        stamp(&mut a, &ma);
        // C gets the task by way of an old device, which lost the value.
        let mut c = Board::default();
        merge(&mut c, through_old_hubba(&a));
        stamp(&mut c, &me("c"));
        assert!(c.get(1).unwrap().is_archived());
        // The old device is updated: its own file has the clock but not the value.
        let mut old = through_old_hubba(&a);
        stamp(&mut old, &me("old"));
        assert!(old.get(1).unwrap().is_archived());
        // Coming back to A it changes nothing.
        merge(&mut a, through_old_hubba(&c));
        stamp(&mut a, &ma);
        assert!(a.get(1).unwrap().is_archived());
        // Moved on the old device (which can't clear the value): back on the board.
        let mut old = through_old_hubba(&a);
        let t = old.get_mut(1).unwrap();
        t.status = Status::InProgress;
        let c = t.clocks.get_mut("status").unwrap();
        c.vv.insert("old".into(), 1);
        c.h = value_hash(&json!(Status::InProgress));
        merge(&mut a, old);
        stamp(&mut a, &ma);
        let t = a.get(1).unwrap();
        assert_eq!((t.status, t.archived), (Status::InProgress, Some(false)));
    }

    /// An idea nobody went on with (T-186): the same rules as for a finished task.
    #[test]
    fn an_unfinished_task_in_the_archive() {
        for s in [Status::Todo, Status::InProgress] {
            let (mut a, ma, mut b, mb) = setup();
            a.get_mut(1).unwrap().set_status(s);
            sync(&mut a, &ma, &mut b, &mb);
            assert!(a.get_mut(1).unwrap().set_archived(true));
            sync(&mut a, &ma, &mut b, &mb);
            let t = b.get(1).unwrap();
            assert!(t.is_archived() && t.status == s);
            assert!((now_unix() - t.archive_time()).abs() < 60);
            // By way of a hubba that doesn't know archives, nothing is lost.
            let mut c = Board::default();
            merge(&mut c, through_old_hubba(&a));
            stamp(&mut c, &me("c"));
            assert!(c.get(1).unwrap().is_archived());
            // A changed text leaves it there; put back, it is in the same column.
            b.get_mut(1).unwrap().title = "Better title".into();
            sync(&mut a, &ma, &mut b, &mb);
            assert!(a.get(1).unwrap().is_archived());
            assert!(b.get_mut(1).unwrap().set_archived(false));
            sync(&mut a, &ma, &mut b, &mb);
            let t = a.get(1).unwrap();
            assert!(!t.is_archived() && t.status == s);
            // Put away here while it is moved there: it stays on the board.
            a.get_mut(1).unwrap().set_archived(true);
            stamp(&mut a, &ma);
            b.get_mut(1).unwrap().set_status(Status::Done);
            sync(&mut a, &ma, &mut b, &mb);
            for x in [&a, &b] {
                let t = x.get(1).unwrap();
                assert!(!t.is_archived() && t.status == Status::Done);
                assert!(x.conflicts.is_empty());
            }
        }
    }

    #[test]
    fn archiving_does_not_bring_a_deleted_task_back() {
        let (mut a, ma, mut b, mb) = archived_on_a();
        b.remove(1);
        sync(&mut a, &ma, &mut b, &mb);
        assert!(a.tasks.is_empty() && b.tasks.is_empty());
        assert!(a.conflicts.is_empty());
    }
}
