//! How the board is shown on this computer: the tag filter and each column's order.
//! Saved as `view.json` (not synced: each computer keeps its own view).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{tag_key, Sort, Status};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Only cards that have all of these tags are shown. Empty = all cards.
    #[serde(default)]
    pub filter: Vec<String>,
    /// Order per column; a missing column uses [`Sort::default_for`].
    #[serde(default)]
    pub sort_todo: Option<Sort>,
    #[serde(default)]
    pub sort_in_progress: Option<Sort>,
    #[serde(default)]
    pub sort_done: Option<Sort>,
    /// Help ("?") boxes opened at least once on this computer, e.g. "task". Until then
    /// the ? is blue so it isn't missed; after that it fades.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub help_seen: Vec<String>,
    /// The board open on this computer (its name). None only until there is a board:
    /// one is always open (T-59, there is no "all tasks").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// The boards opened on this computer (their [`tag_key`]), the last one first (T-270).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_boards: Vec<String>,
    /// Is Done folded (T-60): a few cards that fade out? None = the default (folded).
    /// The other columns can't be: they are as long as their cards (T-191).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed_done: Option<bool>,
    /// Columns set aside as a slim strip at their place (T-60). Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aside: Vec<Status>,
    /// How wide each column is (To do, In progress, Done) compared to the others, in
    /// percent (T-176). None = [`NORMAL_WIDTH`].
    #[serde(default, skip_serializing_if = "all_default")]
    pub widths: [Option<f32>; 3],
    /// How much of a folded column's cards shows, in points (T-176). None =
    /// [`FOLD_HEIGHT`].
    #[serde(default, skip_serializing_if = "all_default")]
    pub fold_heights: [Option<f32>; 3],
    /// How wide the open task's panel is, in points (T-239). None = [`PANEL_WIDTH`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_width: Option<f32>,
    /// Leave out the sentence from the newest note on every card (T-232).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_card_notes: bool,
    /// Notes being written but not added yet, by task id (T-92). Saved as you type so
    /// nothing is lost; added to the task when you leave it (or at the next start).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub note_drafts: std::collections::BTreeMap<u64, String>,
}

/// How many boards [`View::recent_boards`] remembers.
const RECENT_BOARDS: usize = 20;
/// A column's width until someone drags its edge.
pub const NORMAL_WIDTH: f32 = 100.0;
/// What a column's width can be set to (see [`View::widths`]).
pub const WIDTH_RANGE: std::ops::RangeInclusive<f32> = 10.0..=1000.0;
/// How much of a folded column's cards shows until someone drags its bottom edge.
pub const FOLD_HEIGHT: f32 = 200.0;
/// What a folded column's height can be set to (see [`View::fold_heights`]).
pub const FOLD_RANGE: std::ops::RangeInclusive<f32> = 80.0..=5000.0;
/// How wide the open task's panel is until someone drags its edge.
pub const PANEL_WIDTH: f32 = 380.0;
/// What it can be set to (see [`View::panel_width`]).
pub const PANEL_RANGE: std::ops::RangeInclusive<f32> = 300.0..=600.0;

fn all_default(v: &[Option<f32>; 3]) -> bool {
    v.iter().all(Option::is_none)
}

/// The column's place on the board, from the left.
pub fn place(s: Status) -> usize {
    match s {
        Status::Todo => 0,
        Status::InProgress => 1,
        Status::Done => 2,
    }
}

/// Can this column be folded, and its height chosen? Only Done, which keeps growing. To do
/// and In progress are as long as their cards (T-191).
pub fn can_fold(s: Status) -> bool {
    s == Status::Done
}

/// Kept in range and without a long tail of decimals in `view.json`.
fn tidy(v: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    (v.clamp(*range.start(), *range.end()) * 10.0).round() / 10.0
}

