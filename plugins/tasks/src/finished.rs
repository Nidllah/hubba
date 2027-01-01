//! What was finished since the person last looked: the line in Done between new and seen
//! (T-257), and what became of the last card in a column that is empty now (T-255).

use std::collections::{BTreeMap, HashMap};

use hubba_core::egui::{self, Align2, Sense, Stroke};
use hubba_core::theme::{self, soft, Palette};

use crate::model::{Board, Status, Task};
use crate::view::place;

/// Looked at this long (seconds), what is in Done has been seen. Less is only passing by.
const A_LOOK: f64 = 1.0;
/// How high the line in Done is, with its words.
const LINE_H: f32 = 18.0;

/// The person's time with Done in front of them, or away from it.
#[derive(Default)]
pub struct Finished {
    /// The last frame the board was drawn in, and which board.
    pass: u64,
    board: String,
    /// Is Done on the page, in the window the person is in?
    looking: bool,
    /// When that began or ended: `ctx` time, and the clock's.
    at: (f64, i64),
    /// Everything finished until then had been seen before. `None`: no line.
    seen: Option<i64>,
    /// When the newest card in Done was finished, and the numbers that change when that may.
    newest: ((u64, u64), Option<i64>),
    /// The cards To do and In progress had when they last had any, per board.
    last: HashMap<String, [Vec<u64>; 2]>,
}

/// A frame of the board, for [`Finished::begin`].
pub struct Now<'a> {
    pub pass: u64,
    /// `ctx` time, and the clock's.
    pub time: f64,
    pub unix: i64,
    /// The open board, as [`crate::model::tag_key`] writes it.
    pub board: &'a str,
    pub looking: bool,
    /// When the newest card in Done was finished.
    pub newest: Option<i64>,
}

impl Finished {
    /// `find`, but only when the tasks or what is shown of them changed (`data`).
    pub fn newest(&mut self, data: (u64, u64), find: impl FnOnce() -> Option<i64>) -> Option<i64> {
        if self.pass == 0 || self.newest.0 != data {
            self.newest = (data, find());
        }
        self.newest.1
    }

    /// Call before the board is drawn. `seen`: [`crate::view::View::done_seen`]. Returns
    /// what to put there for this board, if that changes, and when to draw again to find out.
    pub fn begin(&mut self, now: &Now, seen: &BTreeMap<String, i64>) -> (Option<i64>, Option<f64>) {
        let before = seen.get(now.board).copied();
        let same = self.pass + 1 == now.pass && self.board == now.board;
        if !same || self.looking != now.looking {
            // The line stays where it is for as long as the person looks.
            self.seen = before;
            self.at = (now.time, now.unix);
            self.looking = now.looking;
            now.board.clone_into(&mut self.board);
        }
        self.pass = now.pass;
        let Some(newest) = now.newest.filter(|n| before.is_none_or(|b| *n > b)) else {
            return (None, None);
        };
        if before.is_none() {
            // The first time there is nothing to compare with.
            return (Some(newest), None);
        }
        if !now.looking {
            return (None, None);
        }
        let left = A_LOOK - (now.time - self.at.0);
        // Finished while they look: seen at once.
        if left <= 0.0 || newest > self.at.1 {
            (Some(newest), None)
        } else {
            (None, Some(left))
        }
    }

    /// The line goes above this card in Done, which has the latest finished first.
    pub fn line(&self, cards: &[&Task]) -> Option<u64> {
        let seen = self.seen?;
        let at = cards.iter().position(|t| t.status_changed_at() <= seen)?;
        let oldest_new = cards[at.checked_sub(1)?];
        // Those finished in front of the person need no line.
        let new = !self.looking || oldest_new.status_changed_at() <= self.at.1;
        new.then(|| cards[at].id)
    }

    /// A column has these cards now. If that is none: the last one it had, when that is
    /// done.
    pub fn last_of<'a>(
        &mut self,
        board: &'a Board,
        name: &str,
        status: Status,
        cards: &[&Task],
    ) -> Option<&'a Task> {
        let i = place(status);
        if i > 1 {
            return None;
        }
        if cards.is_empty() {
            let ids = &self.last.get(name)?[i];
            let done = |t: &&Task| t.status == Status::Done && !t.is_archived();
            let left = ids.iter().filter_map(|id| board.get(*id)).filter(done);
            return left.max_by_key(|t| t.status_changed_at());
        }
        if !self.last.contains_key(name) {
            self.last
                .insert(name.to_owned(), <[Vec<u64>; 2]>::default());
        }
        let ids = &mut self.last.get_mut(name)?[i];
        if !ids.iter().eq(cards.iter().map(|t| &t.id)) {
            ids.clear();
            ids.extend(cards.iter().map(|t| t.id));
        }
        None
    }

    /// Tasks got new numbers, old to new (see `UiState::renumbered`).
    pub fn renumbered(&mut self, moved: &HashMap<u64, u64>) {
        for id in self.last.values_mut().flatten().flatten() {
            *id = moved.get(id).copied().unwrap_or(*id);
        }
    }
}

/// The line between the cards that are new and those seen before.
pub fn seen_line(ui: &mut egui::Ui, p: &Palette) {
    let size = egui::vec2(ui.available_width(), LINE_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let font = egui::FontId::proportional(p.size.small);
    let c = rect.center();
    let words = painter.text(c, Align2::CENTER_CENTER, "seen before", font, p.accent);
    let line = Stroke::new(1.0, soft(p.accent, 0.8));
    painter.hline(rect.left()..=words.left() - 10.0, c.y, line);
    painter.hline(words.right() + 10.0..=rect.right(), c.y, line);
}

/// In an empty column: "“Bake a loaf” is done. View in Done". Returns whether that was
/// clicked.
pub fn last_card(ui: &mut egui::Ui, p: &Palette, t: &Task) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let text = format!("✓ “{}” is done.", few_words(&t.title, 60));
        ui.label(egui::RichText::new(text).color(p.muted));
        theme::text_button(ui, "View in Done", p.size.body, theme::Tone::Link).clicked()
    })
    .inner
}

