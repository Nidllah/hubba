//! How the board is shown on this computer: the tag filter and each column's order.
//! Saved as `view.json` (not synced: each computer keeps its own view).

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
    /// "Don't ask again for Done tasks": deleting a Done task needs no "Are you sure?".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_confirm_done: bool,
    /// Folded columns (T-60): show a few cards that fade out. None = the default
    /// (only Done is folded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed_todo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed_in_progress: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed_done: Option<bool>,
    /// Columns set aside as a slim strip at their place (T-60). Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aside: Vec<Status>,
    /// Notes being written but not added yet, by task id (T-92). Saved as you type so
    /// nothing is lost; added to the task when you leave it (or at the next start).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub note_drafts: std::collections::BTreeMap<u64, String>,
}

impl View {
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

    /// Is this column folded? Done is folded until someone opens it.
    pub fn collapsed(&self, s: Status) -> bool {
        let v = match s {
            Status::Todo => self.collapsed_todo,
            Status::InProgress => self.collapsed_in_progress,
            Status::Done => self.collapsed_done,
        };
        v.unwrap_or(s == Status::Done)
    }

    pub fn set_collapsed(&mut self, s: Status, collapsed: bool) {
        *match s {
            Status::Todo => &mut self.collapsed_todo,
            Status::InProgress => &mut self.collapsed_in_progress,
            Status::Done => &mut self.collapsed_done,
        } = Some(collapsed);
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
        v.set_collapsed(Status::Todo, true);
        let back: View = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!(!back.collapsed(Status::Done));
        assert!(back.collapsed(Status::Todo));
        assert!(!back.collapsed(Status::InProgress));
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
}
