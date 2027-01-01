//! Taking one board back to an older version of itself (T-178).
//!
//! The older versions are the copies hubba keeps of `tasks.json`
//! ([`hubba_core::history`]). The file is never swapped for a copy: other boards live in
//! it too, and a paired computer would sync the newer version straight back. Instead,
//! what differs is changed on today's data, like any edit. So it is the newest change
//! everywhere, and syncs like one.
//!
//! Restoring only brings back, it throws nothing newer away: tasks made since stay, and
//! so do steps, notes and pictures added since.

use std::collections::HashMap;

use hubba_core::history::Copy;
use hubba_core::serde_json;

use crate::model::{tag_key, Board, Task};
use crate::sync::note_hash;

/// A task that is on the board both then and now, but not the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// Its number now ([`Task::id`]).
    pub id: u64,
    /// Its number in the older version.
    pub was: u64,
    /// The task as it was, with today's number and key.
    pub then: Task,
    /// What differs: names as in [`crate::sync::FIELDS`], "images", "steps",
    /// "ai_notes" and "notes" (shown shorter, or in full).
    pub fields: Vec<&'static str>,
}

/// What restoring a version would do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    /// Tasks that are gone today and come back, as they were.
    pub back: Vec<Task>,
    pub changed: Vec<Changed>,
    /// The same then and now, as they were.
    pub same: Vec<Task>,
    /// How many were not on the board then. They stay.
    pub newer: usize,
}

impl Comparison {
    /// Nothing to restore: the board is as it was.
    pub fn is_empty(&self) -> bool {
        self.back.is_empty() && self.changed.is_empty()
    }
}

/// How to take a restore back ([`undo`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Before {
    /// Numbers of the tasks that came back.
    back: Vec<u64>,
    /// The changed tasks as they were just before.
    changed: Vec<Task>,
    /// A board that didn't exist any more and was made again: its key.
    board: Option<String>,
}

impl Before {
    /// The task that was restored: the first, if there are more.
    pub fn task(&self) -> Option<u64> {
        let changed = self.changed.iter().map(|t| t.id);
        self.back.iter().copied().chain(changed).next()
    }

    /// The restore had nothing to do.
    pub fn is_empty(&self) -> bool {
        self.back.is_empty() && self.changed.is_empty() && self.board.is_none()
    }

    /// Tasks got new numbers, old to new (see `UiState::renumbered`).
    pub(crate) fn renumbered(&mut self, moved: &HashMap<u64, u64>) {
        let changed = self.changed.iter_mut().map(|t| &mut t.id);
        for id in self.back.iter_mut().chain(changed) {
            *id = moved.get(id).copied().unwrap_or(*id);
        }
    }
}

/// Read an older version. Data from before boards had their own task numbers is moved
/// over first, so its keys and texts can be compared with today's.
pub fn load(copy: &Copy) -> Result<Board, String> {
    let bytes = copy.read().map_err(|e| e.to_string())?;
    let mut b: Board = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    b.settle_keys();
    Ok(b)
}

/// Take out of `then` what an AI agent may not see (T-144): boards that were private then
/// or are now, and their tasks, wherever those are today.
pub fn hide_private(now: &Board, then: &mut Board) {
    let secret: Vec<usize> = (0..then.tasks.len())
        .filter(|&i| {
            let t = &then.tasks[i];
            then.is_private(t)
                || now
                    .tasks
                    .iter()
                    .chain(&now.deleted)
                    .any(|n| same_task(n, t) && now.is_private(n))
        })
        .collect();
    for i in secret.into_iter().rev() {
        then.tasks.remove(i);
    }
    then.boards.retain(|key, d| {
        let today = now
            .boards
            .get(key)
            .or_else(|| now.board_by_prefix(&d.prefix));
        !d.private && !today.is_some_and(|n| n.private)
    });
}

/// Is it the same task? By uid; by number for one so new that it has none yet.
fn same_task(a: &Task, b: &Task) -> bool {
    if a.uid.is_empty() || b.uid.is_empty() {
        a.id == b.id && a.created_at == b.created_at
    } else {
        a.uid == b.uid
    }
}