/// The first words of a title, with "…" if that isn't all of it. At most `most` letters.
pub fn few_words(title: &str, most: usize) -> String {
    let title = title.trim();
    let Some((cut, _)) = title.char_indices().nth(most) else {
        return title.to_owned();
    };
    // A word is only cut in two when it is the first one.
    let whole = if title[cut..].starts_with(char::is_whitespace) {
        cut
    } else {
        title[..cut].rfind(char::is_whitespace).unwrap_or(cut)
    };
    let end = |c: char| c.is_whitespace() || ",.;:-–(".contains(c);
    format!("{}…", title[..whole].trim_end_matches(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tasks finished at these times, as Done shows them.
    fn done(times: &[i64]) -> Vec<Task> {
        let mut b = Board::default();
        let mut tasks: Vec<Task> = times
            .iter()
            .map(|at| {
                let t = b.create("x");
                t.set_status(Status::Done);
                t.updated_at = *at;
                t.clone()
            })
            .collect();
        tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        tasks
    }

    struct Person {
        f: Finished,
        seen: BTreeMap<String, i64>,
        pass: u64,
    }

    impl Person {
        /// One frame. Returns when the newest card under the line was finished.
        fn frame(&mut self, unix: i64, looking: bool, tasks: &[Task]) -> Option<i64> {
            self.pass += 1;
            let now = Now {
                pass: self.pass,
                time: unix as f64,
                unix,
                board: "web",
                looking,
                newest: tasks.first().map(Task::status_changed_at),
            };
            if let (Some(at), _) = self.f.begin(&now, &self.seen) {
                self.seen.insert("web".into(), at);
            }
            let cards: Vec<&Task> = tasks.iter().collect();
            let id = self.f.line(&cards)?;
            tasks.iter().find(|t| t.id == id).map(|t| t.updated_at)
        }
    }

    fn person() -> Person {
        Person {
            f: Finished::default(),
            seen: BTreeMap::new(),
            pass: 0,
        }
    }

    #[test]
    fn the_line_is_above_what_was_seen_and_goes_after_a_look() {
        let mut p = person();
        let old = done(&[10, 20]);
        assert_eq!(p.frame(100, true, &old), None, "the first time");
        // Away, and two are finished meanwhile.
        p.frame(110, false, &old);
        let new = done(&[10, 20, 120, 130]);
        assert_eq!(p.frame(131, false, &new), Some(20));
        // Back: it stays for as long as they look, also when more is finished.
        assert_eq!(p.frame(140, true, &new), Some(20));
        assert_eq!(p.frame(150, true, &new), Some(20));
        let more = done(&[10, 20, 120, 130, 155]);
        assert_eq!(p.frame(156, true, &more), Some(20));
        assert_eq!(p.seen["web"], 155);
        assert_eq!(p.frame(160, false, &more), None);
        assert_eq!(p.frame(170, true, &more), None);
    }

    #[test]
    fn no_line_for_what_is_finished_while_they_look() {
        let mut p = person();
        p.frame(100, true, &done(&[10]));
        let own = done(&[10, 105]);
        assert_eq!(p.frame(105, true, &own), None);
        assert_eq!(p.seen["web"], 105);
        assert_eq!(p.frame(106, false, &own), None);
    }

    #[test]
    fn passing_by_is_not_a_look() {
        let mut p = person();
        p.frame(100, false, &done(&[10]));
        let new = done(&[10, 105]);
        assert_eq!(p.frame(110, true, &new), Some(10));
        assert_eq!(p.frame(110, false, &new), Some(10));
        assert_eq!(p.frame(120, true, &new), Some(10));
        assert_eq!(p.frame(121, true, &new), Some(10));
        assert_eq!(p.frame(122, false, &new), None);
    }

    #[test]
    fn an_empty_column_knows_its_last_card() {
        let mut f = Finished::default();
        let mut b = Board::default();
        let (one, two) = (b.create("One").id, b.create("Two").id);
        let todo = Status::Todo;
        let mut last = |b: &Board| {
            let cards = b.column(todo, crate::model::Sort::Oldest, &[]);
            f.last_of(b, "web", todo, &cards).map(|t| t.title.clone())
        };
        assert_eq!(last(&b), None);
        b.get_mut(one).unwrap().set_status(Status::Done);
        assert_eq!(last(&b), None, "there is one left");
        b.get_mut(two).unwrap().set_status(Status::InProgress);
        assert_eq!(last(&b), None, "it isn't done yet");
        b.get_mut(two).unwrap().set_status(Status::Done);
        assert_eq!(last(&b).as_deref(), Some("Two"));
        b.set_archived(&[two], true);
        assert_eq!(last(&b), None);
    }

    #[test]
    fn a_few_words_of_a_title() {
        let few = |t| few_words(t, 24);
        assert_eq!(few("Bake a loaf"), "Bake a loaf");
        assert_eq!(
            few("One tap less to reach allergy filter"),
            "One tap less to reach…"
        );
        assert_eq!(
            few("Exactly twenty-four, yes and more"),
            "Exactly twenty-four, yes…"
        );
        assert_eq!(
            few("Räksmörgåsräksmörgåsräksmörgås"),
            "Räksmörgåsräksmörgåsräks…"
        );
        assert_eq!(
            few("A card that stops here, - and goes on"),
            "A card that stops here…"
        );
    }
}
