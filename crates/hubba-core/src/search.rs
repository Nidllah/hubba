//! Fuzzy, word-order-independent search.
//!
//! Rules, in plain words:
//!
//! - Case and accents don't matter ("Låda" matches "lada").
//! - The query is split into words; **every** word must be found, in **any** order.
//!   "katt låda", "låda katt" and "låda och katt" all find "Kattlåda".
//! - Words are found inside other words ("låda" is inside "kattlåda").
//! - Small typos are forgiven for longer words ("kattlda" still finds "kattlåda").
//! - Filler words like "och"/"and" are ignored when there are other words.
//! - Better matches score higher: whole word > start of word > inside a word > typo.
//!   Title matches beat subtitle/keyword matches.
//! - A word starting with `@` names a scope, e.g. a task board: `@hubba login` finds
//!   "login" only among items in hubba (see [`SearchItem::scopes`]). The start of the
//!   name is enough (`@hub`), and `@hubba` alone lists everything in it.

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

use crate::plugin::SearchItem;

const FILLER: &[&str] = &["och", "and", "&", "+", "med", "with", "the"];

/// Lowercase and strip accents: "Kattlåda" -> "kattlada".
pub fn normalize(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn words(s: &str) -> Vec<String> {
    normalize(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A prepared query. Build once per keystroke, then score many items.
#[derive(Clone, Debug)]
pub struct Matcher {
    tokens: Vec<String>,
    /// `@name` words: the item must have a scope starting with each.
    scopes: Vec<String>,
}

/// A text prepared for matching: normalized once, words kept as ranges into it (no
/// String per word: search runs on every keystroke over every item).
struct Field {
    text: String,
    words: Vec<std::ops::Range<usize>>,
    compact: String,
}

impl Field {
    fn new(parts: &[&str]) -> Self {
        let mut text = String::with_capacity(parts.iter().map(|p| p.len() + 1).sum());
        for part in parts {
            if !text.is_empty() {
                text.push(' ');
            }
            text.extend(
                part.nfd()
                    .filter(|c| !is_combining_mark(*c))
                    .flat_map(char::to_lowercase),
            );
        }
        let mut words = Vec::new();
        let mut compact = String::with_capacity(text.len());
        let mut start = None;
        for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    words.push(s..i);
                    compact.push_str(&text[s..i]);
                    start = None;
                }
                _ => {}
            }
        }
        Self {
            text,
            words,
            compact,
        }
    }

    fn words(&self) -> impl Iterator<Item = &str> {
        self.words.iter().map(|r| &self.text[r.clone()])
    }
}

impl Matcher {
    pub fn new(query: &str) -> Self {
        let (at, rest): (Vec<&str>, Vec<&str>) = query
            .split_whitespace()
            .partition(|w| w.starts_with('@') && w.len() > 1);
        let scopes = at.iter().map(|w| normalize(&w[1..])).collect();
        let mut tokens = words(&rest.join(" "));
        let kept: Vec<String> = tokens
            .iter()
            .filter(|t| !FILLER.contains(&t.as_str()))
            .cloned()
            .collect();
        if !kept.is_empty() {
            tokens = kept;
        }
        tokens.sort();
        tokens.dedup();
        Self { tokens, scopes }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.scopes.is_empty()
    }

    /// Score plain text. `None` = no match. Higher = better.
    pub fn score_text(&self, text: &str) -> Option<i32> {
        self.score_item(&SearchItem {
            title: text.into(),
            ..Default::default()
        })
    }

    /// Score a search item. `None` = no match. Higher = better.
    pub fn score_item(&self, item: &SearchItem) -> Option<i32> {
        if self.is_empty() {
            return None;
        }
        let in_scope = |s: &String| {
            item.scopes
                .iter()
                .any(|x| normalize(x).starts_with(s.as_str()))
        };
        if !self.scopes.iter().all(in_scope) {
            return None;
        }
        let title = Field::new(&[&item.title]);
        let rest = Field::new(&[&item.subtitle, &item.keywords]);
        let mut total = 0;
        for t in &self.tokens {
            let in_title = token_score(t, &title, true);
            let in_rest = token_score(t, &rest, false).map(|s| s / 2);
            total += in_title.max(in_rest)?;
        }
        // Prefer short, focused titles when scores tie.
        total -= (title.compact.chars().count() / 8) as i32;
        Some(total)
    }
}

