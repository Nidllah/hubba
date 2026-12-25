//! Tags and priority written in a new task's title (T-200): "Photos load slowly #bug
//! !high". No UI here; see `quick_ui.rs`.

use std::ops::Range;

use crate::model::{tag_key, Board, Priority, TagInfo};

/// Punctuation after a tag that isn't part of it: "#bug, #ui".
const AFTER: [char; 6] = [',', '.', ';', ':', '!', '?'];

/// How many tags are suggested at a time.
const OFFERED: usize = 8;

/// What a line in the "New task" field means.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub title: String,
    /// Without the board's own; spelled as the board spells them.
    pub tags: Vec<String>,
    /// Those of `tags` the board didn't have.
    pub new_tags: Vec<String>,
    pub priority: Option<Priority>,
    /// The board the task goes on: the open one, or another one whose name was a tag.
    pub board: Option<String>,
    /// `board` isn't the open one.
    pub elsewhere: bool,
}

impl Line {
    /// Was anything but a title understood?
    pub fn has_marks(&self) -> bool {
        !self.tags.is_empty() || self.priority.is_some() || self.elsewhere
    }
}

/// Read `text`, typed while the board `open` is open.
pub(crate) fn read(b: &Board, open: Option<&str>, text: &str) -> Line {
    // Names with a space in them can be written too, longest first.
    let mut spaced: Vec<String> = open
        .filter(|_| text.contains('#'))
        .map_or_default(|o| b.board_tags(o))
        .into_iter()
        .map(|t| t.name)
        .chain(b.board_list().iter().map(|d| d.name.clone()))
        .filter(|n| n.contains(char::is_whitespace))
        .collect();
    spaced.sort_by_key(|n| std::cmp::Reverse(n.len()));

    let mut title: Vec<&str> = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    let mut line = Line::default();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        let mut used = end;
        if let Some((name, len)) = tag_at(b, rest, word, &spaced) {
            used = len;
            tags.push(name);
        } else if let Some(p) = priority_of(word) {
            line.priority = Some(p);
        } else {
            title.push(word);
        }
        rest = rest[used..].trim_start();
    }
    line.title = title.join(" ");

    // A board's name as a tag means that board, like in the task panel (T-184).
    let named = tags.iter().rev().find_map(|t| b.find_board(t));
    line.board = named.map(|d| d.name.clone()).or(open.map(str::to_owned));
    line.elsewhere = named.is_some() && line.board.as_deref().map(tag_key) != open.map(tag_key);
    if tags.is_empty() {
        return line;
    }
    let known = line.board.as_deref().map_or_default(|n| b.board_tags(n));
    for tag in tags {
        let key = tag_key(&tag);
        if b.is_board(&tag) || line.tags.iter().any(|t| tag_key(t) == key) {
            continue;
        }
        match known.iter().find(|t| tag_key(&t.name) == key) {
            Some(t) => line.tags.push(t.name.clone()),
            None => {
                line.new_tags.push(tag.clone());
                line.tags.push(tag);
            }
        }
    }
    line
}

/// The tag at the start of `rest`, whose first word is `word`, and how long it is with
/// its "#". Not tags: "#12" (a number), "#T-12" (a task), "C#" (doesn't start with it).
fn tag_at(b: &Board, rest: &str, word: &str, spaced: &[String]) -> Option<(String, usize)> {
    let after = rest.strip_prefix('#')?;
    for name in spaced {
        let ends = |s: &str| {
            s.chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || AFTER.contains(&c))
        };
        if let Some(s) = after.get(..name.len()) {
            if s.to_lowercase() == name.to_lowercase() && ends(&after[name.len()..]) {
                let more = &after[name.len()..];
                let dots = more.len() - more.trim_start_matches(AFTER).len();
                return Some((name.clone(), 1 + name.len() + dots));
            }
        }
    }
    let name = word[1..].trim_end_matches(AFTER);
    let tag = name.starts_with(char::is_alphanumeric)
        && name.contains(char::is_alphabetic)
        && !name.contains('#')
        && b.linked(name).is_none();
    tag.then(|| (name.to_owned(), word.len()))
}

/// "!high" → High.
fn priority_of(word: &str) -> Option<Priority> {
    let name = word.strip_prefix('!')?.trim_end_matches(AFTER);
    Priority::ALL
        .into_iter()
        .find(|p| p.as_str().eq_ignore_ascii_case(name))
}

/// Make the task `line` describes. Returns its id.
pub(crate) fn create(b: &mut Board, line: Line) -> u64 {
    let t = b.create(&line.title);
    // A task made in a board belongs to it (gets its tag) and is numbered on it (T-158).
    t.tags.extend(line.board);
    t.tags.extend(line.tags);
    if let Some(p) = line.priority {
        t.priority = p;
    }
    let id = t.id;
    b.give_key(id);
    id
}

/// What can be written instead of the word the cursor is after.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Offers {
    /// That word, in bytes.
    pub at: Range<usize>,
    pub list: Vec<Offer>,
    /// The first one is what the person seems to be writing: Enter picks it. Not when
    /// the word is complete as it is, or nothing but the "#" is there yet.
    pub first_marked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Offer {
    Tag(TagInfo),
    Priority(Priority),
}

impl Offer {
    fn text(&self) -> String {
        match self {
            Offer::Tag(t) => format!("#{}", t.name),
            Offer::Priority(p) => format!("!{}", p.as_str()),
        }
    }
}

