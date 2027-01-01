//! Where in a long text the typed words are (T-251): the line under a search result, and
//! the place to open the item at.

use std::ops::Range;

use unicode_normalization::char::is_combining_mark;

use super::{approx_contains, normalize, push_normalized, Matcher, Token};

/// Words this close together (bytes) can be seen in one line.
const TOGETHER: usize = 90;
/// What is shown of a line: this much before the first word, and at most this much in all.
const BEFORE: usize = 24;
const LONGEST: usize = 180;

/// The best place in a text: the words there that were searched for, close together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Each word, in bytes of the text. At least one.
    pub marks: Vec<Range<usize>>,
}

/// A line of an item where the words of a search are: see [`crate::Plugin::search_line`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchLine {
    /// Whose text it is: "Description", "Claude, notes".
    pub place: String,
    pub text: String,
    /// The words in `text`, in bytes.
    pub marks: Vec<Range<usize>>,
}

impl Spot {
    /// The line it is in, cut short around the words. `text` is the one it was found in.
    pub fn line(&self, place: String, text: &str) -> SearchLine {
        let (first, last) = (self.marks[0].start, self.marks[self.marks.len() - 1].end);
        let start = text[..first].rfind('\n').map_or(0, |i| i + 1);
        let end = text[last..].find('\n').map_or(text.len(), |i| last + i);
        // A list or a heading: its sign says nothing here.
        let sign = |c: char| c.is_whitespace() || "#-*>".contains(c);
        let start = end - text[start..end].trim_start_matches(sign).len();
        let mut from = start;
        if first > start + BEFORE {
            let near = text.ceil_char_boundary(first - BEFORE);
            // From the start of a word, if there is one.
            let word = text[near..first].find(char::is_whitespace);
            from = word.map_or(near, |i| near + i);
            from = first - text[from..first].trim_start().len();
        }
        let to = end.min(text.floor_char_boundary((from + LONGEST).max(last)));
        let before = if from > start { "…" } else { "" };
        let after = if to < end { "…" } else { "" };
        let moved = |at: usize| at - from + before.len();
        SearchLine {
            place,
            text: format!("{before}{}{after}", text[from..to].trim_end()),
            marks: (self.marks.iter())
                .map(|m| moved(m.start)..moved(m.end))
                .collect(),
        }
    }
}

/// How good a place is: how many of the words to look for are there, how many of them all,
/// and how well they fit.
type Worth = (u32, u32, u32);

/// A word of the text, and which of the typed ones it is (as bits).
struct Found {
    at: Range<usize>,
    typed: u64,
    fits: u32,
}

impl Matcher {
    /// The place in these texts that shows best why an item was found: which text, and where
    /// in it. `None` when every word is in what is `shown` already (its title), or when they
    /// are only found in another way (a typed word spread over two).
    pub fn spot<'a>(
        &self,
        texts: impl Iterator<Item = &'a str> + Clone,
        shown: &[&str],
    ) -> Option<(usize, Spot)> {
        let shown: Vec<String> = shown.iter().map(|s| normalize(s)).collect();
        let tokens = &self.tokens[..self.tokens.len().min(64)];
        let mut wanted = 0u64;
        for (i, t) in tokens.iter().enumerate() {
            if !shown.iter().any(|s| s.contains(t.text.as_str())) {
                wanted |= 1 << i;
            }
        }
        if wanted == 0 {
            return None;
        }
        // Words with typos in them only if there is nothing better: it is slower too.
        [false, true].into_iter().find_map(|typos| {
            let mut best: Option<(Worth, usize, Spot)> = None;
            for (n, text) in texts.clone().enumerate() {
                let found = find(tokens, text, typos);
                if let Some((worth, spot)) = densest(&found, text, wanted) {
                    if best.as_ref().is_none_or(|b| worth > b.0) {
                        best = Some((worth, n, spot));
                    }
                }
            }
            best.map(|(_, n, spot)| (n, spot))
        })
    }
}

/// Every word of `text` that is one of the typed.
fn find(tokens: &[Token], text: &str, typos: bool) -> Vec<Found> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut start = None;
    let end = std::iter::once((text.len(), ' '));
    for (i, c) in text.char_indices().chain(end) {
        if c.is_alphanumeric() || is_combining_mark(c) {
            start.get_or_insert(i);
            continue;
        }
        let Some(from) = start.take() else { continue };
        plain.clear();
        let word = &text[from..i];
        if word.is_ascii() {
            plain.push_str(word);
            plain.make_ascii_lowercase();
        } else {
            push_normalized(&mut plain, word);
        }
        let (mut typed, mut fits) = (0u64, 0);
        for (n, t) in tokens.iter().enumerate() {
            let fit = match plain.find(t.text.as_str()) {
                Some(0) if plain.len() == t.text.len() => 3,
                Some(0) => 2,
                Some(_) => 1,
                None if typos && t.max_typos > 0 && approx_contains(&plain, t) => 1,
                None => continue,
            };
            typed |= 1 << n;
            fits += fit;
        }
        if typed != 0 {
            out.push(Found {
                at: from..i,
                typed,
                fits,
            });
        }
    }
    out
}

