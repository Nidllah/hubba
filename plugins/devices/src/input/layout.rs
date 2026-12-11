//! Where other devices' screens sit next to this computer's monitors, like monitors in
//! Windows' display settings, and the arithmetic of the mouse crossing between them.
//!
//! Everything is in this computer's desktop pixels: a monitor at (1920, 0) sized
//! 2560×1440 is the rectangle x 1920..4480, y 0..1440. Another device's screen is
//! placed at a position of its own (its top-left corner) at its real size in pixels,
//! so a Steam Deck (1280×800) placed right of that monitor covers only part of its
//! right edge, as a small monitor would in Windows.

// Only the sending side (Windows, Linux) uses some of this.
#![cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]

use serde::{Deserialize, Serialize};

/// A rectangle in desktop pixels; `x + w` and `y + h` are just outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, (px, py): (i32, i32)) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn clamp(&self, (px, py): (i32, i32)) -> (i32, i32) {
        (
            px.clamp(self.x, self.x + self.w - 1),
            py.clamp(self.y, self.y + self.h - 1),
        )
    }
}

/// Where the user put another device's screen (its top-left corner).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Placement {
    pub device_id: String,
    pub x: i32,
    pub y: i32,
}

/// A device the mouse can go to, and where its screen is.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: String,
    pub rect: Rect,
}

/// Which side of a monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// The top-left corner that puts a `w`×`h` screen against `side` of `monitor`,
/// `offset` pixels along that side (from its top or left end).
pub fn beside(monitor: Rect, side: Side, offset: i32, (w, h): (i32, i32)) -> (i32, i32) {
    match side {
        Side::Right => (monitor.x + monitor.w, monitor.y + offset),
        Side::Left => (monitor.x - w, monitor.y + offset),
        Side::Bottom => (monitor.x + offset, monitor.y + monitor.h),
        Side::Top => (monitor.x + offset, monitor.y - h),
    }
}

/// The devices the mouse can go to. A device without a saved place goes to the right
/// of the rightmost monitor (then of the previous one, and so on), top-aligned.
pub fn targets(
    monitors: &[Rect],
    placements: &[Placement],
    screens: &[(String, (i32, i32))],
) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    for (id, (w, h)) in screens {
        if let Some(p) = placements.iter().find(|p| &p.device_id == id) {
            out.push(Target {
                id: id.clone(),
                rect: Rect {
                    x: p.x,
                    y: p.y,
                    w: *w,
                    h: *h,
                },
            });
        }
    }
    for (id, (w, h)) in screens {
        if out.iter().any(|t| &t.id == id) {
            continue;
        }
        let right = monitors
            .iter()
            .map(|m| m.x + m.w)
            .chain(out.iter().map(|t| t.rect.x + t.rect.w))
            .max()
            .unwrap_or(0);
        let top = monitors.iter().max_by_key(|m| m.x + m.w).map_or(0, |m| m.y);
        out.push(Target {
            id: id.clone(),
            rect: Rect {
                x: right,
                y: top,
                w: *w,
                h: *h,
            },
        });
    }
    out
}

/// The local pointer moved from `prev` to `pt` (which may be past the edge, or held
/// on the last pixel row/column by the system). If that leaves the monitors onto a
/// device's screen, which device and where on its screen (in its own pixels).
///
/// On the last pixel only a move *towards* the edge crosses, so coming back from a
/// device and then moving away from the edge doesn't send the mouse straight back.
pub fn exit(
    monitors: &[Rect],
    targets: &[Target],
    prev: (i32, i32),
    pt: (i32, i32),
) -> Option<(usize, (i32, i32))> {
    let on_monitor = |p| monitors.iter().any(|m| m.contains(p));
    let mut candidates = vec![pt];
    if on_monitor(pt) {
        let (mx, my) = ((pt.0 - prev.0).signum(), (pt.1 - prev.1).signum());
        candidates = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .filter(|(dx, dy)| (*dx != 0 && *dx == mx) || (*dy != 0 && *dy == my))
            .map(|(dx, dy)| (pt.0 + dx, pt.1 + dy))
            .filter(|p| !on_monitor(*p))
            .collect();
    }
    for p in candidates {
        if let Some(i) = targets.iter().position(|t| t.rect.contains(p)) {
            let r = targets[i].rect;
            return Some((i, (p.0 - r.x, p.1 - r.y)));
        }
    }
    None
}

