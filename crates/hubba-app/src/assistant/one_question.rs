//! One question at a time.
//!
//! A small model that is told to ask one thing still asks three now and then, and then the
//! person has a form to fill in. The first question of an answer stays, the others are left
//! out, also for the model: it asks again when it is their turn (T-32).

/// `answer` without its second question and later ones. `titles`: titles of tasks with a
/// question mark in them, which are no questions to the person.
pub fn one_question(answer: &str, titles: &[&str]) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut asked = false;
    let mut rest = answer;
    while !rest.is_empty() {
        let (sentence, after) = rest.split_at(sentence(rest).unwrap_or(rest.len()));
        rest = after;
        let end = closed(sentence.trim_end());
        let asks = end.ends_with('?') && !titles.iter().any(|t| end.ends_with(t));
        if !(asks && asked) {
            kept.push(sentence);
        }
        asked |= asks;
    }
    // "For example:" with nothing after it any more.
    if kept.len() > 1 && kept.concat().len() < answer.len() {
        kept.pop_if(|last| closed(last.trim_end()).ends_with(':'));
    }
    kept.concat().trim_end().to_owned()
}

/// Without what may close a sentence after its dot.
fn closed(text: &str) -> &str {
    text.trim_end_matches(['"', '\'', ')', '*', '”', '’'])
}

/// Where the first whole sentence in `text` ends, with the space after it.
fn sentence(text: &str) -> Option<usize> {
    for (at, c) in text.char_indices() {
        let after = &text[at + c.len_utf8()..];
        if c == '\n' {
            return Some(text.len() - after.len());
        }
        if c != ' ' {
            continue;
        }
        let word = text[..at].rsplit(char::is_whitespace).next().unwrap_or("");
        let end = closed(word);
        // Not the dot in "2. Next", nor the one in "e.g. blue".
        let number = end
            .trim_end_matches('.')
            .bytes()
            .all(|b| b.is_ascii_digit());
        let goes_on = end.ends_with('.') && after.starts_with(char::is_lowercase);
        if end.ends_with(['.', '!', '?']) && !number && !goes_on {
            return Some(text.len() - after.len());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> String {
        one_question(text, &[])
    }

    #[test]
    fn keeps_the_first_question() {
        assert_eq!(cut("Which one? Or both? "), "Which one?");
        assert_eq!(cut("Which one? For example:\n- A?\n- B?"), "Which one?");
        assert_eq!(
            cut("**Which one?** (Or both?) Tell me."),
            "**Which one?** Tell me."
        );
        assert_eq!(
            cut("Bra!\n1. Mörkt läge: Text eller allt?\n2. Galleri: Hur många?\n3. Om mig: Vad?"),
            "Bra!\n1. Mörkt läge: Text eller allt?"
        );
        assert_eq!(
            cut("Vilken bugg?\n- HEMS-1 Safari\n- SPEL-3 Save\nVilken av dem?"),
            "Vilken bugg?\n- HEMS-1 Safari\n- SPEL-3 Save"
        );
    }

    #[test]
    fn leaves_other_answers_alone() {
        for text in [
            "Klart.",
            "Done. HOME-1 is high now.\n\n- a\n- b",
            "See example.com/?a=b. Is that right?",
            "What color?",
            "Vad ska knappen heta (t.ex. byt läge)?",
            "",
        ] {
            assert_eq!(cut(text), text);
        }
    }

    #[test]
    fn a_title_is_no_question() {
        let text = "- HOME-1 What now? (todo)\n- HOME-2 Why?\nWhich first?";
        assert_eq!(one_question(text, &["What now?", "Why?"]), text);
    }
}