/// The key `board` (a name or key today) had in `then`. A renamed board is found by the
/// prefix of its task keys, which never changes.
fn key_then(now: &Board, then: &Board, board: &str) -> Option<String> {
    let prefix = now.prefix_of(board).filter(|p| !p.is_empty());
    prefix
        .and_then(|p| then.board_by_prefix(p))
        .or_else(|| then.find_board(board))
        .map(|d| tag_key(&d.name))
}

/// Boards that `then` had and that don't exist today, under any name.
pub fn missing_boards<'t>(now: &Board, then: &'t Board) -> Vec<&'t str> {
    then.board_list()
        .into_iter()
        .filter(|d| now.board_by_prefix(&d.prefix).is_none() && now.find_board(&d.name).is_none())
        .map(|d| d.name.as_str())
        .collect()
}

/// The board's tasks in `then`, with the board's tag as it is called today.
fn tasks_then(now: &Board, then: &Board, board: &str) -> Vec<Task> {
    let Some(old_key) = key_then(now, then, board) else {
        return Vec::new();
    };
    let name = now.find_board(board).map(|d| d.name.clone());
    then.tasks
        .iter()
        .filter(|t| then.on_board(t, &old_key))
        .map(|t| {
            let mut t = t.clone();
            if let Some(name) = &name {
                for tag in t.tags.iter_mut().filter(|x| tag_key(x) == old_key) {
                    tag.clone_from(name);
                }
            }
            t
        })
        .collect()
}

fn differs(then: &Task, now: &Task) -> Vec<&'static str> {
    // Archived or not is left out: Done tasks are put away by themselves as time goes,
    // which is no change anyone made, and nothing is lost in the archive. It follows when the status changes.
    let mut v = Vec::new();
    if then.title != now.title {
        v.push("title");
    }
    if then.description != now.description {
        v.push("description");
    }
    if then.status != now.status {
        v.push("status");
    }
    if then.priority != now.priority {
        v.push("priority");
    }
    if then.tags != now.tags {
        v.push("tags");
    }
    if then.images().any(|i| !now.images().any(|n| n.id == i.id)) {
        v.push("images");
    }
    if now.steps_differ(then) {
        v.push("steps");
    }
    if now.ai_notes_differ(then) {
        v.push("ai_notes");
    }
    if now.notes_differ(then) {
        v.push("notes");
    }
    v
}

/// What would restoring `board` to how it was in `then` do?
pub fn compare(now: &Board, then: &Board, board: &str) -> Comparison {
    let mut c = Comparison::default();
    let key = tag_key(board);
    let mut newer = now.tasks.iter().filter(|n| now.on_board(n, &key)).count();
    for mut t in tasks_then(now, then, board) {
        let Some(n) = now.tasks.iter().find(|n| same_task(n, &t)) else {
            c.back.push(t);
            continue;
        };
        if now.on_board(n, &key) {
            newer -= 1;
        }
        let was = std::mem::replace(&mut t.id, n.id);
        t.key.clone_from(&n.key);
        let fields = differs(&t, n);
        if fields.is_empty() {
            c.same.push(t);
            continue;
        }
        c.changed.push(Changed {
            id: n.id,
            was,
            then: t,
            fields,
        });
    }
    c.newer = newer;
    c
}

/// Give `t` the contents it had. Steps, (AI) notes and pictures are only added.
fn put_back(t: &mut Task, then: &Task) {
    t.title.clone_from(&then.title);
    t.description.clone_from(&then.description);
    if t.status != then.status {
        t.set_status(then.status);
        if then.is_archived() {
            t.archived = Some(true);
        }
    }
    t.priority = then.priority;
    t.tags.clone_from(&then.tags);
    for i in then.images() {
        if !t.restore_image(&i.id) {
            t.add_image(i.clone());
        }
    }
    t.restore_steps(then);
    t.restore_ai_notes(then);
    t.restore_short_notes(then);
    for n in &then.notes {
        let h = note_hash(n);
        if !t.taken_back.contains(&h) && !t.notes.iter().any(|x| note_hash(x) == h) {
            t.notes.push(n.clone());
        }
    }
    t.notes.sort_by_key(|n| n.at);
    t.touch();
}