/// Where the pointer goes after moving to `to` (desktop pixels) while on target `on`.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Still on the same device, at this point of its screen.
    Stay((i32, i32)),
    /// Onto another device, at this point of its screen.
    Switch(usize, (i32, i32)),
    /// Back on this computer, here.
    Home((i32, i32)),
}

pub fn step(monitors: &[Rect], targets: &[Target], on: usize, to: (i32, i32)) -> Step {
    let r = targets[on].rect;
    if r.contains(to) {
        return Step::Stay((to.0 - r.x, to.1 - r.y));
    }
    if monitors.iter().any(|m| m.contains(to)) {
        return Step::Home(to);
    }
    if let Some(i) = targets.iter().position(|t| t.rect.contains(to)) {
        let t = targets[i].rect;
        return Step::Switch(i, (to.0 - t.x, to.1 - t.y));
    }
    let c = r.clamp(to);
    Step::Stay((c.0 - r.x, c.1 - r.y))
}

/// How much of a screen's edge must touch a monitor's edge, at least (in pixels), so
/// there is room to move the mouse across.
const MIN_TOUCH: i32 = 100;
/// A dropped screen this close to lining up with a monitor's top/bottom (or left/right)
/// edge lines up exactly.
const ALIGN: i32 = 40;

/// Where a `w`×`h` screen dropped at `want` (its top-left corner) ends up: against the
/// nearest monitor side, touching it by at least [`MIN_TOUCH`], and not over any
/// monitor. `want` as it is when no side fits.
pub fn snap(monitors: &[Rect], (w, h): (i32, i32), want: (i32, i32)) -> (i32, i32) {
    let along = |v: i32, start: i32, len: i32, size: i32| {
        let touch = MIN_TOUCH.min(size).min(len);
        let v = v.clamp(start - size + touch, start + len - touch);
        if (v - start).abs() <= ALIGN {
            start
        } else if (v + size - (start + len)).abs() <= ALIGN {
            start + len - size
        } else {
            v
        }
    };
    let overlaps = |r: Rect| {
        monitors
            .iter()
            .any(|m| r.x < m.x + m.w && m.x < r.x + r.w && r.y < m.y + m.h && m.y < r.y + r.h)
    };
    let mut best: Option<((i32, i32), i64)> = None;
    for m in monitors {
        let candidates = [
            (m.x + m.w, along(want.1, m.y, m.h, h)),
            (m.x - w, along(want.1, m.y, m.h, h)),
            (along(want.0, m.x, m.w, w), m.y + m.h),
            (along(want.0, m.x, m.w, w), m.y - h),
        ];
        for (x, y) in candidates {
            if overlaps(Rect { x, y, w, h }) {
                continue;
            }
            let d = i64::from(x - want.0).pow(2) + i64::from(y - want.1).pow(2);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some(((x, y), d));
            }
        }
    }
    best.map_or(want, |(p, _)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Filip's desk: two monitors side by side, the Steam Deck right of the second.
    fn desk() -> (Vec<Rect>, Vec<Target>) {
        let monitors = vec![
            Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
            Rect {
                x: 1920,
                y: 0,
                w: 2560,
                h: 1440,
            },
        ];
        let t = targets(&monitors, &[], &[("deck".into(), (1280, 800))]);
        (monitors, t)
    }

    #[test]
    fn default_place_is_right_of_the_rightmost_monitor() {
        let (_, t) = desk();
        assert_eq!(
            t[0].rect,
            Rect {
                x: 4480,
                y: 0,
                w: 1280,
                h: 800
            }
        );
        // A saved place wins; a second unplaced device goes right of everything.
        let t = targets(
            &desk().0,
            &[Placement {
                device_id: "lap".into(),
                x: -1366,
                y: 100,
            }],
            &[("deck".into(), (1280, 800)), ("lap".into(), (1366, 768))],
        );
        assert_eq!(t[0].id, "lap");
        assert_eq!(t[0].rect.x, -1366);
        assert_eq!(t[1].rect.x, 4480);
    }

    #[test]
    fn crossing_the_right_edge() {
        let (m, t) = desk();
        // Moving right onto the last column, beside the Deck.
        assert_eq!(exit(&m, &t, (4470, 300), (4479, 300)), Some((0, (0, 300))));
        // Reported past the edge.
        assert_eq!(exit(&m, &t, (4479, 10), (4485, 10)), Some((0, (5, 10))));
        // On the last column but moving left or only down: stays.
        assert_eq!(exit(&m, &t, (4479, 300), (4479, 300)), None);
        assert_eq!(exit(&m, &t, (4479, 290), (4479, 300)), None);
        // Below the Deck's 800 pixels: nothing there, like Windows.
        assert_eq!(exit(&m, &t, (4470, 900), (4479, 900)), None);
        // The edge between the two monitors is no exit.
        assert_eq!(exit(&m, &t, (1910, 300), (1919, 300)), None);
        // Middle of a monitor.
        assert_eq!(exit(&m, &t, (90, 100), (100, 100)), None);
    }

    #[test]
    fn moving_on_the_deck_and_back() {
        let (m, t) = desk();
        assert_eq!(step(&m, &t, 0, (5000, 400)), Step::Stay((520, 400)));
        // Past its right or bottom edge: stays at the edge.
        assert_eq!(step(&m, &t, 0, (9000, 900)), Step::Stay((1279, 799)));
        // Back over the left edge onto the big monitor.
        assert_eq!(step(&m, &t, 0, (4479, 400)), Step::Home((4479, 400)));
    }

    #[test]
    fn placing_beside_a_monitor() {
        let mon = Rect {
            x: 1920,
            y: 0,
            w: 2560,
            h: 1440,
        };
        assert_eq!(beside(mon, Side::Right, 640, (1280, 800)), (4480, 640));
        assert_eq!(beside(mon, Side::Left, 0, (1280, 800)), (640, 0));
        assert_eq!(beside(mon, Side::Top, 10, (1280, 800)), (1930, -800));
        assert_eq!(beside(mon, Side::Bottom, 0, (1280, 800)), (1920, 1440));
    }

    #[test]
    fn dropping_snaps_to_the_nearest_side() {
        let (m, _) = desk();
        let deck = (1280, 800);
        // Dropped a bit right of monitor 2, near its top: right side, lined up at the top.
        assert_eq!(snap(&m, deck, (4600, 25)), (4480, 0));
        // Halfway down: stays at that height.
        assert_eq!(snap(&m, deck, (4500, 500)), (4480, 500));
        // Low on the right edge: at least 100 px of it still touch.
        assert_eq!(snap(&m, deck, (4600, 1500)), (4480, 1340));
        // Further down it is nearer under the monitor, still touching by 100 px.
        assert_eq!(snap(&m, deck, (4480, 3000)), (4380, 1440));
        // Dropped left of monitor 1: against its left side.
        assert_eq!(snap(&m, deck, (-600, 200)), (-1280, 200));
        // Below monitor 1 (which is shorter than monitor 2): under it.
        assert_eq!(snap(&m, deck, (300, 1300)), (300, 1080));
        // No monitors: left where it was dropped.
        assert_eq!(snap(&[], deck, (5, 6)), (5, 6));
    }

    #[test]
    fn switching_between_devices() {
        let m = vec![Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        }];
        let t = targets(
            &m,
            &[],
            &[("deck".into(), (1280, 800)), ("lap".into(), (1366, 768))],
        );
        assert_eq!(t[1].rect.x, 1920 + 1280);
        assert_eq!(step(&m, &t, 0, (3200, 10)), Step::Switch(1, (0, 10)));
    }
}