/// Suggestions for the "#…" or "!…" that ends at `cursor` (in bytes): the tags of the
/// board `open` that fit, most used first.
pub(crate) fn offers(b: &Board, open: Option<&str>, text: &str, cursor: usize) -> Option<Offers> {
    let before = text.get(..cursor)?;
    // In the middle of a word nothing is being written.
    if text[cursor..].starts_with(|c: char| !c.is_whitespace()) {
        return None;
    }
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let word = &before[start..];
    let query = tag_key(word.get(1..)?);
    let exact;
    let list: Vec<Offer> = match word.as_bytes().first()? {
        b'#' => {
            let others = format!("{} {}", &text[..start], &text[cursor..]);
            let has = read(b, open, &others).tags;
            let mut tags = b.board_tags(open?);
            exact = tags.iter().any(|t| tag_key(&t.name) == query);
            tags.retain(|t| {
                let key = tag_key(&t.name);
                key.contains(&query) && key != query && !has.contains(&t.name)
            });
            // Stable, so the most used stay first within each half.
            tags.sort_by_key(|t| !tag_key(&t.name).starts_with(&query));
            tags.truncate(OFFERED);
            tags.into_iter().map(Offer::Tag).collect()
        }
        b'!' => {
            exact = priority_of(word).is_some();
            [Priority::High, Priority::Medium, Priority::Low]
                .into_iter()
                .filter(|p| !exact && p.as_str().starts_with(&query))
                .map(Offer::Priority)
                .collect()
        }
        _ => return None,
    };
    (!list.is_empty()).then_some(Offers {
        at: start..cursor,
        first_marked: !query.is_empty() && !exact,
        list,
    })
}

/// `text` with `offer` picked, and where the cursor goes (in bytes).
pub(crate) fn pick(text: &str, at: &Range<usize>, offer: &Offer) -> (String, usize) {
    let after = text[at.end..].trim_start();
    let head = format!("{}{} ", &text[..at.start], offer.text());
    let cursor = head.len();
    (head + after, cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        let mut b = Board::default();
        let tags = ["bug", "UI", "in review", "big"].map(str::to_owned);
        b.create_board_with("Web", &tags, false, None).unwrap();
        b.create_board("My Garden").unwrap();
        for tags in [["Web", "bug"], ["Web", "UI"], ["Web", "bug"]] {
            let id = b.create("x").id;
            b.get_mut(id).unwrap().tags = tags.map(str::to_owned).to_vec();
            b.give_key(id);
        }
        b
    }

    fn line(text: &str) -> Line {
        read(&board(), Some("Web"), text)
    }

    #[test]
    fn tags_and_priority_leave_the_title() {
        let l = line("Photos load  slowly #Bug, #ui !high");
        assert_eq!(l.title, "Photos load slowly");
        assert_eq!(l.tags, ["bug", "UI"]);
        assert_eq!(l.priority, Some(Priority::High));
        assert!(l.new_tags.is_empty() && !l.elsewhere);
        let l = line("#new !low first #new !MEDIUM #in review. now");
        assert_eq!(l.title, "first now");
        assert_eq!(l.tags, ["new", "in review"]);
        assert_eq!(l.new_tags, ["new"]);
        assert_eq!(l.priority, Some(Priority::Medium));
    }

    #[test]
    fn other_uses_of_the_signs_stay_in_the_title() {
        for t in [
            "Learn C# and F#",
            "Fix #12",
            "Same as #WEB-1",
            "Wow!high !important !",
            "# heading ## #-x a#b",
            "Look at https://a.se/#top",
        ] {
            let l = line(t);
            assert_eq!(l.title, t);
            assert!(!l.has_marks(), "{t}");
        }
        assert_eq!(line("#bug").title, "");
    }

    #[test]
    fn a_board_as_a_tag_is_where_the_task_goes() {
        assert!(!line("x #web").has_marks(), "it is on it already");
        let l = line("Water #my garden #bug");
        assert_eq!(l.board.as_deref(), Some("My Garden"));
        assert!(l.elsewhere);
        assert_eq!(l.new_tags, ["bug"], "not one of that board's");
        let mut b = board();
        let id = create(&mut b, l);
        let t = b.get(id).unwrap();
        assert_eq!(t.tags, ["My Garden", "bug"]);
        assert_eq!(t.title, "Water");
        assert!(t.key().starts_with("MG-"), "{}", t.key());
    }

    fn offered(text: &str) -> (Vec<String>, bool) {
        let o = offers(&board(), Some("Web"), text, text.len());
        o.map_or_default(|o| (o.list.iter().map(Offer::text).collect(), o.first_marked))
    }

    #[test]
    fn the_boards_own_tags_are_suggested() {
        assert_eq!(offered("x #").0, ["#bug", "#UI", "#big", "#in review"]);
        assert!(!offered("x #").1);
        assert_eq!(offered("x #b"), (vec!["#bug".into(), "#big".into()], true));
        assert_eq!(offered("x #bug #b").0, ["#big"], "not one it has");
        assert_eq!(offered("x #rev").0, ["#in review"]);
        assert_eq!(offered("x #bug"), (vec![], false));
        assert_eq!(offered("x #zzz").0.len(), 0);
        assert_eq!(offered("x !"), offered("!"));
        assert_eq!(offered("x !h"), (vec!["!high".into()], true));
        for none in ["", "x", "x #bug ", "C#", "!high", "å", "x å"] {
            assert_eq!(offered(none).0.len(), 0, "{none}");
        }
        assert_eq!(offers(&board(), Some("Web"), "#bx", 2), None);
    }

    #[test]
    fn picking_goes_on_after_a_space() {
        let b = board();
        let text = "å #b  now";
        let o = offers(&b, Some("Web"), text, 5).unwrap();
        let (t, at) = pick(text, &o.at, &o.list[0]);
        assert_eq!(t, "å #bug now");
        assert_eq!(&t[at..], "now");
    }
}
