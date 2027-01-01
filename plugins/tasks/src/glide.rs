//! Cards glide to their new place, and a moved card glows for a moment, so the person sees
//! what an AI or another device just moved (T-197).
//!
//! The board tells where it draws each card. When the tasks change, the next frame knows
//! where every card was and lets it glide from there. Nothing here asks for new frames
//! once the cards are in place, and nothing is compared while the tasks stay the same.

use std::collections::HashMap;

use hubba_core::egui::{pos2, vec2, Context, Pos2, Rangef, Rect, Vec2};
use hubba_core::theme;

use crate::model::{Board, Priority, Status, Task};
use crate::view::{place, View};

/// How long a card glides, and how long it glows once it is there, in seconds.
const GLIDE: f64 = 0.25;
const GLOW: f64 = 0.7;
/// How long the line through a finished card's title takes, from when it has landed.
const STRIKE: f64 = 0.5;
/// More cards than this at once (a sync, "archive all"): only the result is shown.
const AT_ONCE: usize = 4;

/// What says whether a card was moved itself, or only made room for one that was.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Seen {
    id: u64,
    updated_at: i64,
    priority: Priority,
}

type Columns = [Vec<Seen>; 3];

/// Where a card was drawn.
#[derive(Clone, Copy, Debug)]
struct Spot {
    rect: Rect,
    /// The part of the page its column shows cards in.
    view: Rangef,
}

impl Spot {
    /// The nearest place where the card is in sight: one far down a long column starts
    /// (or ends) at the edge of what is shown.
    fn in_sight(&self) -> Pos2 {
        let lowest = (self.view.max - self.rect.height()).max(self.view.min);
        pos2(
            self.rect.min.x,
            self.rect.min.y.clamp(self.view.min, lowest),
        )
    }
}

struct Run {
    /// `None`: it wasn't on the page (its column isn't shown).
    from: Option<Spot>,
    start: f64,
    /// Moved itself: drawn above the others. The others stay inside their column.
    flies: bool,
    /// When its glow is strongest.
    glow: Option<f64>,
    /// It was just finished: the line through its title is drawn once it is there (T-257).
    finished: bool,
    /// How far from its new place it started. Known once it has been laid out.
    by: Option<Vec2>,
}

/// A card on its way, to be drawn above the columns.
pub struct Flight {
    pub id: u64,
    pub at: Pos2,
    pub width: f32,
    pub opacity: f32,
}

/// How to draw a card this frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// In its place.
    Still,
    /// This far from its place.
    Off(Vec2),
    /// Not here: it is one of the [`Glide::flights`].
    Flies,
}

#[derive(Default)]
pub struct Glide {
    /// The last frame the board was drawn in, and what it showed.
    pass: u64,
    data: Option<u64>,
    view: u64,
    seen: Columns,
    now: f64,
    spots: Vec<(u64, Spot)>,
    runs: HashMap<u64, Run>,
    /// How tall each column's cards are together, and how tall they were (since when).
    heights: [f32; 3],
    shrinking: [Option<(f64, f32)>; 3],
    flights: Vec<Flight>,
    /// A card its column scrolls to when it is drawn next.
    reveal: Option<u64>,
}

impl Glide {
    /// Bring this card into view: the person just made it.
    pub fn reveal(&mut self, id: u64) {
        self.reveal = Some(id);
    }

    /// Is this the card to scroll to? Only says so once.
    pub fn revealed(&mut self, id: u64) -> bool {
        self.reveal.take_if(|r| *r == id).is_some()
    }

    /// Call before the board is drawn. `data`, `view`: numbers that change when the tasks
    /// change, and when what is shown of them does.
    pub fn begin(&mut self, ctx: &Context, board: &Board, data: u64, view: &View, view_nr: u64) {
        let pass = ctx.cumulative_pass_nr();
        let now = ctx.input(|i| i.time);
        // Another page, board, filter or order: not a card that moved.
        let same = self.pass + 1 == pass && self.view == view_nr && !theme::still(ctx);
        let changed = self.data != Some(data);
        let columns = (changed || !same).then(|| columns(board, view));
        self.start(same, now, columns);
        (self.pass, self.data, self.view) = (pass, Some(data), view_nr);
        if !self.runs.is_empty() {
            ctx.request_repaint();
        }
    }

    fn start(&mut self, same: bool, now: f64, columns: Option<Columns>) {
        self.now = now;
        self.flights.clear();
        let spots = std::mem::take(&mut self.spots);
        if !same {
            self.runs.clear();
            self.shrinking = [None; 3];
        }
        if let Some(columns) = columns {
            if same {
                match moved(&self.seen, &columns) {
                    Moved::Nothing => {}
                    Moved::Many => {
                        self.runs.clear();
                        self.shrinking = [None; 3];
                    }
                    Moved::Cards(ids) => self.set_off(&ids, &spots, &columns),
                }
            }
            self.seen = columns;
        }
        self.runs
            .retain(|_, r| now < r.start + GLIDE || r.glow.is_some_and(|peak| now < peak + GLOW));
        // Keep the memory for this frame's.
        self.spots = spots;
        self.spots.clear();
    }