/// Share `room` points between columns by their `widths`. No column gets less than
/// `min`, unless there isn't room for that: then they are all as wide.
pub fn share_room(widths: &[f32], room: f32, min: f32) -> Vec<f32> {
    let min = min.min(room / widths.len().max(1) as f32).max(0.0);
    let mut narrow = vec![false; widths.len()];
    loop {
        let (mut left, mut total) = (room, 0.0);
        for (w, narrow) in widths.iter().zip(&narrow) {
            if *narrow {
                left -= min;
            } else {
                total += w;
            }
        }
        // Columns that would get too little take `min`; the rest share what is left.
        let mut changed = false;
        for (w, narrow) in widths.iter().zip(&mut narrow) {
            if !*narrow && left * w / total < min - 0.01 {
                *narrow = true;
                changed = true;
            }
        }
        if !changed {
            let wide = |w: &f32| (left * w / total).floor();
            return widths
                .iter()
                .zip(&narrow)
                .map(|(w, narrow)| if *narrow { min.floor() } else { wide(w) })
                .collect();
        }
    }
}

impl View {
    /// Tasks got new numbers, old to new: their unfinished notes stay with them.
    pub fn renumbered(&mut self, moved: &HashMap<u64, u64>) {
        self.note_drafts = std::mem::take(&mut self.note_drafts)
            .into_iter()
            .map(|(id, text)| (moved.get(&id).copied().unwrap_or(id), text))
            .collect();
    }

    pub fn width(&self, s: Status) -> f32 {
        self.widths[place(s)].map_or(NORMAL_WIDTH, |w| tidy(w, WIDTH_RANGE))
    }

    /// None = back to normal.
    pub fn set_width(&mut self, s: Status, width: Option<f32>) {
        self.widths[place(s)] = width.map(|w| tidy(w, WIDTH_RANGE));
    }

    /// How much of Done shows while it is folded.
    pub fn fold_height(&self, s: Status) -> f32 {
        self.fold_heights[place(s)].map_or(FOLD_HEIGHT, |h| tidy(h, FOLD_RANGE))
    }

    /// None = back to normal.
    pub fn set_fold_height(&mut self, s: Status, height: Option<f32>) {
        self.fold_heights[place(s)] = height.map(|h| tidy(h, FOLD_RANGE));
    }

    pub fn panel_width(&self) -> f32 {
        self.panel_width
            .map_or(PANEL_WIDTH, |w| tidy(w, PANEL_RANGE))
    }

    /// None = back to normal.
    pub fn set_panel_width(&mut self, width: Option<f32>) {
        self.panel_width = width.map(|w| tidy(w, PANEL_RANGE));
    }

    fn slot(&mut self, s: Status) -> &mut Option<Sort> {
        match s {
            Status::Todo => &mut self.sort_todo,
            Status::InProgress => &mut self.sort_in_progress,
            Status::Done => &mut self.sort_done,
        }
    }

    pub fn sort(&self, s: Status) -> Sort {
        let v = match s {
            Status::Todo => self.sort_todo,
            Status::InProgress => self.sort_in_progress,
            Status::Done => self.sort_done,
        };
        v.unwrap_or(Sort::default_for(s))
    }

    /// Is this column folded? Done is until someone opens it, the others never are.
    pub fn collapsed(&self, s: Status) -> bool {
        can_fold(s) && self.collapsed_done.unwrap_or(true)
    }

    /// Does nothing for a column that can't be folded (see [`can_fold`]).
    pub fn set_collapsed(&mut self, s: Status, collapsed: bool) {
        if can_fold(s) {
            self.collapsed_done = Some(collapsed);
        }
    }

    /// Is this column set aside as a slim strip?
    pub fn is_aside(&self, s: Status) -> bool {
        self.aside.contains(&s)
    }

    pub fn set_aside(&mut self, s: Status, aside: bool) {
        self.aside.retain(|x| *x != s);
        if aside {
            self.aside.push(s);
        }
    }

