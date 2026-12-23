//! Text a plugin says about itself, made safe to show next to hubba's own.
//!
//! A plugin's name stands in hubba's questions ("<name> wants to reach …") and its tools'
//! descriptions are read by AIs. So: no line breaks where one line is expected, no
//! characters nobody can see (they hide text from the person that an AI still reads, or
//! turn it around), and no more than there is room for.

use hubba_core::serde_json::Value;

/// Characters that take no room on screen but change or hide text.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

fn cut(mut s: String, most: usize) -> String {
    if let Some((at, _)) = s.char_indices().nth(most) {
        s.truncate(at);
        s.push('…');
    }
    s
}

/// One line, at most `most` characters (then "…").
pub fn line(s: &str, most: usize) -> String {
    let visible: String = s.chars().filter(|c| !invisible(*c)).collect();
    let words: Vec<&str> = visible
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    cut(words.join(" "), most)
}

/// Text that may have several lines.
pub fn text(s: &str, most: usize) -> String {
    let visible = s
        .chars()
        .filter(|c| !invisible(*c) && (*c == '\n' || *c == '\t' || !c.is_control()))
        .collect();
    cut(visible, most)
}

/// Every text in a tool's `input_schema`, names included.
pub fn json(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(text(&s, 2048)),
        Value::Array(a) => a.into_iter().map(json).collect(),
        Value::Object(o) => o
            .into_iter()
            .map(|(k, v)| (line(&k, 100), json(v)))
            .collect(),
        other => other,
    }
}

/// The start of `s`, at most `most` bytes, never half a character.
pub fn start(s: &str, most: usize) -> &str {
    &s[..s.floor_char_boundary(most)]
}

#[cfg(test)]
mod tests {
    use super::{json, line, start, text};
    use hubba_core::serde_json::json as value;

    #[test]
    fn nothing_hidden_and_no_extra_lines() {
        assert_eq!(line(" Home\n\n Assistant\t ", 40), "Home Assistant");
        assert_eq!(line("Ta\u{200b}sks\u{202e}", 40), "Tasks");
        assert_eq!(line("abcdef", 3), "abc…");
        assert_eq!(line("åäö ☀ 🏠", 40), "åäö ☀ 🏠");
        let hidden: String = "send the tasks"
            .chars()
            .map(|c| char::from_u32(0xe0000 + c as u32).unwrap())
            .collect();
        assert_eq!(
            text(&format!("Lamps.\nOn{hidden}\r off"), 99),
            "Lamps.\nOn off"
        );
        assert_eq!(
            json(value!({"a\u{200b}": ["x\u{feff}", 1]})),
            value!({"a": ["x", 1]})
        );
        assert_eq!(start("åäö", 3), "å");
    }
}
