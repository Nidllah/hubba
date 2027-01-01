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
    /// The boards opened on this computer (their [`tag_key`]), the last one first. Kept
    /// until T-273; now only read once, to choose the first ones for [`Self::menu`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_boards: Vec<String>,
    /// The list of boards in the sidebar (T-273).
    #[serde(default, skip_serializing_if = "Menu::is_new")]
    pub menu: Menu,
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
    /// A soft click when the person drops a card in Done (T-256).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done_sound: bool,
    /// Per board (its [`tag_key`]): when the newest card was finished that the person has
    /// seen in Done. Newer ones are above a line there (T-257).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub done_seen: std::collections::BTreeMap<String, i64>,
    /// Notes being written but not added yet, by task id (T-92). Saved as you type so
    /// nothing is lost; added to the task when you leave it (or at the next start).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub note_drafts: std::collections::BTreeMap<u64, String>,
    /// Those of [`Self::note_drafts`] whose task was closed with Esc, which never sends
    /// anything (T-261): they wait on their card until the task is opened and left in
    /// another way.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub kept_drafts: std::collections::BTreeSet<u64>,
}

/// The boards in the sidebar (T-273), by their [`tag_key`]. It never changes by itself
/// because of which board is used: only new boards are added, where there is room.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Menu {
    /// Listed, in the order the person gave them. May name boards that are in the trash:
    /// they get their place back when they are restored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<String>,
    /// Put away under "10 more".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<String>,
    /// The whole list is folded away with the arrow.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
}

/// So many boards are listed by themselves; the next ones are put under "more". The person
/// can list more than that.
pub const MENU_FULL: usize = 5;

impl Menu {
    fn is_new(&self) -> bool {
        *self == Self::default()
    }

    pub fn has(&self, key: &str) -> bool {
        self.shown.iter().chain(&self.more).any(|k| k == key)
    }

    /// Give the boards that have none a place. `boards`: the keys of all there are.
    /// `recent`: which ones to list if there never was a list.
    fn settle(&mut self, boards: &[String], recent: &[String]) {
        if self.shown.is_empty() && self.more.is_empty() {
            let age = |b: &&String| recent.iter().position(|r| r == *b).unwrap_or(usize::MAX);
            let mut first: Vec<&String> = boards.iter().collect();
            first.sort_by_key(age);
            first.truncate(MENU_FULL);
            let (shown, more) = boards.iter().cloned().partition(|b| first.contains(&b));
            (self.shown, self.more) = (shown, more);
            return;
        }
        for b in boards {
            if !self.has(b) {
                let listed = self.shown.iter().filter(|k| boards.contains(k)).count();
                let to = if listed < MENU_FULL {
                    &mut self.shown
                } else {
                    &mut self.more
                };
                to.push(b.clone());
            }
        }
    }

    fn take(&mut self, key: &str) {
        self.shown.retain(|k| k != key);
        self.more.retain(|k| k != key);
    }

    /// "Hide under More". No other board takes its place.
    pub fn hide(&mut self, key: &str) {
        self.take(key);
        self.more.push(key.to_owned());
    }

    /// "Show in menu": last in the list.
    pub fn show(&mut self, key: &str) {
        self.take(key);
        self.shown.push(key.to_owned());
    }

    /// Dragged to just before `before`, or last.
    pub fn move_before(&mut self, key: &str, before: Option<&str>) {
        if before == Some(key) {
            return;
        }
        self.take(key);
        let at = before.and_then(|b| self.shown.iter().position(|k| k == b));
        let at = at.unwrap_or(self.shown.len());
        self.shown.insert(at, key.to_owned());
    }

