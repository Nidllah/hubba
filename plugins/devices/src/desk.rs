//! The desk: where all your devices' screens sit next to each other, one picture that
//! is the same on every paired device (like Windows' display settings, but for all of
//! them). Arranging is only setup: it says nothing about who may control whom, so a
//! device that doesn't let others control it is still on the desk.
//!
//! Desk pixels are one shared coordinate space. Each device is a block: its monitors,
//! in its own desktop pixels with (0, 0) at its desktop's top-left corner, placed with
//! that corner at `pos`.
//!
//! Syncing: every device sends its whole desk to its paired devices
//! ([`Msg::Desk`](crate::wire::Msg::Desk)) and merges what it gets, per device and per
//! part: where it sits (`pos`, changed by whoever drags it) and what it looks like
//! (`name` + `monitors`, only ever changed by that device itself). Newest wins; at the
//! same time the smaller device id, so every device picks the same. A merge that
//! changed something is passed on, so a device that isn't linked to the one where the
//! change was made still gets it.

use serde::{Deserialize, Serialize};

use crate::input::layout::{self, Placement, Rect, Target};

/// The most devices on a desk, and monitors per device, taken from another device.
const MAX_DEVICES: usize = 64;
const MAX_MONITORS: usize = 16;
/// No real desk is anywhere near this far from (0, 0), or a monitor this big.
const FAR: i32 = 1_000_000;
const BIG: i32 = 100_000;