    fn set_off(&mut self, ids: &[u64], spots: &[(u64, Spot)], columns: &Columns) {
        let now = self.now;
        let spots: HashMap<u64, Spot> = spots.iter().copied().collect();
        let mut old = std::mem::take(&mut self.runs);
        let done = place(Status::Done);
        let in_done = |columns: &Columns, id| columns[done].iter().any(|s| s.id == id);
        for card in columns.iter().flatten() {
            let id = card.id;
            let from = spots.get(&id).copied();
            // One that is still on its way goes on from where it is.
            let before = old.remove(&id);
            let moved = ids.contains(&id);
            let flying = before
                .as_ref()
                .is_some_and(|r| r.flies && now < r.start + GLIDE);
            let finished = if moved {
                in_done(columns, id) && !in_done(&self.seen, id)
            } else {
                before.as_ref().is_some_and(|r| r.finished)
            };
            let glow = if moved {
                // Not seen leaving: there is no way to show, only that it came.
                Some(if from.is_some() { now + GLIDE } else { now })
            } else {
                before.and_then(|r| r.glow)
            };
            if from.is_none() && glow.is_none() {
                continue;
            }
            self.runs.insert(
                id,
                Run {
                    from,
                    start: now,
                    flies: from.is_some() && (moved || flying),
                    glow,
                    finished,
                    by: None,
                },
            );
        }
        self.shrinking = self.heights.map(|h| Some((now, h)));
    }

    /// How much of the way is left, from 1 to 0: fast at first, then slowing down.
    fn left(&self, start: f64) -> f32 {
        let t = ((self.now - start) / GLIDE).clamp(0.0, 1.0) as f32;
        (1.0 - t).powi(4)
    }

    /// How to draw a card whose place is `slot`, in a column that shows `view`.
    pub fn card(&mut self, id: u64, slot: Rect, view: Rangef) -> Way {
        let here = Spot { rect: slot, view };
        let Some((flies, by, left)) = self.on_the_way(id, here) else {
            self.spots.push((id, here));
            return Way::Still;
        };
        let rect = slot.translate(by * left);
        if !flies {
            self.spots.push((id, Spot { rect, view }));
            return Way::Off(by * left);
        }
        let hidden = slot.bottom() < view.min || slot.top() > view.max;
        self.fly(id, here, by, left, hidden);
        Way::Flies
    }

    /// The same for a card in a column set aside, which shows none: it goes into the strip.
    pub fn in_strip(&mut self, id: u64, strip: Rect) {
        let view = strip.y_range();
        let spot = |width, height| Spot {
            rect: Rect::from_min_size(strip.min, vec2(width, height)),
            view,
        };
        let from = self.runs.get(&id).and_then(|r| r.from);
        let to = from.map_or(spot(strip.width(), 0.0), |f| {
            spot(f.rect.width(), f.rect.height())
        });
        match self.on_the_way(id, to) {
            Some((true, by, left)) => self.fly(id, to, by, left, true),
            _ => self.spots.push((id, spot(strip.width(), 0.0))),
        }
    }

    /// Whether it flies, how far away it started and how much of that is left.
    fn on_the_way(&mut self, id: u64, to: Spot) -> Option<(bool, Vec2, f32)> {
        let left = self.left(self.runs.get(&id)?.start);
        let run = self.runs.get_mut(&id)?;
        let from = run.from?;
        let by = *run.by.get_or_insert_with(|| {
            if run.flies {
                from.in_sight() - to.in_sight()
            } else {
                from.rect.min - to.rect.min
            }
        });
        (left > 0.0 && by != Vec2::ZERO).then_some((run.flies, by, left))
    }

    fn fly(&mut self, id: u64, to: Spot, by: Vec2, left: f32, fades: bool) {
        let at = to.in_sight() + by * left;
        let rect = Rect::from_min_size(at, to.rect.size());
        // Wherever it is now is in sight, should it be moved again on the way.
        let view = rect.y_range();
        self.spots.push((id, Spot { rect, view }));
        self.flights.push(Flight {
            id,
            at,
            width: rect.width(),
            opacity: if fades { left } else { 1.0 },
        });
    }

    /// The cards to draw above the columns, after the columns.
    pub fn flights(&mut self) -> Vec<Flight> {
        std::mem::take(&mut self.flights)
    }