    pub fn set_sort(&mut self, s: Status, sort: Sort) {
        *self.slot(s) = Some(sort);
    }

    /// Is `board` the one opened last, as far as [`View::opened`] knows?
    pub fn is_latest(&self, board: &str) -> bool {
        self.recent_boards.first() == Some(&tag_key(board))
    }

    /// `board` is on screen now: first among the recent ones.
    pub fn opened(&mut self, board: &str) {
        let key = tag_key(board);
        self.recent_boards.retain(|b| *b != key);
        self.recent_boards.insert(0, key);
        self.recent_boards.truncate(RECENT_BOARDS);
    }

    /// A board got a new name: it is still the open one, and as recent as it was.
    pub fn board_renamed(&mut self, old: &str, new: &str) {
        let (from, to) = (tag_key(old), tag_key(new));
        if self.board.as_deref().is_some_and(|b| tag_key(b) == from) {
            self.board = Some(new.to_owned());
        }
        if from != to && self.recent_boards.contains(&from) {
            self.recent_boards.retain(|b| *b != to);
            for b in &mut self.recent_boards {
                if *b == from {
                    b.clone_from(&to);
                }
            }
        }
    }

    /// `names` with the boards opened last first; the others keep their order.
    pub fn by_recent(&self, mut names: Vec<String>) -> Vec<String> {
        let place = |n: &String| {
            let key = tag_key(n);
            let at = self.recent_boards.iter().position(|b| *b == key);
            at.unwrap_or(usize::MAX)
        };
        names.sort_by_cached_key(place);
        names
    }

    /// The tags a card must have to be shown: the tag filter plus the open board.
    pub fn shown_tags(&self) -> Vec<String> {
        let mut v = self.filter.clone();
        if let Some(b) = &self.board {
            if !v.iter().any(|t| tag_key(t) == tag_key(b)) {
                v.push(b.clone());
            }
        }
        v
    }

    pub fn is_filtered_by(&self, tag: &str) -> bool {
        self.filter.iter().any(|t| tag_key(t) == tag_key(tag))
    }

    /// A plain click on a tag: show only that tag, or everything if it was the only one.
    pub fn click_tag(&mut self, tag: &str) {
        if self.filter.len() == 1 && self.is_filtered_by(tag) {
            self.filter.clear();
        } else {
            self.filter = vec![tag.to_owned()];
        }
    }

