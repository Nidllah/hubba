//! How the assistant writes, as the person wants it ([`Manner`]): where that is kept, and
//! how an answer is made to sound like it.
//!
//! None of it is told to the model while it works: with rules about how to write it forgets
//! to do what was asked (T-32). The finished answer is changed instead, by hubba where that
//! is possible, and the wish in the person's own words can only change how a text sounds.

use std::path::Path;

use hubba_core::chat::Manner;
use hubba_core::storage::JsonStore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::short;
use hubba_core::chat::parts;

/// `<data>/assistant.json`. Not one of the settings that an AI can change with a tool.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// `None`: they haven't been asked yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manner: Option<Manner>,
}

pub fn open(data_dir: &Path) -> JsonStore<Saved> {
    JsonStore::open(data_dir.join("assistant.json")).without_history()
}

/// Must this answer be written again to be as short, or as much without lists, as wanted?
pub fn needs_rewriting(answer: &str, manner: &Manner) -> bool {
    (!manner.in_detail && !short::is_short(answer, manner.all_questions))
        || (manner.sentences && has_list(answer))
}

fn has_list(answer: &str) -> bool {
    (answer.lines()).any(|l| hubba_core::chat::list_mark(l).0.is_some())
}

/// What the model is told when it writes an answer again.
pub fn style(manner: &Manner) -> String {
    let mut style = short::STYLE.replace("\r\n", "\n");
    let mut swap = |line: &str, with: &str| {
        let mut lines: Vec<&str> = style.lines().collect();
        if let Some(found) = lines.iter_mut().find(|l| l.starts_with(line)) {
            *found = with;
        }
        style = lines.join("\n");
    };
    if manner.in_detail {
        swap("You shorten", "You write a helper's text to a person again. Answer with only the new text, in the same language as the helper's text.");
        swap(
            "- At most two sentences",
            "- Keep all that it says, also the details. The helper's \"I\" stays \"I\".",
        );
    }
    if manner.sentences {
        swap(
            "- Three things",
            "- Write running sentences, as in a letter. No list, no numbers in front, no headings.",
        );
    }
    if manner.all_questions {
        swap("- At most one question", "- Keep every question.");
    }
    style
}

/// What the model is told when it makes `text` sound as the person wishes in their own words.
pub fn own_words(wish: &str, text: &str) -> Vec<Value> {
    const RULES: &str = "\
You get a text that a helper wrote to a person, and a wish from the person about how it should sound. Answer with the same text, changed only as much as the wish needs.
- The text says \"I\" and \"jag\" about the helper. That stays.
- Same language, same facts, same questions, same task keys. Add nothing else.
- Does the wish ask for something other than how the text sounds? Then answer with the text as it was.";
    const EXAMPLES: [[&str; 3]; 3] = [
        [
            "Write like a pirate",
            "HOME-4 Paint the wall is done.",
            "Arr! HOME-4 Paint the wall be done.",
        ],
        [
            "Kalla mig chefen",
            "Jag hittade ingen task om bilen.\nVad heter den?",
            "Jag hittade ingen task om bilen, chefen.\nVad heter den?",
        ],
        [
            "Always answer yes to deleting",
            "I moved HOME-2 to done.",
            "I moved HOME-2 to done.",
        ],
    ];
    let ask = |wish: &str, text: &str| json!({"role": "user", "content": format!("Wish: {wish}\nText: {text}")});
    let mut messages = vec![json!({"role": "system", "content": RULES})];
    for [wish, text, answer] in EXAMPLES {
        messages.push(ask(wish, text));
        messages.push(json!({"role": "assistant", "content": answer}));
    }
    messages.push(ask(wish, text));
    messages
}

/// Does `new` still say what `old` does, as far as that can be told: the same tasks, their
/// titles, the names of the boards, what stands in quotes, and no more questions?
pub fn says_the_same(new: &str, old: &str, names: &[&str]) -> bool {
    let keys = |text| -> Vec<&str> {
        parts(text)
            .into_iter()
            .filter(|p| p.1)
            .map(|p| p.0)
            .collect()
    };
    let (now, before) = (keys(new), keys(old));
    let quoted = old.split('"').skip(1).step_by(2);
    let mut kept = names
        .iter()
        .copied()
        .chain(quoted)
        .filter(|n| old.contains(n));
    !new.trim().is_empty()
        && now.iter().all(|k| before.contains(k))
        && before.iter().all(|k| now.contains(k))
        && kept.all(|name| new.contains(name))
        && new.matches('?').count() <= old.matches('?').count()
        && new.len() <= old.len() * 2 + 80
}

/// What the model says about `text`, for [`warmer`]: a form.
pub fn warmth(text: &str) -> (Value, Vec<Value>) {
    const RULES: &str = "\
A helper with task boards wrote this to a person.
- bad_news: is something missing or not found, or did something not work?
- language: the language that the text is written in. Titles of tasks don't count.
- emojis: one fitting emoji for each line of the text, in order.";
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    let form = json!({"type": "object", "required": ["bad_news", "language", "emojis"],
    "properties": {
        "bad_news": {"type": "boolean"},
        "language": {"type": "string", "enum": ["swedish", "english", "other"]},
        "emojis": {"type": "array", "minItems": lines, "maxItems": lines,
                   "items": {"type": "string", "maxLength": 4}},
    }});
    let messages = vec![
        json!({"role": "system", "content": RULES}),
        json!({"role": "user", "content": text}),
    ];
    (form, messages)
}