    /// How strongly a card glows, from 0 to 1.
    pub fn glow(&self, id: u64) -> f32 {
        let Some(peak) = self.runs.get(&id).and_then(|r| r.glow) else {
            return 0.0;
        };
        let t = if self.now < peak {
            1.0 - (peak - self.now) / GLIDE
        } else {
            1.0 - (self.now - peak) / GLOW
        };
        t.clamp(0.0, 1.0) as f32
    }

    /// How much of the line through a finished card's title is drawn, from 0 to 1.
    pub fn struck(&self, id: u64) -> f32 {
        let run = self.runs.get(&id).filter(|r| r.finished);
        run.and_then(|r| r.glow).map_or(1.0, |landed| {
            ((self.now - landed) / STRIKE).clamp(0.0, 1.0) as f32
        })
    }

    /// What is saved about the view got this number, without the cards being shown in
    /// another way.
    pub fn same_view(&mut self, view_nr: u64) {
        self.view = view_nr;
    }

    /// A column's cards are this tall now. Returns how much taller to keep it for the
    /// moment, so cards on their way up aren't cut off.
    pub fn column(&mut self, status: Status, height: f32) -> f32 {
        let i = place(status);
        let extra = self.shrinking[i].map_or(0.0, |(start, was)| {
            (was - height).max(0.0) * self.left(start)
        });
        if extra <= 0.0 {
            self.shrinking[i] = None;
        }
        self.heights[i] = height + extra;
        extra
    }

    /// The card was let go here: it glides from the mouse, not from where it was taken.
    pub fn let_go(&mut self, id: u64, rect: Rect) {
        self.spots.retain(|(i, _)| *i != id);
        let view = rect.y_range();
        self.spots.push((id, Spot { rect, view }));
    }
}

fn columns(board: &Board, view: &View) -> Columns {
    let shown = view.shown_tags();
    let seen = |t: &Task| Seen {
        id: t.id,
        updated_at: t.updated_at,
        priority: t.priority,
    };
    Status::ALL.map(|s| {
        let cards = board.column(s, view.sort(s), &shown);
        cards.into_iter().map(seen).collect()
    })
}

#[derive(Debug, PartialEq)]
enum Moved {
    /// Every card is where it was.
    Nothing,
    /// These were moved. None: a card came or went, and the others make room.
    Cards(Vec<u64>),
    /// Too many to follow with the eyes.
    Many,
}

