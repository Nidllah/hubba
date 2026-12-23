//! Changes one entry in a YAML settings file and leaves every other character alone: the
//! YAML part of `ai_config.rs`, which also checks the result before it is saved.
//!
//! A parser only says where things are; the change itself is cutting and pasting text.
//! What isn't recognised gives `None`, never a guess.

use std::fmt::Write as _;
use std::ops::Range;

use saphyr_parser::{Event, Parser, ScalarStyle, Span};
use serde_json::{Map, Value};

use crate::claude::SERVER_NAME;

/// Deeper than any settings file, and shallow enough for the stack.
const MAX_DEPTH: usize = 64;

/// Positions are bytes in the text.
#[derive(Debug)]
struct Node {
    start: usize,
    /// Behind the last thing in it, not counting spaces and comments.
    end: usize,
    /// How far in it starts.
    col: usize,
    /// Written as `{…}` or `[…]`, not as lines: behind the opening bracket.
    open: Option<usize>,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Null,
    Scalar(String),
    /// Lines of text behind a `|` or `>`.
    Lines(String),
    Alias(usize),
    List(Vec<Node>),
    Map(Vec<Pair>),
}

#[derive(Debug)]
struct Pair {
    key: String,
    /// Where the key starts, and behind its `:`.
    start: usize,
    colon: usize,
    value: Node,
}

