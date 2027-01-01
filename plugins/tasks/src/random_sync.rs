//! Three devices change the same boards at random, meet at random and lose touch again.
//! In the end they must agree, and nothing anyone wrote may be gone.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Board, Image, Note, Priority, Status, Task};
use crate::sync::{merge, stamp, to_share, Keep, Me};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as usize % n
    }

    fn pick<'a, T>(&mut self, v: &'a [T]) -> Option<&'a T> {
        (!v.is_empty()).then(|| &v[self.below(v.len())])
    }
}

struct Device {
    me: Me,
    board: Board,
}

impl Device {
    /// What the window does about once a second (`TasksPlugin::refresh`).
    fn refresh(&mut self, remote: Option<&str>) -> bool {
        let before = to_share(&self.board).unwrap();
        stamp(&mut self.board, &self.me);
        if let Some(r) = remote {
            merge(
                &mut self.board,
                hubba_core::serde_json::from_str(r).unwrap(),
            );
        }
        stamp(&mut self.board, &self.me);
        self.board.home_tasks();
        self.board.settle_keys();
        stamp(&mut self.board, &self.me);
        to_share(&self.board).unwrap() != before
    }
}

/// How an AI's notes start here. The task key in them changes when that task moves.
const AI_NOTE: &str = "a longer note by an AI";

const NAMES: [&str; 4] = ["hubba", "Web", "TFM Leaderboard", "Garden"];

fn change(d: &mut Device, r: &mut Random, n: usize, log: &mut Vec<String>) {
    let b = &mut d.board;
    let ids: Vec<u64> = b.tasks.iter().map(|t| t.id).collect();
    let boards: Vec<String> = b.board_list().iter().map(|x| x.name.clone()).collect();
    let id = r.pick(&ids).copied();
    let kind = r.below(30);
    log.push(format!("{} op {kind} id {id:?}", d.me.id));
    match (kind, id) {
        (0..=2, _) => {
            let id = b.create(&format!("task {n} by {}", d.me.id)).id;
            if let Some(home) = r.pick(&boards) {
                b.get_mut(id).unwrap().tags.push(home.clone());
            }
            b.give_key(id);
        }
        (3 | 20 | 21, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            t.title = format!("title {n} {}", d.me.id);
            t.touch();
            // Clocks that don't quite agree.
            t.updated_at += r.below(7) as i64 - 3;
        }
        (4, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            t.set_status(Status::ALL[r.below(3)]);
            t.priority = Priority::ALL[r.below(3)];
            t.touch();
        }
        (5 | 6, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            t.notes.push(Note {
                at: hubba_core::time::now_unix(),
                author: "me".into(),
                text: format!("note {n} {}", d.me.id),
                from_device: None,
            });
            t.touch();
        }
        (27, Some(id)) => {
            let keys: Vec<String> = b.tasks.iter().map(Task::key).collect();
            let see = r.pick(&keys).cloned().unwrap_or_default();
            b.get_mut(id).unwrap().notes.push(Note {
                at: hubba_core::time::now_unix(),
                author: "Claude".into(),
                text: format!("{AI_NOTE} {n} {}, see {see}", d.me.id),
                from_device: None,
            });
        }
        (28 | 29, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            let i = r.below(t.notes.len().max(1));
            if r.below(3) > 0 {
                let _ = t.shorten_note(i, &format!("short {n}"), "Claude");
            } else {
                t.unshorten_note(i);
            }
        }
        (7, Some(id)) => drop(b.remove(id)),
        (8, _) => {
            let trash: Vec<u64> = b
                .trash(hubba_core::time::now_unix())
                .iter()
                .map(|t| t.id)
                .collect();
            if let Some(id) = r.pick(&trash) {
                b.restore(*id);
                b.give_key(*id);
            }
        }
        (9, _) => {
            let _ = b.create_board(NAMES[r.below(NAMES.len())]);
        }
        (10, _) => {
            if let Some(old) = r.pick(&boards) {
                let _ = b.rename_board(old, NAMES[r.below(NAMES.len())]);
            }
        }
        (11, _) => {
            if let Some(name) = r.pick(&boards) {
                let _ = b.delete_board(name);
            }
        }
        (12, _) => {
            if let Some(name) = r.pick(&NAMES) {
                let _ = b.restore_deleted_board(name);
            }
        }
        (13 | 14, Some(id)) => {
            if let Some(to) = r.pick(&boards) {
                let _ = b.move_to_board(id, to);
            }
        }
        (15, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            let on = !t.is_archived();
            t.set_archived(on);
        }
        (16, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            let pic = format!("{:016x}", r.below(3));
            if t.images().any(|i| i.id == pic) {
                t.remove_image(&pic);
            } else {
                t.add_image(Image {
                    id: pic,
                    w: 1,
                    h: 1,
                    at: hubba_core::time::now_unix(),
                    removed: false,
                    ring_on: None,
                });
            }
        }
        (17, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            let _ = t.add_steps(&[format!("step {n}")]);
            let title = ["Decided", "Setup"][r.below(2)];
            let _ = t.save_ai_note(title, &format!("text {n}"), "Claude");
        }
        (18, Some(id)) => {
            let keys: Vec<String> = b.tasks.iter().map(Task::key).collect();
            let see = r.pick(&keys).cloned().unwrap_or_default();
            let t = b.get_mut(id).unwrap();
            t.description = format!("text {n}, see {see}");
            t.touch();
        }
        (19, Some(id)) => {
            let keep = [Keep::Current, Keep::Other, Keep::Both][r.below(3)];
            let _ = crate::sync::resolve(b, id, keep, "someone");
        }
        (22, _) => {
            let _ = b.rename_tag("bug", ["issue", "Bug"][r.below(2)]);
        }
        (23, Some(id)) => {
            let t = b.get_mut(id).unwrap();
            t.tags.push(["bug", "issue"][r.below(2)].into());
            t.touch();
        }
        (24, _) => drop(b.delete_tag("bug")),
        (25, _) => {
            let _ = b.save_preset(None, "mine", &[format!("t{n}")]);
        }
        (26, Some(id)) => {
            let (home, key) = {
                let t = b.get(id).unwrap();
                (b.boards_of(t).next().cloned(), t.key())
            };
            if let (Some(home), Some(to)) = (home, r.pick(&boards)) {
                if b.move_to_board(id, to).is_ok() {
                    b.undo_move_to_board(id, &home, &key).unwrap();
                }
            }
        }
        _ => {}
    }
}