fn token_score(token: &str, field: &Field, allow_loose: bool) -> Option<i32> {
    if field.words().any(|w| w == token) {
        return Some(100);
    }
    if field.words().any(|w| w.starts_with(token)) {
        return Some(80);
    }
    if field.compact.contains(token) {
        return Some(60);
    }
    let len = token.chars().count();
    let max_typos = match len {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    if max_typos > 0 && approx_contains(&field.compact, token, max_typos) {
        return Some(30);
    }
    if allow_loose && len >= 3 && is_tight_subsequence(&field.compact, token) {
        return Some(15);
    }
    None
}

/// Is there a substring of `hay` within `k` edits of `needle`?
/// Edits are insert, delete, replace and swapping two neighbouring letters.
fn approx_contains(hay: &str, needle: &str, k: usize) -> bool {
    let n: Vec<char> = needle.chars().collect();
    let m = n.len();
    if m <= k {
        return true;
    }
    // Sellers' algorithm (Levenshtein where a match may start anywhere in `hay`),
    // extended with transpositions ("pluign" -> "plugin" is one edit). Three rows are
    // reused for the whole text instead of a new one per letter.
    let mut prev2: Vec<usize> = vec![0; m + 1];
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur: Vec<usize> = vec![0; m + 1];
    let mut last = None;
    for c in hay.chars() {
        cur[0] = 0;
        for j in 1..=m {
            let cost = usize::from(n[j - 1] != c);
            cur[j] = (prev[j - 1] + cost).min(prev[j] + 1).min(cur[j - 1] + 1);
            if j > 1 && last == Some(n[j - 1]) && n[j - 2] == c {
                cur[j] = cur[j].min(prev2[j - 2] + 1);
            }
        }
        if cur[m] <= k {
            return true;
        }
        // prev2 <- prev, prev <- cur; the old prev2 is overwritten next round.
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
        last = Some(c);
    }
    false
}

/// All letters of `needle` appear in order in `hay`, without spreading out too far.
fn is_tight_subsequence(hay: &str, needle: &str) -> bool {
    let h: Vec<char> = hay.chars().collect();
    let n: Vec<char> = needle.chars().collect();
    let max_span = n.len() * 2;
    for start in 0..h.len() {
        if h[start] != n[0] {
            continue;
        }
        let mut j = 0;
        for (i, &c) in h[start..].iter().enumerate() {
            if i >= max_span {
                break;
            }
            if c == n[j] {
                j += 1;
                if j == n.len() {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(q: &str, text: &str) -> bool {
        Matcher::new(q).score_text(text).is_some()
    }

    #[test]
    fn word_order_and_compound_words() {
        assert!(m("katt låda", "Kattlåda"));
        assert!(m("låda katt", "Kattlåda"));
        assert!(m("låda och katt", "Kattlåda"));
        assert!(m("KATT", "Larm när kattlådan behöver tömmas"));
    }

    #[test]
    fn accents_are_optional() {
        assert!(m("lada", "Kattlåda"));
        assert!(m("vader", "Väder-plugin"));
    }

    #[test]
    fn small_typos() {
        assert!(m("kattlda", "Kattlåda"));
        assert!(m("pluign", "Bygga väder-plugin"));
        assert!(!m("hund", "Kattlåda"));
    }

    #[test]
    fn every_word_must_match() {
        assert!(!m("katt hund", "Kattlåda"));
    }

    #[test]
    fn better_matches_rank_higher() {
        let q = Matcher::new("katt");
        let exact = q.score_text("Katt").unwrap();
        let inside = q.score_text("Kattlåda").unwrap();
        let typo = Matcher::new("kxt").score_text("Kat");
        assert!(exact > inside);
        assert!(typo.is_none(), "short words must match exactly");
    }

    #[test]
    fn keywords_are_searchable_but_weigh_less() {
        let item = SearchItem {
            title: "Fix the sensor".into(),
            keywords: "kattlåda home assistant".into(),
            ..Default::default()
        };
        let q = Matcher::new("katt sensor");
        assert!(q.score_item(&item).is_some());
    }

    #[test]
    fn at_word_keeps_only_that_scope() {
        let item = |title: &str, scope: &str| SearchItem {
            title: title.into(),
            scopes: vec![scope.into()],
            ..Default::default()
        };
        let (a, b) = (item("Fix login", "hubba"), item("Fix login", "Hemma"));
        let q = Matcher::new("@hubba login");
        assert!(q.score_item(&a).is_some());
        assert!(q.score_item(&b).is_none());
        // The start of the name is enough, case and accents don't matter.
        assert!(Matcher::new("login @HEM").score_item(&b).is_some());
        // Alone it lists everything in the scope; items without scopes never match.
        assert!(Matcher::new("@hubba").score_item(&a).is_some());
        assert!(Matcher::new("@hubba").score_text("hubba").is_none());
        // A lone "@" is just text.
        assert!(Matcher::new("@").is_empty());
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(Matcher::new("  ").score_text("anything").is_none());
    }
}