fn moved(old: &Columns, new: &Columns) -> Moved {
    let was: HashMap<u64, (usize, usize, Seen)> = old
        .iter()
        .enumerate()
        .flat_map(|(c, cards)| {
            cards
                .iter()
                .enumerate()
                .map(move |(i, s)| (s.id, (c, i, *s)))
        })
        .collect();
    let (mut ids, mut came, mut stayed) = (Vec::new(), 0, 0);
    for (c, cards) in new.iter().enumerate() {
        for (i, card) in cards.iter().enumerate() {
            let Some((old_c, old_i, before)) = was.get(&card.id) else {
                came += 1;
                continue;
            };
            stayed += 1;
            // In its own column a card only moves when it was changed; the others make room.
            if c != *old_c || (i != *old_i && card != before) {
                ids.push(card.id);
            }
        }
    }
    let went = was.len() - stayed;
    match ids.len() + came + went {
        0 => Moved::Nothing,
        1..=AT_ONCE => Moved::Cards(ids),
        _ => Moved::Many,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: f32 = 80.0;

    fn cols(ids: [&[u64]; 3], touched: &[u64]) -> Columns {
        ids.map(|c| {
            c.iter()
                .map(|&id| Seen {
                    id,
                    updated_at: i64::from(touched.contains(&id)),
                    priority: Priority::Medium,
                })
                .collect()
        })
    }

    /// Draws one frame of a page 300 high; returns how each card was drawn.
    fn draw(g: &mut Glide, now: f64, c: Option<&Columns>) -> HashMap<u64, Way> {
        g.start(true, now, c.cloned());
        let mut ways = HashMap::new();
        for (x, col) in g.seen.clone().iter().enumerate() {
            for (y, s) in col.iter().enumerate() {
                let min = pos2(x as f32 * 200.0, y as f32 * H);
                let slot = Rect::from_min_size(min, vec2(190.0, H));
                ways.insert(s.id, g.card(s.id, slot, Rangef::new(0.0, 300.0)));
            }
            g.column(Status::ALL[x], col.len() as f32 * H);
        }
        ways
    }

    fn board() -> Glide {
        let mut g = Glide::default();
        g.start(false, 0.0, Some(cols([&[1, 2, 3], &[4], &[]], &[])));
        draw(&mut g, 0.0, None);
        g
    }

    #[test]
    fn tells_a_moved_card_from_those_that_make_room() {
        let old = cols([&[1, 2, 3], &[4], &[]], &[]);
        let to = |ids, touched| moved(&old, &cols(ids, touched));
        assert_eq!(to([&[1, 2, 3], &[4], &[]], &[2]), Moved::Nothing);
        assert_eq!(to([&[2, 3], &[1, 4], &[]], &[1]), Moved::Cards(vec![1]));
        // Higher priority: up in its own column.
        assert_eq!(to([&[3, 1, 2], &[4], &[]], &[3]), Moved::Cards(vec![3]));
        // Created, and archived or deleted.
        assert_eq!(to([&[9, 1, 2, 3], &[4], &[]], &[9]), Moved::Cards(vec![]));
        assert_eq!(to([&[2, 3], &[4], &[]], &[]), Moved::Cards(vec![]));
        assert_eq!(to([&[], &[], &[]], &[]), Moved::Cards(vec![]));
        assert_eq!(to([&[5, 6], &[7], &[]], &[]), Moved::Many);
    }

    #[test]
    fn a_moved_card_flies_the_others_make_room_and_then_all_is_still() {
        let mut g = board();
        let ways = draw(&mut g, 1.0, Some(&cols([&[2, 3], &[1, 4], &[]], &[1])));
        assert_eq!(ways[&1], Way::Flies);
        assert_eq!(ways[&2], Way::Off(vec2(0.0, H)));
        assert_eq!(ways[&4], Way::Off(vec2(0.0, -H)));
        // It starts exactly where it was.
        assert_eq!(g.flights()[0].at, pos2(0.0, 0.0));
        // The column it left doesn't cut off the last card on its way up.
        assert!((g.heights[0] - 3.0 * H).abs() < 0.1);

        let ways = draw(&mut g, 1.0 + GLIDE, None);
        assert!(ways.values().all(|w| *w == Way::Still));
        assert!((g.glow(1) - 1.0).abs() < 0.01 && g.glow(2) == 0.0);
        assert!((g.heights[0] - 2.0 * H).abs() < 0.1);
        draw(&mut g, 1.0 + GLIDE + GLOW, None);
        assert!(g.runs.is_empty(), "no more frames are asked for");
    }

    #[test]
    fn the_line_through_a_title_is_drawn_when_the_card_has_landed() {
        let mut g = board();
        draw(&mut g, 1.0, Some(&cols([&[2, 3], &[4], &[1]], &[1])));
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(g.struck(1), 0.0) && near(g.struck(4), 1.0));
        draw(&mut g, 1.0 + GLIDE, None);
        assert!(near(g.struck(1), 0.0));
        draw(&mut g, 1.0 + GLIDE + STRIKE / 2.0, None);
        assert!(near(g.struck(1), 0.5));
        // Another card changes meanwhile: it goes on.
        draw(&mut g, 1.5, Some(&cols([&[3], &[4, 2], &[1]], &[1, 2])));
        assert!(near(g.struck(1), 0.5) && near(g.struck(2), 1.0));
        draw(&mut g, 1.0 + GLIDE + STRIKE, None);
        assert!(near(g.struck(1), 1.0));
    }

    #[test]
    fn moved_again_on_the_way_it_goes_on_from_where_it_is() {
        let mut g = board();
        draw(&mut g, 1.0, Some(&cols([&[2, 3], &[1, 4], &[]], &[1])));
        draw(&mut g, 1.05, None);
        let at = g.flights()[0].at;
        assert!(at.x > 0.0 && at.x < 200.0);
        // The next move comes before the first one is over.
        draw(&mut g, 1.06, Some(&cols([&[2, 3], &[4], &[1]], &[1])));
        // `powi` rounds differently from one system to another.
        assert!(g.flights()[0].at.distance(at) < 0.01);
    }

    #[test]
    fn many_at_once_and_other_pages_only_show_the_result() {
        let mut g = board();
        let many = cols([&[], &[], &[5, 6, 7]], &[]);
        let ways = draw(&mut g, 1.0, Some(&many));
        assert!(ways.values().all(|w| *w == Way::Still) && g.runs.is_empty());

        let mut g = board();
        g.start(false, 1.0, Some(cols([&[2, 3], &[1, 4], &[]], &[1])));
        assert!(g.runs.is_empty());
    }

    #[test]
    fn from_far_down_a_column_and_into_a_strip() {
        let mut g = Glide::default();
        let long: Vec<u64> = (1..=20).collect();
        g.start(false, 0.0, Some(cols([&long, &[], &[]], &[])));
        draw(&mut g, 0.0, None);
        let to = cols([&long[..19], &[], &[20]], &[20]);
        g.start(true, 1.0, Some(to));
        let strip = Rect::from_min_size(pos2(400.0, 0.0), vec2(40.0, 300.0));
        g.in_strip(20, strip);
        let f = &g.flights()[0];
        // It comes in at the bottom of what the column shows, as wide as it was.
        assert_eq!((f.at, f.width), (pos2(0.0, 300.0 - H), 190.0));
    }
}