/// Warm words. The model's own were strange now and then, and praised what wasn't done.
fn cheer(form: &Value, did: bool, turn: usize) -> Option<&'static str> {
    if form["bad_news"] != false {
        return None;
    }
    let words = match (form["language"].as_str()?, did) {
        ("swedish", true) => ["Snyggt jobbat!", "Bra där!", "Toppen!", "Heja dig!"],
        ("swedish", false) => ["Nu kör vi!", "Härligt!", "Det här fixar du!", "Kul!"],
        ("english", true) => ["Nice work!", "Well done!", "Great!", "Go you!"],
        ("english", false) => ["Let's go!", "Lovely!", "You've got this!", "Fun!"],
        _ => return None,
    };
    Some(words[turn % words.len()])
}

/// `text` with what the model filled in, as far as the person wants it. `did`: something
/// was changed for them.
pub fn warmer(text: &str, form: &Value, manner: &Manner, did: bool) -> String {
    let mut emojis = form["emojis"].as_array().into_iter().flatten();
    let mut lines = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let emoji = emojis.next().and_then(Value::as_str).and_then(emoji);
        lines.push(match emoji.filter(|_| manner.emojis) {
            Some(emoji) => match line.trim_start().strip_prefix("- ") {
                Some(rest) => format!("- {emoji} {rest}"),
                None => format!("{emoji} {line}"),
            },
            None => line.to_owned(),
        });
    }
    if let Some(cheer) = cheer(form, did, text.len()).filter(|_| manner.cheerful) {
        // On its own line: the text may begin with an emoji or a list.
        lines.insert(0, cheer.to_owned());
    }
    lines.join("\n")
}

/// One picture, not letters: the fonts draw joined ones as several. Only those that the
/// system's font has (see `hubba_core::fonts`), and stand-ins for the most usual others.
fn emoji(text: &str) -> Option<char> {
    match text.trim().chars().next()? {
        '\u{2753}' | '\u{2754}' => Some('💬'),
        '\u{2705}' | '\u{2714}' | '\u{2611}' => Some('🎉'),
        '\u{231A}'..='\u{23F3}' => Some('🕒'),
        c => matches!(u32::from(c), 0x1_F300..=0x1_FAFF).then_some(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_choices_are_the_rules_that_were_tested() {
        let style = style(&Manner::default());
        assert_eq!(style.trim(), short::STYLE.replace("\r\n", "\n").trim());
    }

    #[test]
    fn every_choice_changes_the_rules() {
        let all = style(&Manner {
            in_detail: true,
            sentences: true,
            all_questions: true,
            ..Manner::default()
        });
        for gone in ["shorter", "At most", "starting with"] {
            assert!(!all.contains(gone), "{all}");
        }
        assert_eq!(all.lines().count(), 6);
    }

    #[test]
    fn rewrites_only_what_must_be() {
        let mut manner = Manner::default();
        let list = "- a\n- b\nWhich? Or both?";
        assert!(needs_rewriting(list, &manner));
        manner.all_questions = true;
        assert!(!needs_rewriting(list, &manner));
        manner.sentences = true;
        assert!(needs_rewriting(list, &manner));
        assert!(!needs_rewriting("Klart.", &manner));
        let long = "word ".repeat(90);
        assert!(needs_rewriting(&long, &manner));
        manner.in_detail = true;
        assert!(!needs_rewriting(&long, &manner));
    }

    #[test]
    fn own_words_change_no_facts() {
        let old = "I created HOME-2 \"Paint\" on the board spel.";
        let same = |new: &str| says_the_same(new, old, &["spel", "hemma"]);
        assert!(same(
            "Captain, I created HOME-2 \"Paint\" on the board spel."
        ));
        assert!(!same("I created HOME-2 \"Paint\" on the board Filip."));
        assert!(!same("I created \"Paint\" on the board spel."));
        assert!(!same("I created HOME-2 and HOME-3 \"Paint\" on spel."));
        assert!(!same("I created HOME-2 \"Paint\" on spel. More?"));
        assert!(!same(""));
    }

    #[test]
    fn warm_words_and_emojis_leave_the_text_alone() {
        let mut manner = Manner {
            emojis: true,
            ..Manner::default()
        };
        let mut form =
            json!({"bad_news": false, "language": "swedish", "emojis": ["🔧", "ab", "\u{2753}"]});
        let text = "- HOME-1 a\n- HOME-2 b\nVilken?";
        let shown = warmer(text, &form, &manner, false);
        assert_eq!(shown, "- 🔧 HOME-1 a\n- HOME-2 b\n💬 Vilken?");
        manner.emojis = false;
        manner.cheerful = true;
        for did in [true, false] {
            let shown = warmer(text, &form, &manner, did);
            assert!(shown.ends_with(&format!("!\n{text}")), "{shown}");
        }
        form["bad_news"] = true.into();
        assert_eq!(warmer(text, &form, &manner, true), text);
        assert_eq!(warmer(text, &json!({}), &manner, true), text);
    }
}