    /// Ctrl+click on a tag: add it to the filter, or take it out.
    pub fn toggle_tag(&mut self, tag: &str) {
        if self.is_filtered_by(tag) {
            self.filter.retain(|t| tag_key(t) != tag_key(tag));
        } else {
            self.filter.push(tag.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_on_tags() {
        let mut v = View::default();
        v.click_tag("issue");
        assert_eq!(v.filter, ["issue"]);
        v.toggle_tag("HA");
        assert_eq!(v.filter, ["issue", "HA"]);
        v.toggle_tag("ha");
        assert_eq!(v.filter, ["issue"]);
        v.click_tag("Issue");
        assert!(v.filter.is_empty(), "clicking the only filter clears it");
        v.toggle_tag("ui");
        v.toggle_tag("agent");
        v.click_tag("ui");
        assert_eq!(v.filter, ["ui"], "a plain click keeps just that tag");
    }

    #[test]
    fn recent_boards_come_first() {
        let names = || {
            ["Garden", "Home", "Ideas", "Web"]
                .map(str::to_owned)
                .to_vec()
        };
        let mut v = View::default();
        assert_eq!(
            v.by_recent(names()),
            names(),
            "nothing opened yet: as they were"
        );
        for b in ["Web", "Ideas", "web"] {
            v.opened(b);
        }
        assert!(v.is_latest("Web"));
        assert_eq!(v.by_recent(names()), ["Web", "Ideas", "Garden", "Home"]);
        v.board = Some("Web".into());
        v.board_renamed("Ideas", "Plans");
        assert_eq!(v.recent_boards, ["web", "plans"]);
        assert_eq!(v.board.as_deref(), Some("Web"));
        v.board_renamed("web", "Site");
        assert_eq!(v.recent_boards, ["site", "plans"]);
        assert_eq!(v.board.as_deref(), Some("Site"));
        (0..50).for_each(|i| v.opened(&i.to_string()));
        assert_eq!(v.recent_boards.len(), RECENT_BOARDS);
    }

    #[test]
    fn sort_defaults() {
        let mut v = View::default();
        assert_eq!(v.sort(Status::Todo), Sort::Priority);
        assert_eq!(v.sort(Status::Done), Sort::Finished);
        v.set_sort(Status::Done, Sort::Oldest);
        assert_eq!(v.sort(Status::Done), Sort::Oldest);
    }

    #[test]
    fn done_starts_folded_and_choice_is_kept() {
        let mut v = View::default();
        assert!(v.collapsed(Status::Done));
        assert!(!v.collapsed(Status::Todo));
        v.set_collapsed(Status::Done, false);
        let back: View = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!(!back.collapsed(Status::Done));
    }

    /// To do and In progress could be folded before T-191: a view saved then still opens,
    /// with those columns as long as their cards.
    #[test]
    fn only_done_can_be_folded() {
        let old = r#"{"collapsed_todo":true,"collapsed_in_progress":true,
            "collapsed_done":true,"fold_heights":[300.0,null,420.0]}"#;
        let mut v: View = serde_json::from_str(old).unwrap();
        assert_eq!(Status::ALL.map(|s| v.collapsed(s)), [false, false, true]);
        assert!((v.fold_height(Status::Done) - 420.0).abs() < 0.01);
        v.set_collapsed(Status::Todo, true);
        assert!(!v.collapsed(Status::Todo));
    }

    #[test]
    fn aside_columns() {
        let mut v = View::default();
        assert!(!v.is_aside(Status::Done));
        v.set_aside(Status::Done, true);
        v.set_aside(Status::Done, true);
        assert_eq!(v.aside, [Status::Done]);
        let back: View = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!(back.is_aside(Status::Done));
        v.set_aside(Status::Done, false);
        assert!(v.aside.is_empty());
    }

    #[test]
    fn sizes_are_kept_and_reset() {
        let mut v = View::default();
        let text = serde_json::to_string(&v).unwrap();
        assert!(!text.contains("widths") && !text.contains("fold_heights"));
        v.set_width(Status::Todo, Some(149.96));
        v.set_fold_height(Status::Done, Some(20.0));
        let mut back: View = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!((back.width(Status::Todo) - 150.0).abs() < 0.01);
        assert!((back.width(Status::Done) - NORMAL_WIDTH).abs() < 0.01);
        assert!((back.fold_height(Status::Done) - FOLD_RANGE.start()).abs() < 0.01);
        back.set_width(Status::Todo, None);
        back.set_fold_height(Status::Done, None);
        assert_eq!(back, View::default());
    }

    #[test]
    fn columns_share_the_room() {
        assert_eq!(share_room(&[100.0; 3], 900.0, 200.0), [300.0; 3]);
        assert_eq!(
            share_room(&[200.0, 100.0, 100.0], 1000.0, 200.0),
            [500.0, 250.0, 250.0]
        );
        assert_eq!(
            share_room(&[800.0, 100.0, 100.0], 1000.0, 200.0),
            [600.0, 200.0, 200.0],
            "never narrower than the least"
        );
        assert_eq!(
            share_room(&[500.0, 200.0, 100.0], 800.0, 200.0),
            [400.0, 200.0, 200.0],
            "one column at its least can push the next one there"
        );
        assert_eq!(
            share_room(&[500.0, 100.0, 100.0], 300.0, 200.0),
            [100.0; 3],
            "too little room: all the same"
        );
        assert!(share_room(&[], 300.0, 200.0).is_empty());
    }
}