/// Is what the task with number `was` in `then` says today also in `kept`, a board put aside
/// a moment ago? Then restoring it overwrites nothing that isn't kept.
pub fn is_kept(kept: &Board, now: &Board, then: &Board, was: u64) -> bool {
    let Some(t) = then.get(was) else { return true };
    let of = |b: &Board| {
        let mut all = b.tasks.iter().chain(&b.deleted);
        all.find(|x| same_task(x, t)).cloned()
    };
    match (of(now), of(kept)) {
        (None, _) => true,
        (Some(now), Some(kept)) => differs(&kept, &now).is_empty(),
        (Some(_), None) => false,
    }
}

/// Make `board` what it was in `then`, or only the tasks with the numbers `only` (as they
/// were in `then`, where no sync can have changed them): the rest is left alone. A board
/// that doesn't exist any more is made again. Returns how to take it back.
pub fn restore(now: &mut Board, then: &Board, board: &str, only: Option<&[u64]>) -> Before {
    let mut before = Before::default();
    if now.find_board(board).is_none() {
        if let Some(d) = then.find_board(board) {
            let key = tag_key(&d.name);
            let mut d = d.clone();
            d.at = now
                .boards
                .get(&key)
                .map_or(0, |b| b.at + 1)
                .max(hubba_core::time::now_unix());
            now.boards.insert(key.clone(), d);
            before.board = Some(key);
        }
    }
    let mut c = compare(now, then, board);
    if let Some(only) = only {
        c.back.retain(|t| only.contains(&t.id));
        c.changed.retain(|ch| only.contains(&ch.was));
    }
    for ch in c.changed {
        if let Some(t) = now.get_mut(ch.id) {
            before.changed.push(t.clone());
            put_back(t, &ch.then);
        }
    }
    for then in c.back {
        let mut t = if let Some(i) = now.deleted.iter().position(|d| same_task(d, &then)) {
            // Deleted since: its clocks know about the deletion, so this wins over it.
            let mut t = now.deleted.remove(i);
            put_back(&mut t, &then);
            t
        } else {
            then
        };
        // Its number may have been given to another task if the data was lost.
        if now.tasks.iter().chain(&now.deleted).any(|x| x.id == t.id) {
            t.id = now.max_id() + 1;
        }
        now.next_id = now.next_id.max(t.id + 1);
        before.back.push(t.id);
        now.tasks.push(t);
    }
    before
}

