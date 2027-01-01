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
//! - Typing an item's own number ("WEB-3", see [`SearchItem::codes`]) puts that item first,
//!   then one that had the number before, then everything else.
//! - A word starting with `@` names a scope, e.g. a task board: `@hubba login` finds
//!   "login" only among items in hubba (see [`SearchItem::scopes`]). The start of the
//!   name is enough (`@hub`), and `@hubba` alone lists everything in it.
//!
//! Speed (T-85): normalizing text is the expensive part, so a plugin's items are kept
//! in a [`SearchIndex`], prepared once and re-prepared only for items whose text
//! changed. A keystroke then only compares the query with ready-made words.

use std::collections::HashMap;

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

use crate::plugin::{SearchAction, SearchItem};

mod spot;
pub use spot::{SearchLine, Spot};

/// Longest word that is searched for loosely (typos, letters left out). One bit per letter,
/// see [`approx_contains`].
const LONGEST_TYPED: usize = 64;

/// Puts an action below everything found (see [`Matcher::score_action`]).
const AFTER_FINDS: i32 = 1_000_000;

/// What each step of [`Matcher::code_score`] is worth: more than any words can give.
const CODE: i32 = 1_000_000;

const FILLER: &[&str] = &["och", "and", "&", "+", "med", "with", "the"];

/// Lowercase and strip accents: "Kattlåda" -> "kattlada".
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    push_normalized(&mut out, s);
    out
}

/// [`normalize`] `s` onto the end of `out`.
///
/// Plain ASCII (most text) is only lowercased: Unicode decomposition (NFD) is the slow
/// part and changes nothing there. It runs on the other stretches, which is the same as
/// running it on the whole text because an ASCII character never combines with what
/// comes before or after it.
fn push_normalized(out: &mut String, s: &str) {
    let mut rest = s;
    while !rest.is_empty() {
        let ascii = rest
            .bytes()
            .position(|b| !b.is_ascii())
            .unwrap_or(rest.len());
        out.extend(
            rest[..ascii]
                .bytes()
                .map(|b| char::from(b.to_ascii_lowercase())),
        );
        rest = &rest[ascii..];
        let other = rest
            .bytes()
            .position(|b| b.is_ascii())
            .unwrap_or(rest.len());
        out.extend(
            rest[..other]
                .nfd()
                .filter(|c| !is_combining_mark(*c))
                .flat_map(char::to_lowercase),
        );
        rest = &rest[other..];
    }
}