/// Titles that are the last word on some device, with their clock.
fn last_words(all: &[Device]) -> Vec<(String, String)> {
    let clock = |d: &Device, uid: &str| {
        let t = d
            .board
            .tasks
            .iter()
            .chain(&d.board.deleted)
            .find(|t| t.uid == uid)?;
        Some(t.clocks.get("title")?.vv.clone())
    };
    let mut v = Vec::new();
    for d in all {
        for t in &d.board.tasks {
            let mine = &t.clocks["title"].vv;
            let seen = all.iter().filter_map(|o| clock(o, &t.uid)).any(|o| {
                hubba_core::sync::compare(mine, &o) == hubba_core::sync::Causality::Before
            });
            if !seen {
                v.push((t.uid.clone(), t.title.clone()));
            }
        }
    }
    v
}

fn everything(b: &Board) -> (BTreeSet<String>, BTreeSet<String>) {
    let all = || b.tasks.iter().chain(&b.deleted);
    (
        all().map(|t| t.uid.clone()).collect(),
        all()
            .flat_map(|t| t.notes.iter())
            .map(|n| n.text.split(", see ").next().unwrap_or_default().to_owned())
            .collect(),
    )
}

/// The same on every device, whatever order things arrived in.
fn picture(b: &Board) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for (t, gone) in b
        .tasks
        .iter()
        .map(|t| (t, false))
        .chain(b.deleted.iter().map(|t| (t, true)))
    {
        let mut notes: Vec<&str> = t.notes.iter().map(|n| t.note_text(n)).collect();
        notes.sort_unstable();
        let pics: BTreeMap<&str, bool> = t
            .pictures
            .iter()
            .map(|i| (i.id.as_str(), i.removed))
            .collect();
        let steps: Vec<&str> = t.steps().map(|s| s.text.as_str()).collect();
        let ai: Vec<_> = t.ai_notes().map(|n| (&n.title, &n.text)).collect();
        m.insert(
            t.uid.clone(),
            format!(
                "{} {} {:?} {:?} {:?} {:?} {} {:?} {gone} {} {notes:?} {pics:?} {steps:?} {ai:?}",
                t.id,
                t.key(),
                t.title,
                t.status,
                t.priority,
                t.tags,
                t.description,
                t.is_archived(),
                t.updated_at,
            ),
        );
    }
    for (k, d) in &b.boards {
        m.insert(format!("board {k}"), format!("{d:?}"));
    }
    m.insert("presets".into(), format!("{:?}", b.tag_presets));
    m.insert("colors".into(), format!("{:?}", b.tag_colors));
    for c in &b.conflicts {
        m.insert(format!("conflict {}", c.id), format!("{}", c.resolved));
    }
    m
}