/// Take a [`restore`] back: what came back goes to the trash, what changed is as before.
pub fn undo(now: &mut Board, before: &Before) {
    for &id in &before.back {
        now.remove(id);
    }
    for old in &before.changed {
        let Some(t) = now.get_mut(old.id) else {
            continue;
        };
        let brought: Vec<String> = t
            .images()
            .filter(|i| !old.images().any(|o| o.id == i.id))
            .map(|i| i.id.clone())
            .collect();
        for id in brought {
            t.remove_image(&id);
        }
        let brought: Vec<String> = old
            .clocks
            .steps
            .iter()
            .filter(|s| s.is_removed())
            .map(|s| s.id.clone())
            .collect();
        for id in brought {
            t.remove_step(&id, true);
        }
        let brought: Vec<String> = old
            .clocks
            .ai_notes
            .iter()
            .filter(|n| n.is_removed())
            .map(|n| n.id.clone())
            .collect();
        for id in brought {
            t.remove_ai_note(&id, true);
        }
        put_back(t, old);
    }
    if let Some(key) = &before.board {
        now.remove_board(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Image, Note, Priority, Status};
    use crate::sync::{merge, stamp, Me};

    fn me(id: &str) -> Me {
        Me {
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    /// Two boards: "Garden" with three tasks, "Web" with one.
    fn boards() -> Board {
        let mut b = Board::default();
        b.create_board("Garden").unwrap();
        b.create_board("Web").unwrap();
        for (title, board) in [
            ("Water", "Garden"),
            ("Seeds", "Garden"),
            ("Share", "Garden"),
            ("Login", "Web"),
        ] {
            b.create(title).tags = vec![board.into()];
        }
        b.settle_keys();
        stamp(&mut b, &me("pc"));
        b
    }

    fn titled<'a>(b: &'a Board, title: &str) -> &'a Task {
        b.tasks.iter().find(|t| t.title == title).unwrap()
    }

    fn id(b: &Board, title: &str) -> u64 {
        titled(b, title).id
    }

    /// Something goes wrong on both boards, and something good happens too.
    fn go_wrong(b: &mut Board) {
        let (water, seeds, share, login) = (
            id(b, "Water"),
            id(b, "Seeds"),
            id(b, "Share"),
            id(b, "Login"),
        );
        b.remove(water);
        let t = b.get_mut(seeds).unwrap();
        t.description = "overwritten".into();
        t.priority = Priority::High;
        t.updated_at += 1;
        let t = b.get_mut(share).unwrap();
        t.notes.push(Note {
            at: 5,
            author: "me".into(),
            text: "newer note".into(),
            from_device: None,
        });
        b.get_mut(login).unwrap().title = "Login page".into();
        b.create("Brand new").tags = vec!["Garden".into()];
        b.settle_keys();
        stamp(b, &me("pc"));
    }

    #[test]
    fn brings_back_what_was_and_keeps_what_is_newer() {
        let then = boards();
        let mut now = then.clone();
        go_wrong(&mut now);

        let c = compare(&now, &then, "Garden");
        assert_eq!(c.back.len(), 1);
        assert_eq!(c.back[0].title, "Water");
        assert_eq!(c.changed.len(), 1);
        assert_eq!(c.changed[0].fields, ["description", "priority"]);
        assert_eq!((c.same.len(), c.newer), (1, 1));

        restore(&mut now, &then, "Garden", None);
        assert!(compare(&now, &then, "Garden").is_empty());
        let key = |b: &Board| titled(b, "Water").key();
        assert_eq!(key(&now), key(&then));
        assert_eq!(titled(&now, "Seeds").description, "");
        assert_eq!(titled(&now, "Share").notes.len(), 1, "newer note stays");
        titled(&now, "Brand new");
        titled(&now, "Login page"); // the other board is left alone
        assert!(now.deleted.is_empty());
    }

    #[test]
    fn a_paired_computer_takes_the_restored_version() {
        let then = boards();
        let mut pc = then.clone();
        go_wrong(&mut pc);
        let mut laptop = Board::default();
        merge(&mut laptop, pc.clone());
        assert!(compare(&laptop, &pc, "Garden").is_empty());

        restore(&mut pc, &then, "Garden", None);
        stamp(&mut pc, &me("pc"));
        // Both ways, more than once: the mistake must not come back.
        for _ in 0..2 {
            merge(&mut pc, laptop.clone());
            merge(&mut laptop, pc.clone());
        }
        for b in [&pc, &laptop] {
            assert!(compare(b, &then, "Garden").is_empty());
            assert_eq!(b.open_conflicts(None).count(), 0);
            titled(b, "Brand new");
        }
    }

    /// T-253: one task goes back, on a paired computer too, and nothing else does.
    #[test]
    fn only_the_chosen_task_goes_back() {
        let then = boards();
        let (water, seeds) = (id(&then, "Water"), id(&then, "Seeds"));
        let mut pc = then.clone();
        go_wrong(&mut pc);
        let share = id(&pc, "Share");
        pc.get_mut(share).unwrap().title = "Share with Bo".into();
        stamp(&mut pc, &me("pc"));
        let mut laptop = Board::default();
        merge(&mut laptop, pc.clone());
        // Written on the laptop before it hears of the restore.
        let t = laptop.get_mut(seeds).unwrap();
        t.notes.push(Note {
            at: 9,
            author: "Claude".into(),
            text: "from the laptop".into(),
            from_device: None,
        });
        laptop.get_mut(share).unwrap().priority = Priority::High;
        stamp(&mut laptop, &me("laptop"));

        let wrong = pc.clone();
        let before = restore(&mut pc, &then, "Garden", Some(&[seeds]));
        assert_eq!(before.task(), Some(seeds));
        stamp(&mut pc, &me("pc"));
        for _ in 0..2 {
            merge(&mut pc, laptop.clone());
            merge(&mut laptop, pc.clone());
        }
        for b in [&pc, &laptop] {
            let t = titled(b, "Seeds");
            assert_eq!(
                (t.description.as_str(), t.priority),
                ("", Priority::default())
            );
            assert_eq!(t.notes.len(), 1, "the laptop's note stays");
            assert!(b.get(water).is_none(), "still in the trash");
            assert_eq!(titled(b, "Share with Bo").priority, Priority::High);
            titled(b, "Brand new");
            titled(b, "Login page");
            assert_eq!(b.open_conflicts(None).count(), 0);
        }
        undo(&mut pc, &before);
        assert_eq!(titled(&pc, "Seeds").description, "overwritten");
        assert_eq!(titled(&pc, "Seeds").notes.len(), 1);

        // A deleted one alone, and back to the trash.
        let mut now = wrong.clone();
        let before = restore(&mut now, &then, "Garden", Some(&[water]));
        titled(&now, "Water");
        assert_eq!(titled(&now, "Seeds").description, "overwritten");
        undo(&mut now, &before);
        assert_eq!(
            compare(&now, &then, "Garden"),
            compare(&wrong, &then, "Garden")
        );
        assert!(restore(&mut now, &then, "Garden", Some(&[999])).is_empty());
    }

    #[test]
    fn what_a_restore_would_overwrite_is_kept_first() {
        let then = boards();
        let mut now = then.clone();
        go_wrong(&mut now);
        let kept = now.clone();
        let (water, seeds) = (id(&then, "Water"), id(&then, "Seeds"));
        restore(&mut now, &then, "Garden", Some(&[seeds]));
        assert!(is_kept(&kept, &now, &then, water));
        // Someone writes there meanwhile: also on one in the trash.
        now.deleted[0].description = "new".into();
        assert!(!is_kept(&kept, &now, &then, water));
        assert!(!is_kept(&Board::default(), &now, &then, seeds));
    }

    #[test]
    fn undo_puts_everything_as_before_the_restore() {
        let then = boards();
        let mut now = then.clone();
        go_wrong(&mut now);
        let wrong = now.clone();
        let before = restore(&mut now, &then, "Garden", None);
        stamp(&mut now, &me("pc"));
        undo(&mut now, &before);
        assert!(compare(&now, &wrong, "Garden").is_empty());
        assert_eq!(now.tasks.len(), wrong.tasks.len());
        assert_eq!(now.deleted.len(), 1);
    }

    #[test]
    fn a_renamed_board_is_still_the_same_board() {
        let then = boards();
        let mut now = then.clone();
        now.rename_board("Garden", "Plants").unwrap();
        assert!(compare(&now, &then, "Plants").is_empty());
        let water = id(&now, "Water");
        now.remove(water);
        restore(&mut now, &then, "Plants", None);
        assert_eq!(titled(&now, "Water").tags, ["Plants"]);
        assert!(missing_boards(&now, &then).is_empty());
    }

    /// The worst case: the data is lost and hubba starts from nothing.
    #[test]
    fn everything_comes_back_after_losing_it_all() {
        let then = boards();
        let mut now = Board::default();
        now.create_board("New start").unwrap();
        now.create("First").tags = vec!["New start".into()];
        now.settle_keys();
        stamp(&mut now, &me("pc"));
        assert_eq!(missing_boards(&now, &then), ["Garden", "Web"]);
        for name in ["Garden", "Web"] {
            restore(&mut now, &then, name, None);
            assert!(compare(&now, &then, name).is_empty());
        }
        assert!(missing_boards(&now, &then).is_empty());
        assert_eq!(now.tasks.len(), 5);
        let mut ids: Vec<u64> = now.tasks.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5, "no number twice");
        now.settle_keys();
        for t in &then.tasks {
            assert_eq!(titled(&now, &t.title).key(), t.key());
        }
    }

    #[test]
    fn a_removed_picture_comes_back_and_archiving_is_no_change() {
        let mut then = boards();
        let water = id(&then, "Water");
        let t = then.get_mut(water).unwrap();
        t.status = Status::Done;
        t.add_image(Image {
            id: "00112233aabbccdd".into(),
            w: 1,
            h: 1,
            at: 1,
            removed: false,
            ring_on: None,
        });
        let mut now = then.clone();
        now.set_archived(&[water], true);
        assert!(compare(&now, &then, "Garden").is_empty());
        now.get_mut(water).unwrap().remove_image("00112233aabbccdd");
        assert_eq!(compare(&now, &then, "Garden").changed[0].fields, ["images"]);
        restore(&mut now, &then, "Garden", None);
        assert_eq!(titled(&now, "Water").images().count(), 1);
        assert!(titled(&now, "Water").is_archived());
    }
}
