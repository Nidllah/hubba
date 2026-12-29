//! "Write shorter, please": what a person says in the chat about how the assistant writes.
//!
//! Found from the person's own message alone, before anything else is read. Nothing on a
//! board, however it is worded, gets here, and nothing is remembered without a yes (T-32).

use hubba_core::chat::{Manner, GAPS};
use serde_json::{json, Value};

/// A message without any of these isn't about it, and the model isn't asked.
const HINTS: [&str; 41] = [
    "kort",
    "lång",
    "utförlig",
    "detalj",
    "punkt",
    "list",
    "fråg",
    "emoji",
    "smiley",
    "glad",
    "pepp",
    "saklig",
    "lugn",
    "rolig",
    "torr",
    "kalla mig",
    "till mig",
    "svar",
    "skriv",
    "prata",
    "låt",
    "sluta",
    "alltid",
    "aldrig",
    "kom ihåg",
    "short",
    "long",
    "brief",
    "detail",
    "bullet",
    "question",
    "answer",
    "write",
    "talk",
    "cheer",
    "calm",
    "call me",
    "always",
    "never",
    "remember",
    "stop ",
];

const RULES: &str = "\
You sort messages that a person writes to a helper for task boards. \"kind\":
- request: the person wants something done or answered. Everything about tasks, titles, notes, steps, lists and boards is this, also when it says \"short\", \"emojis\" or \"remember\".
- writing_style: the person says how the helper itself should write or ask from now on, or complains about how it writes.
- both: one message with a request and a writing_style wish.
Then fill in the style that the person asks for: length, shape, questions, tone, emojis. What the person doesn't mention is not_said.
own_words: a style wish that none of those fields can say, as a short English instruction. Else empty.";

const NOT_SAID: &str = "not_said";

/// The words in the form for each of [`GAPS`], first the one for `false`.
const FIELDS: [(&str, [&str; 2]); 5] = [
    ("length", ["shorter", "longer"]),
    ("shape", ["bullet_points", "plain_sentences"]),
    ("questions", ["one_at_a_time", "all_at_once"]),
    ("tone", ["factual", "cheerful"]),
    ("emojis", ["no_emojis", "use_emojis"]),
];

/// Without them it takes almost every message for a request.
const EXAMPLES: [(&str, &str, &str, &str); 13] = [
    ("lägg till en task: ring mormor", "request", "", ""),
    ("dina svar är för långa", "writing_style", "shorter", ""),
    ("make the note on HOME-2 shorter", "request", "", ""),
    (
        "please stop using lists",
        "writing_style",
        "plain_sentences",
        "",
    ),
    (
        "byt prio på bilen till hög, och fråga bara en sak åt gången",
        "both",
        "one_at_a_time",
        "",
    ),
    (
        "skriv till mig som en pirat",
        "writing_style",
        "",
        "Write like a pirate",
    ),
    ("ha engelska titlar på tavlan bilen", "request", "", ""),
    (
        "mindre utrop och glada tillrop tack",
        "writing_style",
        "factual",
        "",
    ),
    (
        "jag vill ha smileys i dina svar",
        "writing_style",
        "use_emojis",
        "",
    ),
    ("inga smileys", "writing_style", "no_emojis", ""),
    (
        "ge mig lite mer kött på benen när du skriver",
        "writing_style",
        "longer",
        "",
    ),
    ("prata lite roligare", "writing_style", "cheerful", ""),
    ("vad är viktigast idag?", "request", "", ""),
];

/// Could this be a wish? Quick, and says yes too often.
pub fn may_be(message: &str) -> bool {
    let message = message.to_lowercase();
    HINTS.iter().any(|hint| message.contains(hint))
}