fn words(s: &str) -> Vec<String> {
    normalize(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A prepared query. Build once per keystroke, then score many items.
///
/// ```
/// use hubba_core::search::Matcher;
/// assert!(Matcher::new("låda katt").score_text("Kattlåda").is_some());
/// ```
#[derive(Clone, Debug)]
pub struct Matcher {
    tokens: Vec<Token>,
    /// `@name` words: the item must have a scope starting with each.
    scopes: Vec<String>,
    /// All of it but the scopes, as typed: it may be an item's number.
    code: String,
}

/// A text prepared for matching: normalized once, and only its words kept, glued
/// together (`compact`), with where each word ends. Small on purpose: the search index
/// keeps one or two per item for as long as the app runs.
struct Field {
    compact: String,
    /// Byte offset in `compact` where each word ends (the next one starts there).
    ends: Vec<u32>,
}

impl Field {
    fn new(parts: &[&str]) -> Self {
        let mut text = String::with_capacity(parts.iter().map(|p| p.len() + 1).sum());
        for part in parts {
            text.push(' ');
            push_normalized(&mut text, part);
        }
        let mut compact = String::with_capacity(text.len());
        let mut ends = Vec::new();
        for word in text.split(|c: char| !c.is_alphanumeric()) {
            if !word.is_empty() {
                compact.push_str(word);
                // A field over 4 GB can't happen (it's text from one item).
                ends.push(u32::try_from(compact.len()).unwrap_or(u32::MAX));
            }
        }
        compact.shrink_to_fit();
        ends.shrink_to_fit();
        Self { compact, ends }
    }

    fn words(&self) -> impl Iterator<Item = &str> {
        let starts = std::iter::once(0).chain(self.ends.iter().map(|&e| e as usize));
        starts
            .zip(self.ends.iter().map(|&e| e as usize))
            .map(|(a, b)| &self.compact[a..b])
    }
}

impl Matcher {
    pub fn new(query: &str) -> Self {
        let (at, rest): (Vec<&str>, Vec<&str>) = query
            .split_whitespace()
            .partition(|w| w.starts_with('@') && w.len() > 1);
        let scopes = at.iter().map(|w| normalize(&w[1..])).collect();
        let rest = rest.join(" ");
        let mut tokens = words(&rest);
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
        let tokens = tokens.into_iter().map(Token::new).collect();
        Self {
            tokens,
            scopes,
            code: rest.trim_start_matches('#').trim().to_owned(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.scopes.is_empty()
    }

    /// How many words it looks for.
    pub fn words(&self) -> usize {
        self.tokens.len()
    }

    /// Is it the number of this item ([`SearchItem::codes`]), not words in it?
    pub fn is_code(&self, now: &str, before: &[String]) -> bool {
        let before = before
            .iter()
            .any(|b| self.code_score(b).is_some_and(|s| s > CODE));
        before || self.code_score(now).is_some()
    }

    /// Score plain text. `None` = no match. Higher = better.
    pub fn score_text(&self, text: &str) -> Option<i32> {
        self.score_item(&SearchItem {
            title: text.into(),
            ..Default::default()
        })
    }

    /// Score a search item. `None` = no match. Higher = better.
    ///
    /// Prepares the item's text first: to score the same items again and again (every
    /// keystroke), keep them in a [`SearchIndex`] instead.
    pub fn score_item(&self, item: &SearchItem) -> Option<i32> {
        if self.is_empty() {
            return None;
        }
        self.score_prepared(&Prepared::new(item), &item.codes)
    }

    /// Score something the search bar can do. `None` = no match. Higher = better.
    ///
    /// Enter does it at once, so it only competes with what the search finds when the query
    /// has its first word, or the start of it ("mov done"). Otherwise ("done") it comes
    /// after everything found.
    pub fn score_action(&self, action: &SearchAction) -> Option<i32> {
        let score = self.score_item(&SearchItem {
            title: action.title.clone(),
            keywords: action.keywords.clone(),
            ..Default::default()
        })?;
        let title = normalize(&action.title);
        let verb = title
            .split(|c: char| !c.is_alphanumeric())
            .find(|w| !w.is_empty())
            .unwrap_or_default();
        let asked = self
            .tokens
            .iter()
            .any(|t| verb.starts_with(t.text.as_str()));
        if asked {
            return Some(score);
        }
        // Not asked for, and only there if it was a typo ("high" in "light"): leave it out.
        let sure = i32::try_from(self.tokens.len()).unwrap_or(i32::MAX) * 35;
        (score >= sure).then_some(score - AFTER_FINDS)
    }

    /// Is the query one of these numbers ([`SearchItem::codes`])? Best first: today's
    /// number, one from before, the same two written another way ("web3", "web 3"), only
    /// the digits of today's.
    fn code_score(&self, codes: &str) -> Option<i32> {
        if self.code.is_empty() {
            return None;
        }
        let letters = |s: &str| {
            let plain = s.bytes().filter(u8::is_ascii_alphanumeric);
            plain.map(|b| b.to_ascii_lowercase()).collect::<Vec<u8>>()
        };
        let digits = self.code.bytes().all(|b| b.is_ascii_digit());
        let rank = |(i, code): (usize, &str)| {
            let now = i == 0;
            if code.eq_ignore_ascii_case(&self.code) {
                return Some(if now { 5 } else { 4 });
            }
            // Cheap to rule out: almost every item starts with another letter or ends
            // with another digit.
            let ends = |s: &str| s.bytes().next_back();
            if ends(code) != ends(&self.code) {
                return None;
            }
            if digits {
                let number = code.rsplit('-').next();
                return (now && number == Some(self.code.as_str())).then_some(1);
            }
            (letters(code) == letters(&self.code)).then_some(if now { 3 } else { 2 })
        };
        let best = codes.split(' ').enumerate().filter_map(rank).max()?;
        Some(best * CODE)
    }

    fn score_prepared(&self, item: &Prepared, codes: &str) -> Option<i32> {
        if self.is_empty() {
            return None;
        }
        let in_scope = |s: &String| item.scopes.iter().any(|x| x.starts_with(s.as_str()));
        if !self.scopes.iter().all(in_scope) {
            return None;
        }
        if let Some(score) = self.code_score(codes) {
            return Some(score);
        }
        let mut total = 0;
        for t in &self.tokens {
            let in_title = token_score(t, &item.title, true);
            let in_rest = token_score(t, &item.rest, false).map(|s| s / 2);
            total += in_title.max(in_rest)?;
        }
        // Prefer short, focused titles when scores tie.
        Some(total - item.title_penalty)
    }
}

/// An item's text, normalized and split into words once.
struct Prepared {
    title: Field,
    rest: Field,
    /// Normalized scope names.
    scopes: Vec<String>,
    title_penalty: i32,
    /// [`text_hash`] of the item's keywords, to see whether they changed.
    keywords: u64,
}

fn text_hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

impl Prepared {
    fn new(item: &SearchItem) -> Self {
        let title = Field::new(&[&item.title]);
        let title_penalty = i32::try_from(title.compact.chars().count() / 8).unwrap_or(i32::MAX);
        Self {
            rest: Field::new(&[&item.subtitle, &item.keywords]),
            scopes: item.scopes.iter().map(|x| normalize(x)).collect(),
            title,
            title_penalty,
            keywords: 0, // filled in by `SearchIndex`, the only one that needs it
        }
    }
}

/// One plugin's search items, prepared for matching and kept between keystrokes (T-85).
///
/// Call [`Self::refresh`] before searching: it asks the plugin for its items only when
/// its revision changed, and then re-prepares only the items whose text changed (found
/// by id, so re-sorting a list costs nothing).
///
/// ```
/// use hubba_core::search::{Matcher, SearchIndex};
/// use hubba_core::SearchItem;
///
/// let mut index = SearchIndex::default();
/// let item = SearchItem { id: "1".into(), title: "Kattlåda".into(), ..Default::default() };
/// index.refresh(Some(1), || vec![item.clone()]);
/// let hits: Vec<_> = index.search(&Matcher::new("låda")).collect();
/// assert_eq!(hits.len(), 1);
/// // Same revision: the closure isn't even called.
/// index.refresh(Some(1), || unreachable!());
/// ```
#[derive(Default)]
pub struct SearchIndex {
    items: Vec<(SearchItem, Prepared)>,
    filled: bool,
    /// The plugin revision the items are from.
    revision: Option<u64>,
    /// [`Self::mark_stale`] was called (matters only for plugins without a revision).
    stale: bool,
    prepared: u64,
}

impl SearchIndex {
    /// Make sure the index is up to date. `revision` is the plugin's
    /// [`crate::Plugin::search_revision`]: `items` is called only when it differs from
    /// last time. A plugin with no revision (`None`) is asked once, and again only after
    /// [`Self::mark_stale`]. Returns `true` if the items were asked for again.
    pub fn refresh(
        &mut self,
        revision: Option<u64>,
        items: impl FnOnce() -> Vec<SearchItem>,
    ) -> bool {
        let fresh = self.filled && self.revision == revision && (revision.is_some() || !self.stale);
        if !fresh {
            self.set_items(items());
            self.filled = true;
            self.revision = revision;
            self.stale = false;
        }
        !fresh
    }

    /// The data may have changed: the next refresh of a plugin without a revision asks
    /// for its items again. (A plugin with a revision says itself when it changed.)
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Replace the items. Items whose id and text are the same as before keep their
    /// prepared form; only new or changed ones are normalized.
    pub fn set_items(&mut self, items: Vec<SearchItem>) {
        let mut old: Vec<Option<(SearchItem, Prepared)>> = std::mem::take(&mut self.items)
            .into_iter()
            .map(Some)
            .collect();
        // Built only if the order changed: id -> position in `old`.
        let mut by_id: Option<HashMap<String, usize>> = None;
        self.items.reserve(items.len());
        for (i, item) in items.into_iter().enumerate() {
            let same_place = old
                .get(i)
                .and_then(Option::as_ref)
                .is_some_and(|(o, _)| o.id == item.id);
            let at = if same_place {
                Some(i)
            } else {
                by_id
                    .get_or_insert_with(|| {
                        old.iter()
                            .enumerate()
                            .filter_map(|(j, o)| o.as_ref().map(|(o, _)| (o.id.clone(), j)))
                            .collect()
                    })
                    .get(&item.id)
                    .copied()
            };
            let keywords = text_hash(&item.keywords);
            let reuse = at
                .and_then(|j| old[j].take())
                .filter(|(o, p)| {
                    p.keywords == keywords
                        && o.title == item.title
                        && o.subtitle == item.subtitle
                        && o.scopes == item.scopes
                })
                .map(|(_, p)| p);
            let prepared = reuse.unwrap_or_else(|| {
                self.prepared += 1;
                Prepared {
                    keywords,
                    ..Prepared::new(&item)
                }
            });
            // Only the prepared form of the keywords is kept: they can be long (task
            // descriptions and notes) and are never shown.
            let mut item = item;
            item.keywords = String::new();
            self.items.push((item, prepared));
        }
    }

    /// How many items have been prepared (normalized) so far, over the index's life.
    /// For tests and benchmarks: it should only go up when data changes.
    pub fn prepared_count(&self) -> u64 {
        self.prepared
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The score of every item, matching or not (`None`), in the order the plugin gave
    /// them: handy to filter the plugin's own list alongside.
    pub fn scores<'a>(&'a self, matcher: &'a Matcher) -> impl Iterator<Item = Option<i32>> + 'a {
        self.items
            .iter()
            .map(|(item, p)| matcher.score_prepared(p, &item.codes))
    }

    /// Every item that matches, with its score (higher = better), in the plugin's order.
    /// The items' `keywords` are empty here: only their prepared form is kept.
    pub fn search<'a, 'm>(
        &'a self,
        matcher: &'m Matcher,
    ) -> impl Iterator<Item = (i32, &'a SearchItem)> + use<'a, 'm> {
        self.items.iter().filter_map(|(item, p)| {
            let score = matcher.score_prepared(p, &item.codes)?;
            Some((score, item))
        })
    }
}

/// A query word, with what the typo search needs worked out once per keystroke instead
/// of once per item.
#[derive(Clone, Debug)]
struct Token {
    text: String,
    chars: Vec<char>,
    max_typos: usize,
    /// For [`approx_contains`]: bit `j` is set where `chars[j]` is the letter.
    ascii_masks: Box<[u64; 128]>,
    other_masks: Vec<(char, u64)>,
}

impl Token {
    fn new(text: String) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let max_typos = match chars.len() {
            0..=3 => 0,
            4..=7 => 1,
            8..=LONGEST_TYPED => 2,
            // Not typed but pasted: looking for typos in it would take minutes.
            _ => 0,
        };
        let mut ascii_masks = Box::new([0u64; 128]);
        let mut other_masks: Vec<(char, u64)> = Vec::new();
        for (j, &c) in chars.iter().take(LONGEST_TYPED).enumerate() {
            let bit = 1u64 << j;
            if c.is_ascii() {
                ascii_masks[c as usize] |= bit;
            } else if let Some(m) = other_masks.iter_mut().find(|(x, _)| *x == c) {
                m.1 |= bit;
            } else {
                other_masks.push((c, bit));
            }
        }
        Self {
            text,
            chars,
            max_typos,
            ascii_masks,
            other_masks,
        }
    }

    /// Which positions of the word hold `c`, as bits.
    fn mask(&self, c: char) -> u64 {
        if c.is_ascii() {
            self.ascii_masks[c as usize]
        } else {
            self.other_masks
                .iter()
                .find(|(x, _)| *x == c)
                .map_or(0, |m| m.1)
        }
    }
}

fn token_score(token: &Token, field: &Field, allow_loose: bool) -> Option<i32> {
    let t = token.text.as_str();
    if field.words().any(|w| w == t) {
        return Some(100);
    }
    if field.words().any(|w| w.starts_with(t)) {
        return Some(80);
    }
    if field.compact.contains(t) {
        return Some(60);
    }
    if token.max_typos > 0 && approx_contains(&field.compact, token) {
        return Some(30);
    }
    let loose = (3..=LONGEST_TYPED).contains(&token.chars.len());
    if allow_loose && loose && is_tight_subsequence(&field.compact, &token.chars) {
        return Some(15);
    }
    None
}

/// Is there a substring of `hay` within `token.max_typos` edits of the token?
/// Edits are insert, delete, replace and swapping two neighbouring letters.
///
/// Myers' bit-parallel algorithm with Hyyrö's transposition step: one column of the
/// edit-distance table is a few machine-word operations per letter of `hay`, instead of
/// a loop over the token's letters. Same answers as the textbook table
/// (`approx_contains_table`, kept as the test reference). At most [`LONGEST_TYPED`] letters.
fn approx_contains(hay: &str, token: &Token) -> bool {
    let (m, k) = (token.chars.len(), token.max_typos);
    if m <= k {
        return true;
    }
    let high = 1u64 << (m - 1);
    let (mut vp, mut vn, mut d0, mut prev_eq) = (u64::MAX, 0u64, 0u64, 0u64);
    let mut score = m;
    for c in hay.chars() {
        let eq = token.mask(c);
        // Transposition: "ab" in the token met as "ba" in the text.
        let tr = ((!d0 & eq) << 1) & prev_eq;
        d0 = (((eq & vp).wrapping_add(vp)) ^ vp) | eq | vn | tr;
        let hp = vn | !(d0 | vp);
        let hn = d0 & vp;
        if hp & high != 0 {
            score += 1;
        } else if hn & high != 0 {
            score -= 1;
        }
        // A match may start anywhere: the top row stays 0, so nothing is shifted in.
        let x = hp << 1;
        vn = x & d0;
        vp = (hn << 1) | !(x | d0);
        prev_eq = eq;
        if score <= k {
            return true;
        }
    }
    false
}

/// [`approx_contains`] as the plain table (Sellers' algorithm: Levenshtein where a match
/// may start anywhere in `hay`, plus transpositions).
#[cfg(test)]
fn approx_contains_table(hay: &str, n: &[char], k: usize) -> bool {
    let m = n.len();
    if m <= k {
        return true;
    }
    // Three rows are reused for the whole text instead of a new one per letter.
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
fn is_tight_subsequence(hay: &str, needle: &[char]) -> bool {
    let max_span = needle.len() * 2;
    for (start, c) in hay.char_indices() {
        if c != needle[0] {
            continue;
        }
        let mut j = 0;
        for c in hay[start..].chars().take(max_span) {
            if c == needle[j] {
                j += 1;
                if j == needle.len() {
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
    fn a_number_finds_its_own_item_first() {
        let item = |codes: &str, title: &str, keywords: &str| SearchItem {
            title: title.into(),
            subtitle: codes.split(' ').next().unwrap().into(),
            keywords: keywords.into(),
            codes: codes.into(),
            ..Default::default()
        };
        let items = [
            item("LARD-152", "LARD-12 and 12 lard jars", "LARD-12"),
            item("LARD-12", "Label the shelves", ""),
            item("HAMN-2 LARD-176", "Paint the boat", ""),
            item("HAMN-12", "Sails", ""),
            item("LARD-1", "Soup", ""),
        ];
        let first = |q: &str| {
            let m = Matcher::new(q);
            let scored = items.iter().filter_map(|i| Some((m.score_item(i)?, i)));
            let best = scored.max_by_key(|(score, _)| *score);
            best.map(|(_, i)| i.subtitle.as_str())
        };
        for q in ["LARD-12", "lard-12", " #lard-12 ", "lard12", "Lard 12"] {
            assert_eq!(first(q), Some("LARD-12"), "{q}");
        }
        // It moved to another board and got a new number there.
        assert_eq!(first("LARD-176"), Some("HAMN-2"));
        assert_eq!(first("lard176"), Some("HAMN-2"));
        assert_eq!(first("lard-1"), Some("LARD-1"));
        assert_eq!(first("2"), Some("HAMN-2"));
        assert_eq!(first("176"), None, "only today's number goes by its digits");
        // Words are still words.
        assert_eq!(first("boat paint"), Some("HAMN-2"));
        assert_eq!(first("LARD-99"), None);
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
    fn ascii_shortcut_normalizes_like_full_nfd() {
        let full = |s: &str| -> String {
            s.nfd()
                .filter(|c| !is_combining_mark(*c))
                .flat_map(char::to_lowercase)
                .collect()
        };
        for s in [
            "Kattlåda",
            "VÄDER-plugin ÅÄÖ",
            "e\u{301}clair",     // decomposed é
            "A\u{30a}\u{301}bc", // two marks after an ASCII letter
            "İstanbul ǅ ß Ω",
            "\u{301}leading mark",
            "\u{65e5}\u{672c} and emoji 🐱!",
            "",
        ] {
            assert_eq!(normalize(s), full(s), "{s:?}");
        }
    }

    #[test]
    fn fast_typo_search_agrees_with_the_table() {
        // Small alphabet (with non-ASCII letters) so near-matches and swaps are common.
        let alphabet: Vec<char> = "abcdåö".chars().collect();
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % n as u64).unwrap()
        };
        // Miri runs ~1000x slower: a few hundred cases still cover every code path.
        let cases = if cfg!(miri) { 300 } else { 20_000 };
        for _ in 0..cases {
            let word: String = (0..=next(10)).map(|_| alphabet[next(6)]).collect();
            let hay: String = (0..next(24)).map(|_| alphabet[next(6)]).collect();
            let token = Token::new(word.clone());
            for k in 1..=2 {
                let token = Token {
                    max_typos: k,
                    ..token.clone()
                };
                assert_eq!(
                    approx_contains(&hay, &token),
                    approx_contains_table(&hay, &token.chars, k),
                    "{word:?} in {hay:?}, {k} typos"
                );
            }
        }
        let longest = Token::new("a".repeat(LONGEST_TYPED));
        assert!(approx_contains(&"a".repeat(LONGEST_TYPED - 2), &longest));
        assert!(!approx_contains(&"a".repeat(LONGEST_TYPED - 3), &longest));
    }

    /// A long text without spaces pasted into the search bar, or sent by an AI, made hubba
    /// hang for minutes.
    #[test]
    #[cfg_attr(miri, ignore)] // long texts
    fn a_very_long_word_is_searched_for_quickly() {
        let note = "å".repeat(200_000);
        let start = std::time::Instant::now();
        assert!(Matcher::new(&"å".repeat(100_000))
            .score_text(&note)
            .is_some());
        assert!(Matcher::new(&"å".repeat(200_001))
            .score_text(&note)
            .is_none());
        let other = format!("{}b", "å".repeat(100_000));
        assert!(Matcher::new(&other).score_text(&note).is_none());
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    fn item(id: &str, title: &str) -> SearchItem {
        SearchItem {
            id: id.into(),
            title: title.into(),
            ..Default::default()
        }
    }

    #[test]
    fn index_prepares_only_what_changed() {
        let mut index = SearchIndex::default();
        let items = vec![
            item("1", "Kattlåda"),
            item("2", "Login bug"),
            item("3", "Sync"),
        ];
        assert!(index.refresh(Some(1), || items.clone()));
        assert_eq!(index.prepared_count(), 3);
        // Same revision: not even asked.
        assert!(!index.refresh(Some(1), || unreachable!()));
        // Re-sorted: found by id, nothing prepared again.
        let mut sorted = items.clone();
        sorted.reverse();
        index.refresh(Some(2), || sorted.clone());
        assert_eq!(index.prepared_count(), 3);
        let ids: Vec<&str> = index
            .search(&Matcher::new("@"))
            .map(|(_, i)| i.id.as_str())
            .collect();
        assert!(ids.is_empty(), "a lone @ is an empty query");
        // One title edited, one item gone, one new: two prepared.
        sorted[0].title = "Sync login".into();
        sorted.remove(1);
        sorted.push(item("4", "Väder"));
        index.refresh(Some(3), || sorted.clone());
        assert_eq!(index.prepared_count(), 5);
        assert_eq!(index.len(), 3);
        let hits: Vec<&str> = index
            .search(&Matcher::new("login"))
            .map(|(_, i)| i.id.as_str())
            .collect();
        assert_eq!(
            hits,
            ["3"],
            "the edited title is searched, the deleted item is gone"
        );
        assert_eq!(index.search(&Matcher::new("vader")).count(), 1);
        // Keywords aren't kept, but a change to them is still noticed.
        sorted[2].keywords = "regn sol".into();
        index.refresh(Some(4), || sorted.clone());
        assert_eq!(index.prepared_count(), 6);
        assert_eq!(index.search(&Matcher::new("regn")).count(), 1);
        index.refresh(Some(5), || sorted.clone());
        assert_eq!(index.prepared_count(), 6);
        let scores: Vec<bool> = index
            .scores(&Matcher::new("katt"))
            .map(|s| s.is_some())
            .collect();
        assert_eq!(scores, [false, true, false]);
    }

    #[test]
    fn index_without_revision_asks_again_only_when_stale() {
        let mut index = SearchIndex::default();
        assert!(index.refresh(None, || vec![item("1", "a")]));
        assert!(!index.refresh(None, || unreachable!()));
        index.mark_stale();
        assert!(index.refresh(None, || vec![item("1", "b")]));
        // Stale doesn't matter to a plugin that has a revision.
        assert!(index.refresh(Some(7), || vec![item("1", "b")]));
        index.mark_stale();
        assert!(!index.refresh(Some(7), || unreachable!()));
    }

    #[test]
    fn index_scores_like_score_item() {
        let items = vec![
            SearchItem {
                id: "1".into(),
                title: "Fix the sensor".into(),
                subtitle: "T-1 · To do".into(),
                keywords: "kattlåda home assistant".into(),
                scopes: vec!["Hemma".into()],
                codes: "T-1 WEB-4".into(),
                waits: false,
            },
            item("2", "Bygga väder-plugin"),
        ];
        let mut index = SearchIndex::default();
        index.set_items(items.clone());
        for q in [
            "katt sensor",
            "pluign",
            "@hem",
            "t-1",
            "web-4",
            "vader plugin",
            "xyz",
        ] {
            let m = Matcher::new(q);
            let direct: Vec<Option<i32>> = items.iter().map(|i| m.score_item(i)).collect();
            let indexed: Vec<Option<i32>> = index.scores(&m).collect();
            assert_eq!(direct, indexed, "{q}");
        }
    }

    #[test]
    fn actions_compete_with_finds_only_when_asked_for() {
        let action = |title: &str| SearchAction {
            title: title.into(),
            ..Default::default()
        };
        let done = action("Move T-12 to Done");
        let task = item("1", "Remove what is done from the list");
        let score = |q: &str| {
            let m = Matcher::new(q);
            (m.score_action(&done), m.score_item(&task))
        };
        let (a, t) = score("done");
        assert!(a < t, "a word in it is not enough: {a:?} {t:?}");
        let (a, t) = score("done mov");
        assert!(a.unwrap() > t.unwrap(), "{a:?} {t:?}");
        assert_eq!(score("move shop").0, None, "every word must be there");
        assert_eq!(
            score("@hubba done").0,
            None,
            "a board name asks for its tasks"
        );
        assert_eq!(score("").0, None);
        let light = Matcher::new("high").score_action(&action("Theme: hubba light"));
        assert_eq!(light, None, "a typo away, and nobody asked for a theme");
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(Matcher::new("  ").score_text("anything").is_none());
    }
}