struct Reader<'a> {
    text: &'a str,
    /// The parser counts characters: where each one starts.
    bytes: Vec<usize>,
    events: Parser<'a, saphyr_parser::StrInput<'a>>,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<(Event<'static>, Range<usize>, usize), String> {
        let (event, Span { start, end }) = self
            .events
            .next_event()
            .ok_or("it ends too early")?
            .map_err(|e| e.to_string())?;
        let byte = |i: usize| self.bytes.get(i).copied().unwrap_or(self.text.len());
        let range = byte(start.index())..byte(end.index());
        Ok((owned(event), range, start.col()))
    }

    fn node(&mut self, depth: usize) -> Result<Node, String> {
        let first = self.next()?;
        self.node_from(first, depth)
    }

    fn node_from(
        &mut self,
        (event, at, col): (Event<'static>, Range<usize>, usize),
        depth: usize,
    ) -> Result<Node, String> {
        if depth > MAX_DEPTH {
            return Err("it is nested too deep".into());
        }
        let start = at.start;
        let open = self.text[at.clone()]
            .ends_with(['{', '['])
            .then_some(at.end);
        let mut end = at.end;
        let kind = match event {
            Event::Scalar(s, ScalarStyle::Plain, ..) => {
                end = start + self.text[start..end].trim_end().len();
                if matches!(&*s, "" | "~" | "null" | "Null" | "NULL") {
                    Kind::Null
                } else {
                    Kind::Scalar(s.into_owned())
                }
            }
            Event::Scalar(s, ScalarStyle::Literal | ScalarStyle::Folded, ..) => {
                Kind::Lines(s.into_owned())
            }
            Event::Scalar(s, ..) => Kind::Scalar(s.into_owned()),
            Event::Alias(id) => Kind::Alias(id),
            Event::SequenceStart(..) => {
                end = start;
                let mut list = Vec::new();
                loop {
                    let next = self.next()?;
                    if next.0 == Event::SequenceEnd {
                        break;
                    }
                    let item = self.node_from(next, depth + 1)?;
                    end = end.max(item.end);
                    list.push(item);
                }
                end = self.closed(open, end)?;
                Kind::List(list)
            }
            Event::MappingStart(..) => {
                end = start;
                let mut pairs: Vec<Pair> = Vec::new();
                loop {
                    let next = self.next()?;
                    if next.0 == Event::MappingEnd {
                        break;
                    }
                    let pair = self.pair(next, depth)?;
                    if pairs.iter().any(|p| p.key == pair.key) {
                        return Err(format!("`{}` is there twice", pair.key));
                    }
                    end = end.max(pair.value.end);
                    pairs.push(pair);
                }
                end = self.closed(open, end)?;
                Kind::Map(pairs)
            }
            _ => return Err("it has something unexpected in it".into()),
        };
        Ok(Node {
            start,
            end,
            col,
            open,
            kind,
        })
    }

    /// Behind the `}` or `]` of a list written with them; `end` is the end of what is in it.
    fn closed(&self, open: Option<usize>, end: usize) -> Result<usize, String> {
        let Some(open) = open else {
            return Ok(end);
        };
        let from = end.max(open);
        let mut comment = false;
        for (i, c) in self.text[from..].char_indices() {
            match c {
                '\n' => comment = false,
                _ if comment => {}
                '#' => comment = true,
                '}' | ']' => return Ok(from + i + 1),
                _ => {}
            }
        }
        Err("a bracket isn't closed".into())
    }

    fn pair(
        &mut self,
        key: (Event<'static>, Range<usize>, usize),
        depth: usize,
    ) -> Result<Pair, String> {
        let Event::Scalar(name, ..) = &key.0 else {
            return Err("it has a key that isn't a word".into());
        };
        let (name, start) = (name.to_string(), key.1.start);
        let key_end = self.node_from(key, depth + 1)?.end;
        let rest = &self.text[key_end..];
        let spaces = rest.len() - rest.trim_start().len();
        // `{a, b}` has keys without a colon.
        let colon = key_end + usize::from(rest[spaces..].starts_with(':')) * (spaces + 1);
        let mut value = self.node(depth + 1)?;
        if matches!(value.kind, Kind::Null) && value.end <= value.start {
            // Nothing written: the parser puts it at whatever comes next.
            (value.start, value.end) = (colon, colon);
        }
        Ok(Pair {
            key: name,
            start,
            colon,
            value,
        })
    }
}

fn owned(e: Event<'_>) -> Event<'static> {
    match e {
        Event::Scalar(s, style, id, _) => Event::Scalar(s.into_owned().into(), style, id, None),
        Event::SequenceStart(id, _) => Event::SequenceStart(id, None),
        Event::MappingStart(id, _) => Event::MappingStart(id, None),
        Event::Alias(id) => Event::Alias(id),
        Event::DocumentStart(b) => Event::DocumentStart(b),
        Event::Nothing => Event::Nothing,
        Event::StreamStart => Event::StreamStart,
        Event::StreamEnd => Event::StreamEnd,
        Event::DocumentEnd => Event::DocumentEnd,
        Event::SequenceEnd => Event::SequenceEnd,
        Event::MappingEnd => Event::MappingEnd,
    }
}

/// `None`: only comments, or nothing at all.
fn parse(text: &str) -> Result<Option<Node>, String> {
    let mut r = Reader {
        text,
        bytes: text.char_indices().map(|(i, _)| i).collect(),
        events: Parser::new_from_str(text),
    };
    let mut root = None;
    loop {
        match r.next()?.0 {
            Event::StreamEnd => return Ok(root),
            Event::DocumentStart(_) if root.is_some() => {
                return Err("it has several documents in it".into())
            }
            Event::DocumentStart(_) => {
                let node = r.node(0)?;
                root = (!matches!(node.kind, Kind::Null)).then_some(node);
            }
            _ => {}
        }
    }
}

/// What the file says, to compare with. Every word and number is a string, as written:
/// what it would mean to the app doesn't matter here. An empty `list` counts as none.
pub fn values(text: &str, list: &str) -> Result<Value, String> {
    let mut root = parse(text)?.map_or_else(|| Value::Object(Map::new()), |n| n.value());
    if root.get(list).is_some_and(Value::is_null) {
        root.as_object_mut().map(|r| r.shift_remove(list));
    }
    Ok(root)
}

impl Node {
    fn value(&self) -> Value {
        match &self.kind {
            Kind::Null => Value::Null,
            Kind::Scalar(s) | Kind::Lines(s) => s.as_str().into(),
            Kind::Alias(id) => format!("*{id}").into(),
            Kind::List(l) => l.iter().map(Self::value).collect(),
            Kind::Map(m) => m
                .iter()
                .map(|p| (p.key.clone(), p.value.value()))
                .collect::<Map<_, _>>()
                .into(),
        }
    }

    fn pairs(&self) -> Option<&[Pair]> {
        match &self.kind {
            Kind::Map(m) => Some(m),
            _ => None,
        }
    }

    /// Ends with lines of text: a line end after them would be part of the text.
    fn ends_in_lines(&self) -> bool {
        match &self.kind {
            Kind::Lines(_) => true,
            Kind::List(l) => l.last().is_some_and(Self::ends_in_lines),
            Kind::Map(m) => m.last().is_some_and(|p| p.value.ends_in_lines()),
            _ => false,
        }
    }

    fn get(&self, key: &str) -> Option<&Pair> {
        self.pairs()?.iter().find(|p| p.key == key)
    }
}

/// Set the fields in `set` on our entry in `list`; the entry, and the list, are added when
/// they aren't there.
pub fn set(text: &str, list: &str, set: &[(&str, Value)]) -> Option<String> {
    let mut text = text.to_owned();
    let root = parse(&text).ok()?;
    let servers = root.as_ref().and_then(|r| r.get(list));
    if servers.is_none_or(|s| s.value.get(SERVER_NAME).is_none()) {
        return add_entry(text, root.as_ref(), list, set);
    }
    // One field at a time: each change moves what comes after it.
    for (key, value) in set {
        let root = parse(&text).ok()??;
        let entry = &root.get(list)?.value.get(SERVER_NAME)?.value;
        let new = inline(value)?;
        if let Some(old) = entry.get(key) {
            text.replace_range(old.colon..old.value.end, &format!(" {new}"));
        } else if let Some(open) = entry.open {
            let comma = if entry.pairs()?.is_empty() { "" } else { ", " };
            text.insert_str(open, &format!("{key}: {new}{comma}"));
        } else {
            let line = own_line(&text, entry.pairs()?.first()?.start)?;
            let indent = " ".repeat(entry.col);
            text.insert_str(line, &format!("{indent}{key}: {new}\n"));
        }
    }
    Some(text)
}

fn add_entry(
    mut text: String,
    root: Option<&Node>,
    list: &str,
    set: &[(&str, Value)],
) -> Option<String> {
    let lines = |col: usize| {
        let indent = " ".repeat(col);
        let mut out = format!("{indent}{SERVER_NAME}:\n");
        for (k, v) in set {
            writeln!(out, "{indent}  {k}: {}", inline(v)?).ok()?;
        }
        Some(out)
    };
    let end_line = |text: &mut String| {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
    };
    if let Some(Node {
        open: Some(_),
        kind: Kind::Map(pairs),
        start,
        end,
        ..
    }) = root
    {
        if pairs.is_empty() {
            // The whole file is `{}`.
            text.replace_range(start..end, &format!("{list}:\n{}", lines(2)?.trim_end()));
            return Some(text);
        }
    }
    let cut_off = !text.ends_with('\n');
    if root
        .is_some_and(|r| r.pairs().is_none() || r.open.is_some() || (cut_off && r.ends_in_lines()))
    {
        return None;
    }
    let col = root.map_or(0, |r| r.col);
    let Some(servers) = root.and_then(|r| r.get(list)) else {
        end_line(&mut text);
        write!(text, "{}{list}:\n{}", " ".repeat(col), lines(col + 2)?).ok()?;
        return Some(text);
    };
    let value = &servers.value;
    let empty = match &value.kind {
        Kind::Null => true,
        Kind::Map(pairs) => pairs.is_empty(),
        _ => return None,
    };
    if let (false, Some(open)) = (empty, value.open) {
        let fields = set
            .iter()
            .map(|(k, v)| Some(format!("{k}: {}", inline(v)?)))
            .collect::<Option<Vec<_>>>()?
            .join(", ");
        text.insert_str(open, &format!("{SERVER_NAME}: {{{fields}}}, "));
        return Some(text);
    }
    let entry_col = if empty { col + 2 } else { value.col };
    if empty {
        // `mcp_servers: {}`: lines follow instead.
        if text[servers.colon..value.end].contains('\n') {
            return None;
        }
        text.replace_range(servers.colon..value.end, "");
    }
    // First in the list, so a comment above another entry stays above that one.
    let at = next_line(&text, servers.colon);
    if at == text.len() {
        end_line(&mut text);
        text.push_str(&lines(entry_col)?);
    } else {
        text.insert_str(at, &lines(entry_col)?);
    }
    Some(text)
}

/// Take our entry out of `list`, and the list too when nothing else was in it.
pub fn remove(text: &str, list: &str) -> Option<String> {
    let root = parse(text).ok()??;
    let servers = root.get(list)?;
    let pairs = servers.value.pairs()?;
    let entry = servers.value.get(SERVER_NAME)?;
    let mut out = text.to_owned();
    if servers.value.open.is_some() {
        let (mut from, mut to) = (entry.start, entry.value.end);
        let rest = &text[to..];
        if let Some(after) = rest.trim_start().strip_prefix(',') {
            to = text.len() - after.trim_start_matches(' ').len();
        } else if let Some(before) = text[..from].trim_end().strip_suffix(',') {
            from = before.len();
        }
        out.replace_range(from..to, "");
        return Some(out);
    }
    let from = own_line(text, entry.start)?;
    let end = entry.value.end;
    let to = if text[..end].ends_with('\n') {
        end
    } else {
        next_line(text, end)
    };
    if pairs.len() > 1 {
        out.replace_range(from..to, "");
    } else if text[servers.colon..from].trim().is_empty() {
        out.replace_range(own_line(text, servers.start)?..to, "");
    } else {
        // Comments of the user's are in there: keep the list, empty.
        out.replace_range(from..to, "");
        out.insert_str(servers.colon, " {}");
    }
    Some(out)
}

/// Where the line after `at` starts.
fn next_line(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i + 1)
}

/// The start of the line, if only spaces come before `at` on it.
fn own_line(text: &str, at: usize) -> Option<usize> {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    text[line..at].chars().all(|c| c == ' ').then_some(line)
}

/// A text or a list of texts, always in quotes: `yes`, `1.0` and `C:\…` stay texts.
fn inline(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if s.chars().any(char::is_control) => serde_json::to_string(s).ok(),
        Value::String(s) => Some(format!("'{}'", s.replace('\'', "''"))),
        Value::Array(a) => {
            let items: Vec<String> = a.iter().map(inline).collect::<Option<_>>()?;
            Some(format!("[{}]", items.join(", ")))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LIST: &str = "mcp_servers";
    const ENTRY: &str = "  hubba:\n    command: 'C:\\hubba.exe'\n    args: ['mcp']\n";

    fn fields() -> Vec<(&'static str, Value)> {
        vec![
            ("command", json!(r"C:\hubba.exe")),
            ("args", json!(["mcp"])),
        ]
    }

    fn add(text: &str) -> String {
        let new = set(text, LIST, &fields()).unwrap_or_else(|| panic!("{text}"));
        let v = values(&new, LIST).unwrap_or_else(|e| panic!("{e}\n{new}"));
        assert_eq!(
            v[LIST]["hubba"],
            json!({"command": r"C:\hubba.exe", "args": ["mcp"]}),
            "{new}"
        );
        new
    }

    #[test]
    fn added_and_removed_without_a_trace() {
        for (old, new) in [
            // No list yet.
            ("", format!("mcp_servers:\n{ENTRY}")),
            ("# only a comment\n", format!("# only a comment\nmcp_servers:\n{ENTRY}")),
            (
                "# Å\nmodel: 'x' # best\n\n# mcp_servers:\n#   time:\n",
                format!("# Å\nmodel: 'x' # best\n\n# mcp_servers:\n#   time:\nmcp_servers:\n{ENTRY}"),
            ),
            // Others in it, a comment above the first.
            (
                "a: 1\nmcp_servers: # mine\n  # work\n  time:\n    command: uvx\n    args:\n    - x\nz: |\n  text\n",
                format!("a: 1\nmcp_servers: # mine\n{ENTRY}  # work\n  time:\n    command: uvx\n    args:\n    - x\nz: |\n  text\n"),
            ),
            // On one line.
            (
                "mcp_servers: {time: {command: uvx}} # all\nb: 1\n",
                "mcp_servers: {hubba: {command: 'C:\\hubba.exe', args: ['mcp']}, time: {command: uvx}} # all\nb: 1\n".into(),
            ),
        ] {
            let got = add(old);
            assert_eq!(got, new);
            assert_eq!(remove(&got, LIST).unwrap(), old);
        }
    }

    #[test]
    fn an_empty_list_is_filled() {
        for (old, rest) in [
            ("mcp_servers: {}\nb: 1\n", "b: 1\n"),
            ("mcp_servers:\nb: 1\n", "b: 1\n"),
            ("mcp_servers: null\nb: 1\n", "b: 1\n"),
            ("mcp_servers:", ""),
        ] {
            assert_eq!(add(old), format!("mcp_servers:\n{ENTRY}{rest}"), "{old}");
            assert_eq!(remove(&add(old), LIST).unwrap(), rest);
        }
        let commented = "mcp_servers: {} # none\n  # time:\nb: 1\n";
        let new = add(commented);
        assert_eq!(
            new,
            format!("mcp_servers: # none\n{ENTRY}  # time:\nb: 1\n")
        );
        assert_eq!(remove(&new, LIST).unwrap(), commented);
    }

    #[test]
    fn a_file_with_an_empty_map_is_filled() {
        assert_eq!(add("# x\n{}\n"), format!("# x\nmcp_servers:\n{ENTRY}"));
    }

    #[test]
    fn lists_without_an_indent_are_measured_right() {
        // The parser says such a list starts at its first item.
        let old =
            "mcp_servers:\n  hubba:\n    env:\n    - []\n    - {a: 'b\n\n        '}\n  b: 1\n";
        assert_eq!(remove(old, LIST).unwrap(), "mcp_servers:\n  b: 1\n");
    }

    #[test]
    fn our_entry_is_found_anywhere_in_the_list() {
        let old = "mcp_servers:\n    a: {url: x}\n    \"hubba\":\n        command: old # c\n        args:\n        - one\n        - two\n        env:\n            K: v\n    # about b\n    b:\n        url: y\n";
        assert_eq!(
            add(&old.replace("        env:\n            K: v\n", "")),
            "mcp_servers:\n    a: {url: x}\n    \"hubba\":\n        command: 'C:\\hubba.exe' # c\n        args: ['mcp']\n    # about b\n    b:\n        url: y\n"
        );
        let kept = set(old, LIST, &fields()).unwrap();
        assert!(kept.contains("        env:\n            K: v\n"), "{kept}");
        assert_eq!(
            remove(old, LIST).unwrap(),
            "mcp_servers:\n    a: {url: x}\n    # about b\n    b:\n        url: y\n"
        );
        // Fields that aren't there yet.
        assert_eq!(
            set("mcp_servers:\n  hubba:\n    timeout: 9\n", LIST, &fields()).unwrap(),
            "mcp_servers:\n  hubba:\n    args: ['mcp']\n    command: 'C:\\hubba.exe'\n    timeout: 9\n"
        );
        add("mcp_servers: {b: 1, hubba: {}}\n");
        assert_eq!(
            remove("mcp_servers: {b: 1, hubba: {command: x}}\n", LIST).unwrap(),
            "mcp_servers: {b: 1}\n"
        );
    }

    #[test]
    fn quotes_in_a_path() {
        assert_eq!(
            inline(&json!("/home/o'neil/hubba")).unwrap(),
            "'/home/o''neil/hubba'"
        );
        let text = set("", LIST, &[("command", json!("/a'b/#: å"))]).unwrap();
        assert_eq!(
            values(&text, LIST).unwrap(),
            json!({LIST: {"hubba": {"command": "/a'b/#: å"}}})
        );
    }

    #[test]
    fn strange_files_are_refused() {
        for text in [
            "a: 1\na: 2\n",
            "a: 1\n---\nb: 2\n",
            "a: [1\n",
            "? [a]\n: 1\n",
            "a: *nobody\n",
        ] {
            assert!(values(text, LIST).is_err(), "{text}");
        }
        let deep = "[".repeat(5000) + &"]".repeat(5000);
        assert!(values(&format!("a: {deep}"), LIST).is_err());
        for text in [
            "{a: 1}\n",
            "- a\n",
            "mcp_servers: x\n",
            "mcp_servers: [a]\n",
        ] {
            assert_eq!(set(text, LIST, &fields()), None, "{text}");
        }
    }
}