/// What the model fills in, and what it is shown first.
pub fn form(message: &str) -> (Value, Vec<Value>) {
    let mut fields =
        json!({"kind": {"type": "string", "enum": ["request", "writing_style", "both"]}});
    let mut names = vec!["kind"];
    for (name, [no, yes]) in FIELDS {
        fields[name] = json!({"type": "string", "enum": [NOT_SAID, no, yes]});
        names.push(name);
    }
    fields["own_words"] = json!({"type": "string", "maxLength": 80});
    names.push("own_words");
    let form = json!({"type": "object", "properties": fields, "required": names});

    let mut messages = vec![json!({"role": "system", "content": RULES})];
    for (message, kind, said, own) in EXAMPLES {
        let mut answer = json!({"kind": kind, "own_words": own});
        for (name, words) in FIELDS {
            let word = words.into_iter().find(|w| *w == said);
            answer[name] = word.unwrap_or(NOT_SAID).into();
        }
        messages.push(json!({"role": "user", "content": message}));
        messages.push(json!({"role": "assistant", "content": answer.to_string()}));
    }
    messages.push(json!({"role": "user", "content": message}));
    (form, messages)
}

/// `now` as the person wants it according to the filled in form, and whether that was all
/// they wrote about. `None`: they didn't ask for anything new.
pub fn read(form: &Value, now: &Manner) -> Option<(Manner, bool)> {
    let kind = form["kind"].as_str()?;
    if kind == "request" {
        return None;
    }
    let mut new = now.clone();
    let mut said = false;
    for (gap, (name, words)) in FIELDS.iter().enumerate() {
        if let Some(word) = words.iter().position(|w| form[name] == *w) {
            new.pick(gap, word == 1);
            said = true;
        }
    }
    if let Some(own) = form["own_words"].as_str().filter(|_| !said) {
        if !own.trim().is_empty() {
            own.clone_into(&mut new.own);
        }
    }
    let new = new.tidy();
    (new != *now).then_some((new, kind == "writing_style"))
}

/// What changes from `old` to `new`, a line for each.
pub fn difference(old: &Manner, new: &Manner) -> String {
    let mut lines = Vec::new();
    for ((gap, old), new) in GAPS.iter().zip(old.picks()).zip(new.picks()) {
        if old != new {
            let word = |pick: bool| gap.words[usize::from(pick)];
            lines.push(format!("{}: {} → {}", gap.name, word(old), word(new)));
        }
    }
    if old.own != new.own {
        lines.push(format!("In your own words: “{}”", new.own));
        if !old.own.is_empty() {
            lines.push(format!("Instead of: “{}”", old.own));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_fits_the_form() {
        let (form, messages) = form("hej");
        assert_eq!(messages.len(), 2 * EXAMPLES.len() + 2);
        for (_, _, said, _) in EXAMPLES {
            assert!(said.is_empty() || FIELDS.iter().any(|f| f.1.contains(&said)));
        }
        assert_eq!(form["required"].as_array().unwrap().len(), 7);
    }

    #[test]
    fn reads_what_was_asked_for() {
        let now = Manner {
            in_detail: true,
            ..Manner::default()
        };
        let form = |kind: &str, length: &str, own: &str| json!({"kind": kind, "length": length, "own_words": own});
        assert_eq!(read(&form("request", "shorter", ""), &now), None);
        assert_eq!(read(&form("writing_style", "longer", ""), &now), None);
        assert_eq!(
            read(&form("writing_style", "shorter", "Write shorter"), &now),
            Some((Manner::default(), true))
        );
        let (new, only) = read(&form("both", "not_said", " Call me\ncaptain "), &now).unwrap();
        assert!(!only && new.in_detail && new.own == "Call me captain");
        assert_eq!(
            difference(
                &now,
                &Manner {
                    own: "a".into(),
                    ..Manner::default()
                }
            ),
            "Length: in detail → short\nIn your own words: “a”"
        );
    }

    #[test]
    fn most_messages_are_not_looked_at() {
        assert!(may_be("Skriv lite kortare tack"));
        assert!(!may_be("lägg till köp mjölk"));
        assert!(!may_be("vad ska jag göra idag?"));
    }
}