#[test]
fn devices_agree_and_nothing_is_lost() {
    // More of them: `ROUNDS=6000 cargo test -p hubba-tasks random_sync` (two minutes).
    let rounds = std::env::var("ROUNDS").map_or(200, |s| s.parse().unwrap());
    for round in 0..if cfg!(miri) { 1 } else { rounds } {
        let mut r = Random(round * 7919 + 1);
        let mut log = Vec::new();
        let mut all: Vec<Device> = ["a", "b", "c"]
            .map(|id| Device {
                me: Me {
                    id: id.into(),
                    name: id.into(),
                },
                board: Board::default(),
            })
            .into();
        let mut uids = BTreeSet::new();
        let mut notes = BTreeSet::new();
        for n in 0..40 {
            let i = r.below(3);
            if r.below(4) == 0 {
                let j = r.below(3);
                if i != j {
                    log.push(format!("{} -> {}", all[j].me.id, all[i].me.id));
                    all[j].refresh(None);
                    let theirs = to_share(&all[j].board).unwrap();
                    all[i].refresh(Some(&theirs));
                }
            } else {
                change(&mut all[i], &mut r, n, &mut log);
                if r.below(2) == 0 {
                    all[i].refresh(None);
                }
            }
        }
        for d in &mut all {
            d.refresh(None);
            let (u, n) = everything(&d.board);
            uids.extend(u);
            notes.extend(n);
        }
        let titles = last_words(&all);
        let mut calm = false;
        for _ in 0..12 {
            let mut changed = false;
            for (i, j) in [(0, 1), (1, 2), (2, 0), (1, 0), (2, 1), (0, 2)] {
                let theirs = to_share(&all[j].board).unwrap();
                changed |= all[i].refresh(Some(&theirs));
            }
            if !changed {
                calm = true;
                break;
            }
        }
        let mut why = Vec::new();
        if !calm {
            why.push("never calm".to_owned());
        }
        for d in &all {
            let (u, n) = everything(&d.board);
            if !uids.is_subset(&u) {
                why.push(format!("{}: tasks gone", d.me.id));
            }
            if !notes.is_subset(&n) {
                why.push(format!(
                    "{}: notes gone {:?}",
                    d.me.id,
                    notes.difference(&n)
                ));
            }
            for (uid, title) in &titles {
                let b = &d.board;
                let now = b
                    .tasks
                    .iter()
                    .chain(&b.deleted)
                    .any(|t| t.uid == *uid && t.title == *title);
                let asked = b.conflicts.iter().any(|c| {
                    c.task == *uid && c.versions.iter().any(|v| v.value == title.as_str())
                });
                if !now && !asked {
                    why.push(format!("{}: title {title} of {uid} gone", d.me.id));
                }
            }
            let mut keys = BTreeSet::new();
            for t in &d.board.tasks {
                if !keys.insert(t.key()) {
                    why.push(format!("{}: key {} twice", d.me.id, t.key()));
                }
                if !d.board.boards.is_empty() && d.board.boards_of(t).next().is_none() {
                    why.push(format!("{}: {} on no board", d.me.id, t.key()));
                }
            }
        }
        let (a, rest) = all.split_first().unwrap();
        for d in rest {
            let (x, y) = (picture(&a.board), picture(&d.board));
            for k in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
                if x.get(k) != y.get(k) {
                    why.push(format!(
                        "a/{} {k}:\n   {:?}\n   {:?}",
                        d.me.id,
                        x.get(k),
                        y.get(k)
                    ));
                }
            }
        }
        assert!(
            why.is_empty(),
            "round {round}: {}\n{}",
            why.join("\n"),
            log.join("\n")
        );
    }
}