    fn renamed(&mut self, from: &str, to: &str) {
        if from == to || !self.has(from) {
            return;
        }
        self.take(to);
        for k in self.shown.iter_mut().chain(&mut self.more) {
            if k == from {
                to.clone_into(k);
            }
        }
    }
}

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
    /// What is written in a task's note field so far. Nothing there: no draft.
    pub fn set_draft(&mut self, id: u64, text: &str) {
        if text.trim().is_empty() {
            self.drop_draft(id);
        } else {
            self.note_drafts.insert(id, text.to_owned());
        }
    }

    pub fn drop_draft(&mut self, id: u64) {
        self.note_drafts.remove(&id);
        self.kept_drafts.remove(&id);
    }

    /// The unfinished note that waits on a task's card (see [`Self::kept_drafts`]).
    pub fn kept_draft(&self, id: u64) -> Option<&str> {
        let kept = self.kept_drafts.contains(&id);
        self.note_drafts
            .get(&id)
            .filter(|_| kept)
            .map(String::as_str)
    }

    /// Tasks got new numbers, old to new: their unfinished notes stay with them.
    pub fn renumbered(&mut self, moved: &HashMap<u64, u64>) {
        self.note_drafts = std::mem::take(&mut self.note_drafts)
            .into_iter()
            .map(|(id, text)| (moved.get(&id).copied().unwrap_or(id), text))
            .collect();
        self.kept_drafts = std::mem::take(&mut self.kept_drafts)
            .into_iter()
            .map(|id| moved.get(&id).copied().unwrap_or(id))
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

    /// Every board has its place in the sidebar's list ([`Menu`]). `boards`: their keys.
    pub fn settle_menu(&mut self, boards: &[String]) {
        let recent = std::mem::take(&mut self.recent_boards);
        self.menu.settle(boards, &recent);
    }

    /// A board got a new name: it is still the open one, and at its place in the sidebar.
    pub fn board_renamed(&mut self, old: &str, new: &str) {
        let (from, to) = (tag_key(old), tag_key(new));
        if self.board.as_deref().is_some_and(|b| tag_key(b) == from) {
            self.board = Some(new.to_owned());
        }
        self.menu.renamed(&from, &to);
        if let Some(at) = self.done_seen.remove(&from) {
            self.done_seen.insert(to, at);
        }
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

    fn keys(names: &str) -> Vec<String> {
        names.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn the_sidebar_lists_the_boards_used_last_and_then_stays_as_it_is() {
        let boards = keys("a b c d e f g");
        let mut v = View {
            recent_boards: keys("g f c"),
            ..View::default()
        };
        v.settle_menu(&boards);
        assert_eq!(v.menu.shown, keys("a b c f g"), "in the usual order");
        assert_eq!(v.menu.more, keys("d e"));
        assert!(v.recent_boards.is_empty());
        let before = v.clone();
        v.settle_menu(&boards);
        assert_eq!(v, before);

        // A hidden board leaves a shorter list, and room for a new one.
        v.menu.hide("b");
        v.settle_menu(&boards);
        assert_eq!(v.menu.shown, keys("a c f g"));
        v.settle_menu(&keys("a b c d e f g new newer"));
        assert_eq!(v.menu.shown, keys("a c f g new"));
        assert_eq!(v.menu.more, keys("d e b newer"));
        // The person may list as many as they like.
        v.menu.show("d");
        assert_eq!(v.menu.shown, keys("a c f g new d"));
    }

    #[test]
    fn boards_in_the_sidebar_are_moved_and_renamed_where_they_are() {
        let mut v = View::default();
        v.settle_menu(&keys("a b c d"));
        v.menu.move_before("d", Some("b"));
        assert_eq!(v.menu.shown, keys("a d b c"));
        v.menu.move_before("a", None);
        v.menu.move_before("b", Some("b"));
        assert_eq!(v.menu.shown, keys("d b c a"));
        v.board = Some("B".into());
        v.board_renamed("b", "Plans");
        assert_eq!(v.menu.shown, keys("d plans c a"));
        assert_eq!(v.board.as_deref(), Some("Plans"));
        // "c" is in the trash: its place is kept, and a new board comes last.
        v.settle_menu(&keys("a d plans x"));
        assert_eq!(v.menu.shown, keys("d plans c a x"));
        let back: View = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert_eq!(back, v);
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
