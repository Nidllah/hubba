//! What the search bar lists: things found, and things it can do (T-201).
//!
//! The app's own actions (the themes) are here; plugins offer theirs with
//! [`hubba_core::Plugin::actions`].

use hubba_core::search::Matcher;
use hubba_core::theme::THEMES;
use hubba_core::SearchAction;

use crate::settings::Settings;

/// Most rows in the list.
pub const ROWS: usize = 12;
/// How many of them things to do always get, however much was found (and the reverse).
const EACH: usize = ROWS / 2;

/// Who does it: a plugin (its place in the list), or the app itself.
pub type Doer = Option<usize>;

/// Another theme, dark or light, in the same order as in Settings.
pub fn themes(settings: &Settings) -> Vec<SearchAction> {
    let now = settings.theme().id;
    THEMES
        .iter()
        .filter(|t| t.id != now)
        .map(|t| SearchAction {
            id: t.id.to_owned(),
            title: format!("Theme: {}", t.name),
            place: "Settings".into(),
            keywords: format!(
                "change appearance colours {}",
                if t.dark { "dark" } else { "light" }
            ),
            choices: Vec::new(),
        })
        .collect()
}

/// The actions that match, with their score. One with choices ("Move T-12 to another
/// board") stands for them all; they are listed themselves only when what was typed isn't
/// in it ("move shop").
pub fn matching<'a>(
    m: &Matcher,
    offered: &'a [(Doer, SearchAction)],
) -> Vec<(i32, Doer, &'a SearchAction)> {
    let mut hits = Vec::new();
    for (doer, a) in offered {
        if let Some(score) = m.score_action(a) {
            hits.push((score, *doer, a));
        } else {
            let choices = a.choices.iter();
            hits.extend(choices.filter_map(|c| m.score_action(c).map(|s| (s, *doer, c))));
        }
    }
    hits
}

/// Both kinds as one list, best first, with room for some of each. (Both come with their
/// scores; at the same score what is done comes first, since its first word was typed.)
pub fn merge<T>(mut done: Vec<(i32, T)>, mut found: Vec<(i32, T)>) -> Vec<T> {
    let best_first = |v: &mut Vec<(i32, T)>| v.sort_by_key(|h| std::cmp::Reverse(h.0));
    best_first(&mut done);
    best_first(&mut found);
    done.truncate(EACH.max(ROWS.saturating_sub(found.len())));
    found.truncate(ROWS - done.len());
    done.append(&mut found);
    best_first(&mut done);
    done.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(title: &str, choices: &[&str]) -> (Doer, SearchAction) {
        let a = SearchAction {
            title: title.into(),
            choices: choices.iter().map(|c| action(c, &[]).1).collect(),
            ..SearchAction::default()
        };
        (Some(0), a)
    }

    fn typed(q: &str, all: &[(Doer, SearchAction)]) -> Vec<String> {
        let hits = matching(&Matcher::new(q), all);
        let hits = hits.into_iter().map(|(s, _, a)| (s, a.title.clone()));
        merge(hits.collect(), Vec::new())
    }

    #[test]
    fn the_searches_from_the_sketch() {
        let mut all = vec![
            action("Move GA-6 to Done", &[]),
            action(
                "Move GA-6 to another board",
                &["Move GA-6 to shop", "Move GA-6 to web"],
            ),
            action("Set GA-6 to High", &[]),
            action("Archive everything in Done", &[]),
            action("New task", &[]),
        ];
        all.extend(themes(&Settings::default()).into_iter().map(|a| (None, a)));
        assert_eq!(
            typed("move", &all),
            ["Move GA-6 to Done", "Move GA-6 to another board"]
        );
        assert_eq!(typed("move shop", &all), ["Move GA-6 to shop"]);
        assert_eq!(typed("new", &all), ["New task"]);
        assert_eq!(typed("archive", &all), ["Archive everything in Done"]);
        assert_eq!(typed("high", &all), ["Set GA-6 to High"]);
        let themes = typed("theme", &all);
        assert_eq!(themes.len(), THEMES.len() - 1, "all but the one in use");
        assert_eq!(typed("theme light", &all).len(), 4);
    }

    #[test]
    fn neither_kind_pushes_the_other_out() {
        let many = |n: usize, score, name| vec![(score, name); n];
        let count = |v: &[&str], name| v.iter().filter(|x| **x == name).count();
        let v = merge(many(20, 100, "do"), many(20, 50, "find"));
        assert_eq!((count(&v, "do"), count(&v, "find")), (6, 6));
        let v = merge(many(20, 100, "do"), many(2, 50, "find"));
        assert_eq!((count(&v, "do"), count(&v, "find")), (10, 2));
        let v = merge(many(1, 10, "do"), many(20, 50, "find"));
        assert_eq!((count(&v, "do"), count(&v, "find")), (1, 11));
        assert_eq!(v[11], "do");
    }
}