/// The stamp of what an older version's screen looks like, as guessed by a device it
/// is linked to ([`Desk::guess_info`]): anything the device says itself wins.
const GUESS: i64 = 1;
/// The stamp of a place nobody chose: put there because it had none
/// ([`Desk::place_new`]). Any place a person chose wins over it.
const AUTO: i64 = 1;
/// The stamp of a place taken over from a single computer's own layout (older versions
/// kept one per computer): above [`AUTO`], below anything chosen since. Plus the number
/// of devices placed there, so the computer where most was arranged wins.
const OLD_LAYOUT: i64 = 2;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Desk {
    pub devices: Vec<DeskDevice>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DeskDevice {
    /// Its device id (certificate fingerprint).
    pub id: String,
    pub name: String,
    /// Its monitors, left to right, in its own desktop pixels with (0, 0) at the
    /// top-left corner of its whole desktop. Empty until it has said.
    pub monitors: Vec<Rect>,
    /// When it last said its name or monitors (unix milliseconds, its clock).
    pub info_at: i64,
    /// Where the top-left corner of its desktop is on the desk. `None`: not placed yet.
    pub pos: Option<(i32, i32)>,
    /// When `pos` was set (unix milliseconds) and on which device.
    pub pos_at: i64,
    pub pos_by: String,
}

impl DeskDevice {
    /// The rectangle around all its monitors, on the desk.
    pub fn bounds(&self) -> Option<Rect> {
        let (px, py) = self.pos?;
        bounds(&self.monitors).map(|b| Rect {
            x: px + b.x,
            y: py + b.y,
            ..b
        })
    }

    /// Its monitors, on the desk.
    pub fn placed_monitors(&self) -> Vec<Rect> {
        let Some((px, py)) = self.pos else {
            return Vec::new();
        };
        self.monitors
            .iter()
            .map(|m| Rect {
                x: px + m.x,
                y: py + m.y,
                ..*m
            })
            .collect()
    }

    fn sane(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 128
            && self.pos_by.len() <= 128
            && self.monitors.len() <= MAX_MONITORS
            && self.monitors.iter().all(|m| {
                (1..=BIG).contains(&m.w)
                    && (1..=BIG).contains(&m.h)
                    && m.x.abs() <= BIG
                    && m.y.abs() <= BIG
            })
            && self
                .pos
                .is_none_or(|(x, y)| x.abs() <= FAR && y.abs() <= FAR)
    }
}

/// The rectangle around `rects`.
pub fn bounds(rects: &[Rect]) -> Option<Rect> {
    let x0 = rects.iter().map(|r| r.x).min()?;
    let y0 = rects.iter().map(|r| r.y).min()?;
    let x1 = rects.iter().map(|r| r.x + r.w).max()?;
    let y1 = rects.iter().map(|r| r.y + r.h).max()?;
    Some(Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// `a` and `b` share a piece of edge the mouse can cross.
fn side_by_side(a: &Rect, b: &Rect) -> bool {
    let along = |s0: i32, l0: i32, s1: i32, l1: i32| s0 < s1 + l1 && s1 < s0 + l0;
    ((a.x + a.w == b.x || b.x + b.w == a.x) && along(a.y, a.h, b.y, b.h))
        || ((a.y + a.h == b.y || b.y + b.h == a.y) && along(a.x, a.w, b.x, b.w))
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// `(at, by)` is newer than `(than_at, than_by)`: later, or at the same time from the
/// smaller device id.
fn newer(at: i64, by: &str, than_at: i64, than_by: &str) -> bool {
    at > than_at || (at == than_at && !by.is_empty() && (than_by.is_empty() || by < than_by))
}

impl Desk {
    pub fn get(&self, id: &str) -> Option<&DeskDevice> {
        self.devices.iter().find(|d| d.id == id)
    }

    fn entry(&mut self, id: &str) -> &mut DeskDevice {
        if let Some(i) = self.devices.iter().position(|d| d.id == id) {
            return &mut self.devices[i];
        }
        self.devices.push(DeskDevice {
            id: id.to_owned(),
            ..DeskDevice::default()
        });
        self.devices.sort_by(|a, b| a.id.cmp(&b.id));
        self.devices
            .iter_mut()
            .find(|d| d.id == id)
            .expect("just added")
    }

    /// This computer's own name and monitors (in its desktop pixels, as read). Stamped
    /// only when something changed. `true` if it did.
    pub fn set_info(&mut self, id: &str, name: &str, monitors: &[Rect], now: i64) -> bool {
        let Some(b) = bounds(monitors) else {
            return false;
        };
        // From the desktop's top-left corner, which is (0, 0) for the device's input.
        let mut monitors: Vec<Rect> = monitors
            .iter()
            .map(|m| Rect {
                x: m.x - b.x,
                y: m.y - b.y,
                ..*m
            })
            .collect();
        monitors.sort_by_key(|r| (r.x, r.y));
        let d = self.entry(id);
        if d.name == name && d.monitors == monitors {
            return false;
        }
        name.clone_into(&mut d.name);
        d.monitors = monitors;
        d.info_at = now.max(d.info_at + 1);
        true
    }

    /// What an older version tells us: only its whole screen. Kept only until anything
    /// better is known (stamped as old as can be, so the device's own word wins).
    pub fn guess_info(&mut self, id: &str, name: &str, w: i32, h: i32) -> bool {
        if !(1..=BIG).contains(&w) || !(1..=BIG).contains(&h) {
            return false;
        }
        if self.get(id).is_some_and(|d| d.info_at > GUESS) {
            return false;
        }
        let monitors = vec![Rect { x: 0, y: 0, w, h }];
        let d = self.entry(id);
        if d.name == name && d.monitors == monitors {
            return false;
        }
        name.clone_into(&mut d.name);
        d.monitors = monitors;
        d.info_at = GUESS;
        true
    }

    /// Put device `id`'s desktop corner at `pos`, as chosen now on device `by`. `true`
    /// if that moved it.
    pub fn place(&mut self, id: &str, pos: (i32, i32), now: i64, by: &str) -> bool {
        let pos = (pos.0.clamp(-FAR, FAR), pos.1.clamp(-FAR, FAR));
        let d = self.entry(id);
        if d.pos == Some(pos) {
            return false;
        }
        d.pos = Some(pos);
        // Always newer than what it replaces, even if this clock is behind.
        d.pos_at = now.max(d.pos_at + 1);
        by.clone_into(&mut d.pos_by);
        true
    }

    /// Take in another device's desk. `true` if ours changed (then pass it on).
    pub fn merge(&mut self, other: &Desk) -> bool {
        let mut changed = false;
        for o in other.devices.iter().take(MAX_DEVICES) {
            if !o.sane() {
                continue;
            }
            let cur = self.get(&o.id);
            let info = o.info_at > cur.map_or(0, |d| d.info_at);
            let pos = o.pos.is_some()
                && cur.is_none_or(|d| newer(o.pos_at, &o.pos_by, d.pos_at, &d.pos_by));
            if !(info || pos) || (cur.is_none() && self.devices.len() >= MAX_DEVICES) {
                continue;
            }
            let d = self.entry(&o.id);
            if info {
                d.name = crate::wire::clean_name(&o.name);
                d.monitors.clone_from(&o.monitors);
                d.info_at = o.info_at;
            }
            if pos {
                d.pos = o.pos;
                d.pos_at = o.pos_at;
                d.pos_by.clone_from(&o.pos_by);
            }
            changed = true;
        }
        changed
    }

    /// Give every device that has monitors a place of its own: right of everything
    /// placed, top-aligned with what is rightmost (where a new monitor goes in
    /// Windows). That is for a device without a place, and for one put somewhere by
    /// this rule that now overlaps another device: each device puts itself at (0, 0)
    /// before it has met the others. Of two such, the smaller id keeps its place, so
    /// every device works out the same. `true` if any was placed.
    pub fn place_new(&mut self, by: &str) -> bool {
        self.devices.sort_by(|a, b| a.id.cmp(&b.id));
        let mut changed = false;
        for i in 0..self.devices.len() {
            let d = &self.devices[i];
            if d.monitors.is_empty() {
                continue;
            }
            let needs = match d.pos {
                None => true,
                Some(_) if d.pos_at == AUTO => {
                    let mine = d.placed_monitors();
                    self.devices.iter().enumerate().any(|(j, o)| {
                        j != i
                            && (j < i || o.pos_at != AUTO)
                            && o.placed_monitors()
                                .iter()
                                .any(|m| mine.iter().any(|n| overlap(m, n)))
                    })
                }
                Some(_) => false,
            };
            if !needs {
                continue;
            }
            let right = self
                .devices
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .filter_map(|(_, o)| o.bounds())
                .max_by_key(|b| b.x + b.w);
            let min = bounds(&self.devices[i].monitors).expect("has monitors");
            let pos = right.map_or((-min.x, -min.y), |r| (r.x + r.w - min.x, r.y - min.y));
            let d = &mut self.devices[i];
            if d.pos == Some(pos) && d.pos_at == AUTO {
                continue;
            }
            d.pos = Some(pos);
            d.pos_at = AUTO;
            by.clone_into(&mut d.pos_by);
            changed = true;
        }
        changed
    }

    /// Start from this computer's own layout of older versions: this computer at
    /// (0, 0), the devices it had placed where they were. `monitors` in its desktop
    /// pixels.
    pub fn from_old_layout(me: &str, monitors: &[Rect], old: &[Placement]) -> Desk {
        let mut desk = Desk::default();
        let Some(b) = bounds(monitors) else {
            return desk;
        };
        if old.is_empty() {
            return desk;
        }
        let at = OLD_LAYOUT + old.len() as i64;
        let mut put = |id: &str, pos| {
            let d = desk.entry(id);
            d.pos = Some(pos);
            d.pos_at = at;
            me.clone_into(&mut d.pos_by);
        };
        put(me, (0, 0));
        for p in old.iter().filter(|p| p.device_id != me) {
            put(&p.device_id, (p.x - b.x, p.y - b.y));
        }
        desk
    }

    /// A point on this computer's desktop (its pixels, `monitors` as read) on the desk.
    /// `None` while this computer isn't on the desk.
    pub fn local_to_desk(&self, me: &str, monitors: &[Rect], p: (i32, i32)) -> Option<(i32, i32)> {
        let (dx, dy) = self.shift(me, monitors)?;
        Some((p.0 - dx, p.1 - dy))
    }

    /// What to add to a desk point to get this computer's desktop pixels.
    fn shift(&self, me: &str, monitors: &[Rect]) -> Option<(i32, i32)> {
        let pos = self.get(me)?.pos?;
        let b = bounds(monitors)?;
        Some((b.x - pos.0, b.y - pos.1))
    }

    /// Where the mouse can go from this computer: one target per monitor of each
    /// device in `reachable` (connected, and lets us control it), in this computer's
    /// desktop pixels. Devices not on the desk yet are left out (see [`Desk::place_new`]).
    pub fn targets(&self, me: &str, monitors: &[Rect], reachable: &[String]) -> Vec<Target> {
        let Some((dx, dy)) = self.shift(me, monitors) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for id in reachable {
            let Some(d) = self.get(id).filter(|d| d.id != me) else {
                continue;
            };
            let Some((px, py)) = d.pos else {
                continue;
            };
            let origin = (px + dx, py + dy);
            for m in &d.monitors {
                out.push(Target {
                    id: id.clone(),
                    rect: Rect {
                        x: origin.0 + m.x,
                        y: origin.1 + m.y,
                        w: m.w,
                        h: m.h,
                    },
                    origin,
                });
            }
        }
        out
    }

    /// Device `id` sits against another device's screen, so the mouse can cross over
    /// between them (only placed devices with known screens count).
    pub fn touches_another(&self, id: &str) -> bool {
        let Some(d) = self.get(id) else {
            return false;
        };
        let mine = d.placed_monitors();
        self.devices
            .iter()
            .filter(|o| o.id != id)
            .flat_map(DeskDevice::placed_monitors)
            .any(|o| mine.iter().any(|m| side_by_side(m, &o)))
    }

    /// Where device `id`, dropped with its desktop corner at `want`, ends up: its block
    /// against the nearest side of another device's monitor (see [`layout::snap`]),
    /// never over one.
    pub fn snap(&self, id: &str, want: (i32, i32)) -> (i32, i32) {
        let Some(d) = self.get(id) else {
            return want;
        };
        let Some(b) = bounds(&d.monitors) else {
            return want;
        };
        let others: Vec<Rect> = self
            .devices
            .iter()
            .filter(|o| o.id != id)
            .flat_map(DeskDevice::placed_monitors)
            .collect();
        let (x, y) = layout::snap(&others, (b.w, b.h), (want.0 + b.x, want.1 + b.y));
        (x - b.x, y - b.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// Filip's desk: the PC's two monitors, the laptop left of them, the Deck right.
    fn desk() -> Desk {
        let mut d = Desk::default();
        d.set_info(
            "pc",
            "PC",
            &[r(0, 0, 1920, 1080), r(1920, 0, 2560, 1440)],
            10,
        );
        d.set_info("lap", "Laptop", &[r(0, 0, 1440, 900)], 10);
        d.set_info("deck", "Deck", &[r(0, 0, 1280, 800)], 10);
        d.place("pc", (0, 0), 20, "pc");
        d.place("lap", (-1440, 100), 20, "pc");
        d.place("deck", (4480, 0), 20, "pc");
        d
    }

    #[test]
    fn monitors_are_kept_from_the_desktop_corner() {
        let mut d = Desk::default();
        // A Windows desktop with a monitor left of the main one starts below zero.
        assert!(d.set_info(
            "pc",
            "PC",
            &[r(0, 0, 1920, 1080), r(-1280, 0, 1280, 1024)],
            5
        ));
        assert_eq!(
            d.get("pc").unwrap().monitors,
            vec![r(0, 0, 1280, 1024), r(1280, 0, 1920, 1080)]
        );
        // The same again changes nothing (no new stamp to send around).
        assert!(!d.set_info(
            "pc",
            "PC",
            &[r(0, 0, 1920, 1080), r(-1280, 0, 1280, 1024)],
            9
        ));
        assert_eq!(d.get("pc").unwrap().info_at, 5);
    }

    #[test]
    fn the_same_desk_gives_each_computer_its_own_view() {
        let d = desk();
        let reach = vec!["pc".to_owned(), "lap".to_owned(), "deck".to_owned()];
        // From the PC: the laptop left of monitor 1, the Deck right of monitor 2.
        let pc = d.targets("pc", &[r(0, 0, 1920, 1080), r(1920, 0, 2560, 1440)], &reach);
        assert_eq!(pc.len(), 2);
        assert_eq!(pc[0].id, "lap");
        assert_eq!(pc[0].rect, r(-1440, 100, 1440, 900));
        assert_eq!(pc[1].rect, r(4480, 0, 1280, 800));
        // From the laptop (its own desktop at 0, 0): the PC's two monitors right of it,
        // each its own target, both with the PC's desktop corner as origin.
        let lap = d.targets("lap", &[r(0, 0, 1440, 900)], &reach);
        let pcs: Vec<_> = lap.iter().filter(|t| t.id == "pc").collect();
        assert_eq!(pcs.len(), 2);
        assert_eq!(pcs[0].rect, r(1440, -100, 1920, 1080));
        assert_eq!(pcs[1].rect, r(3360, -100, 2560, 1440));
        assert_eq!(pcs[1].origin, (1440, -100));
        assert_eq!(pcs[1].on((3400, 0)), (1960, 100));
        // A device we can't reach (doesn't let us control it) isn't a target.
        let lap = d.targets("lap", &[r(0, 0, 1440, 900)], &["pc".to_owned()]);
        assert!(lap.iter().all(|t| t.id == "pc"));
    }

    #[test]
    fn crossing_from_the_laptop_over_the_pc_to_the_deck() {
        let d = desk();
        let reach = vec!["pc".to_owned(), "deck".to_owned()];
        let mons = [r(0, 0, 1440, 900)];
        let t = d.targets("lap", &mons, &reach);
        // Out of the laptop's right edge onto the PC's monitor 1.
        let (i, on) = layout::exit(&mons, &t, (1430, 300), (1439, 300)).unwrap();
        assert_eq!((t[i].id.as_str(), on), ("pc", (0, 400)));
        // On across to monitor 2 (same device), then over to the Deck.
        assert_eq!(
            layout::step(&mons, &t, i, (3500, 300)),
            layout::Step::Stay(1, (2060, 400))
        );
        let deck = t.iter().position(|t| t.id == "deck").unwrap();
        assert_eq!(
            layout::step(&mons, &t, 1, (5930, 300)),
            layout::Step::Switch(deck, (10, 400))
        );
        // Under monitor 1 (it is shorter than monitor 2) there's nothing: held on it.
        assert_eq!(
            layout::step(&mons, &t, i, (2000, 1200)),
            layout::Step::Stay(i, (560, 1079))
        );
    }

    #[test]
    fn merging_takes_the_newest_of_each_part() {
        let mut a = desk();
        let mut b = desk();
        // The Deck dragged on the laptop; the laptop's new monitor seen on the laptop.
        assert!(b.place("deck", (4480, 640), 30, "lap"));
        assert!(b.set_info("lap", "Laptop", &[r(0, 0, 2880, 1800)], 31));
        // Meanwhile the PC moved the laptop.
        assert!(a.place("lap", (-1440, 0), 32, "pc"));
        assert!(a.merge(&b));
        assert_eq!(a.get("deck").unwrap().pos, Some((4480, 640)));
        assert_eq!(a.get("lap").unwrap().pos, Some((-1440, 0)));
        assert_eq!(a.get("lap").unwrap().monitors, vec![r(0, 0, 2880, 1800)]);
        assert!(b.merge(&a));
        assert_eq!(a, b);
        // Nothing new: nothing to pass on.
        assert!(!a.merge(&b));
    }

    #[test]
    fn same_time_goes_to_the_smaller_id_on_both_sides() {
        let mut a = desk();
        let mut b = desk();
        a.place("deck", (1, 1), 50, "zz");
        b.place("deck", (2, 2), 50, "aa");
        a.merge(&b);
        b.merge(&a);
        assert_eq!(a.get("deck").unwrap().pos, Some((2, 2)));
        assert_eq!(a, b);
    }

    #[test]
    fn a_new_device_goes_right_of_everything() {
        let mut d = desk();
        d.set_info("tab", "Tablet", &[r(0, 0, 1000, 700)], 40);
        assert!(d.place_new("lap"));
        assert_eq!(d.get("tab").unwrap().pos, Some((5760, 0)));
        // Any place chosen by a person wins over that.
        let mut other = Desk::default();
        other.place("tab", (-3000, 0), 2, "pc");
        assert!(d.merge(&other));
        assert_eq!(d.get("tab").unwrap().pos, Some((-3000, 0)));
    }

    #[test]
    fn two_devices_that_each_put_themselves_at_zero_end_up_side_by_side() {
        let mut a = Desk::default();
        a.set_info("aa", "A", &[r(0, 0, 1440, 900)], 5);
        a.place_new("aa");
        let mut b = Desk::default();
        b.set_info("bb", "B", &[r(0, 0, 1920, 1080), r(1920, 0, 2560, 1440)], 5);
        b.place_new("bb");
        assert_eq!(b.get("bb").unwrap().pos, Some((0, 0)));
        a.merge(&b);
        assert!(a.place_new("aa"));
        b.merge(&a);
        assert!(!b.place_new("bb"));
        assert_eq!(a, b);
        assert_eq!(a.get("aa").unwrap().pos, Some((0, 0)));
        assert_eq!(a.get("bb").unwrap().pos, Some((1440, 0)));
        // Once there, it stays (nothing new to send).
        assert!(!a.place_new("aa"));
    }

    #[test]
    fn an_old_layout_becomes_the_desk() {
        let mons = [r(0, 0, 1920, 1080), r(1920, 0, 2560, 1440)];
        let old = [
            Placement {
                device_id: "deck".into(),
                x: 4480,
                y: 0,
            },
            Placement {
                device_id: "lap".into(),
                x: -1440,
                y: 100,
            },
        ];
        let pc = Desk::from_old_layout("pc", &mons, &old);
        assert_eq!(pc.get("deck").unwrap().pos, Some((4480, 0)));
        assert_eq!(pc.get("pc").unwrap().pos, Some((0, 0)));
        // The laptop had only placed the PC: the PC's layout (more placed) wins, all of
        // it, so the two don't mix.
        let mut lap = Desk::from_old_layout(
            "lap",
            &[r(0, 0, 1440, 900)],
            &[Placement {
                device_id: "pc".into(),
                x: 1440,
                y: -100,
            }],
        );
        lap.merge(&pc);
        assert_eq!(lap.get("pc").unwrap().pos, Some((0, 0)));
        assert_eq!(lap.get("lap").unwrap().pos, Some((-1440, 100)));
        // Nothing arranged before: nothing to take over.
        assert_eq!(Desk::from_old_layout("x", &mons, &[]), Desk::default());
    }

    #[test]
    fn dragging_snaps_against_other_devices() {
        let d = desk();
        // The Deck dropped a little off the PC's right side snaps against it.
        assert_eq!(d.snap("deck", (4600, 20)), (4480, 0));
        assert!(d.touches_another("deck") && d.touches_another("lap"));
        let mut d = d;
        d.place("deck", (9000, 0), 30, "pc");
        assert!(!d.touches_another("deck"));
        let lap = [r(0, 0, 1440, 900)];
        assert_eq!(d.local_to_desk("lap", &lap, (10, 10)), Some((-1430, 110)));
    }

    #[test]
    fn an_older_versions_screen_is_a_guess_until_it_says() {
        let mut d = Desk::default();
        assert!(d.guess_info("old", "Old", 1920, 1080));
        assert!(!d.guess_info("old", "Old", 1920, 1080));
        let mut newer = Desk::default();
        newer.set_info(
            "old",
            "Old",
            &[r(0, 0, 1280, 800), r(1280, 0, 1280, 800)],
            7,
        );
        assert!(d.merge(&newer));
        assert!(!d.guess_info("old", "Old", 2560, 800));
        assert_eq!(d.get("old").unwrap().monitors.len(), 2);
    }

    #[test]
    fn junk_from_another_device_is_ignored() {
        let mut d = desk();
        let mut bad = Desk::default();
        bad.devices.push(DeskDevice {
            id: "evil".into(),
            monitors: vec![r(0, 0, 0, 10)],
            info_at: 99,
            ..DeskDevice::default()
        });
        bad.devices.push(DeskDevice {
            id: "far".into(),
            pos: Some((i32::MAX, 0)),
            pos_at: 99,
            pos_by: "x".into(),
            ..DeskDevice::default()
        });
        assert!(!d.merge(&bad));
        assert!(d.get("evil").is_none());
    }
}