/// The best words that are close together on one line. The first of two as good.
fn densest(found: &[Found], text: &str, wanted: u64) -> Option<(Worth, Spot)> {
    let mut best: Option<(Worth, Range<usize>)> = None;
    for (i, first) in found.iter().enumerate() {
        let (mut typed, mut fits, mut end) = (0u64, 0, i);
        for f in &found[i..] {
            let near = f.at.end <= first.at.start + TOGETHER || end == i;
            if !near || text[first.at.start..f.at.start].contains('\n') {
                break;
            }
            // The same word again says nothing new.
            if f.typed & !typed != 0 {
                fits += f.fits;
            }
            typed |= f.typed;
            end += 1;
        }
        let worth = ((typed & wanted).count_ones(), typed.count_ones(), fits);
        if worth.0 > 0 && best.as_ref().is_none_or(|b| worth > b.0) {
            best = Some((worth, i..end));
        }
    }
    best.map(|(worth, r)| {
        let mut typed = 0;
        let new = |f: &&Found| {
            let new = f.typed & !typed != 0;
            typed |= f.typed;
            new
        };
        let marks = found[r].iter().filter(new);
        let marks = marks.map(|f| f.at.clone()).collect();
        (worth, Spot { marks })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line found, with the words in brackets.
    fn line(query: &str, shown: &str, texts: &[&str]) -> Option<String> {
        let (n, spot) = Matcher::new(query).spot(texts.iter().copied(), &[shown])?;
        let l = spot.line(n.to_string(), texts[n]);
        let mut out = format!("{}: ", l.place);
        let mut done = 0;
        for m in &l.marks {
            out += &[&l.text[done..m.start], "[", &l.text[m.clone()], "]"].concat();
            done = m.end;
        }
        Some(out + &l.text[done..])
    }

    #[test]
    fn the_line_with_most_of_the_words() {
        let notes = [
            "Reading works.",
            "Step one.\n- convert old data first when reading it\nDone",
        ];
        assert_eq!(
            line("convert when reading", "Barcode", &notes).unwrap(),
            "1: [convert] old data first [when] [reading] it"
        );
        assert_eq!(
            line("read", "Barcode", &notes).unwrap(),
            "0: [Reading] works."
        );
        // A word in the title is no reason to show another one.
        assert_eq!(line("barcode", "Barcode", &["a barcode"]), None);
        assert_eq!(
            line("barcode data", "Barcode", &["barcode", "old data"]).unwrap(),
            "1: old [data]"
        );
        assert_eq!(
            line("for you", "", &["Waiting for you: is it your sofa?"]).unwrap(),
            "0: Waiting [for] [you]: is it your sofa?"
        );
        assert_eq!(line("sofa", "Barcode", &notes), None);
        assert_eq!(line("", "Barcode", &notes), None);
    }

    #[test]
    fn accents_typos_and_long_lines() {
        assert_eq!(
            line("kattlada", "", &["Töm kattlådan nu"]).unwrap(),
            "0: Töm [kattlådan] nu"
        );
        assert_eq!(
            line("kattlda", "", &["Töm kattlådan nu"]).unwrap(),
            "0: Töm [kattlådan] nu"
        );
        let text = format!("{}the word is here {}", "åäö ".repeat(50), "x ".repeat(200));
        let l = line("word", "", &[&text]).unwrap();
        assert!(
            l.starts_with("0: …äö åäö ") || l.starts_with("0: …åäö "),
            "{l}"
        );
        assert!(l.contains("the [word] is here") && l.ends_with('…'), "{l}");
        assert!(l.len() < 220);
    }

    #[test]
    fn no_text_breaks_it() {
        let odd = [
            "",
            "\n",
            "å\u{301}",
            "\u{1f469}\u{200d}\u{1f467} o\u{308}l",
            "-",
            "a\u{301}\n\nb",
        ];
        for q in ["a", "å", "ol", "b a", "\u{1f469}"] {
            for t in odd {
                let _ = line(q, "", &[t]);
            }
            let all = odd.join("x");
            let _ = line(q, "", &[&all]);
        }
    }
}
