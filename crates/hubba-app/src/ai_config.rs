//! Adds hubba to (and takes it out of) the MCP settings file of another app.
//!
//! These files belong to the user and to other programs, so the rules are strict:
//!
//! - Only the characters of our own entry change. Comments, order, spacing and line
//!   endings elsewhere stay exactly as they were (JSON with comments, TOML and YAML).
//! - A file that can't be read or understood is never written.
//! - The old file is saved next to it (`<name>.hubba-backup`) before anything is written.
//! - The new text is read back and compared with the old one before it is saved: if
//!   anything but our entry differs, nothing is written.
//! - The new file replaces the old one in one step, with the same access rights.
//!
//! Which app keeps its settings where is in `ai_apps.rs` (and `claude.rs`).

use std::io::Write as _;
use std::path::{Path, PathBuf};

use jsonc_parser::cst::{CstInputValue, CstRootNode};
use jsonc_parser::ParseOptions;
use serde_json::{json, Map, Value};
use toml_edit::DocumentMut;

use crate::ai_yaml;
use crate::claude::{Launch, SERVER_NAME};

/// How a settings file is written, and the name of the list of MCP servers in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// JSON; comments and trailing commas are accepted and kept.
    Json(&'static str),
    Toml(&'static str),
    /// See `ai_yaml.rs`.
    Yaml(&'static str),
}

/// What [`connect`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Updated,
    AlreadySet,
}

/// What a settings file says about hubba.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Starts exactly this hubba.
    Connected,
    /// Has a hubba entry, but for another copy of the program or another data folder.
    Outdated,
    NotConnected,
    /// The file is there but can't be understood; connecting would fail.
    Unreadable(String),
}

/// Add hubba to `path`, or correct the entry that is there. Anything else on our entry
/// (`env`, tool approvals…) is kept. `extra` are fields this app also wants; they are
/// only written when the entry doesn't have them.
pub fn connect(
    path: &Path,
    format: Format,
    launch: &Launch,
    extra: &[(&str, Value)],
) -> Result<Change, String> {
    let old = read(path)?;
    let text = old.as_deref().unwrap_or("");
    let entry = entry_in(&values(path, format, text)?, format);
    let mut set = vec![("command", json!(launch.exe.to_string_lossy()))];
    set.push(("args", json!(launch.args)));
    let mut change = Change::Added;
    if let Some(entry) = &entry {
        if set.iter().all(|(k, v)| entry.get(k) == Some(v)) {
            return Ok(Change::AlreadySet);
        }
        change = Change::Updated;
    }
    set.extend(
        extra
            .iter()
            .filter(|(k, _)| entry.as_ref().is_none_or(|e| e.get(*k).is_none()))
            .cloned(),
    );
    let new = match format {
        Format::Json(list) => json_set(text, list, &set),
        Format::Toml(list) => toml_set(text, list, &set),
        Format::Yaml(list) => yaml_edit(text, |t| ai_yaml::set(t, list, &set)),
    }
    .ok_or_else(|| {
        format!(
            "{} is written in a way hubba doesn't understand; left it untouched",
            path.display()
        )
    })?;
    save(path, format, old.as_deref(), &new)?;
    Ok(change)
}

/// Take hubba out of `path`. `Ok(false)`: it wasn't there, nothing changed.
pub fn disconnect(path: &Path, format: Format) -> Result<bool, String> {
    let Some(old) = read(path)? else {
        return Ok(false);
    };
    if !old.contains(SERVER_NAME) {
        // Also for a file with a mistake in it: hubba isn't what is wrong there.
        return Ok(false);
    }
    if entry_in(&values(path, format, &old)?, format).is_none() {
        return Ok(false);
    }
    let new = match format {
        Format::Json(list) => json_remove(&old, list),
        Format::Toml(list) => toml_remove(&old, list),
        Format::Yaml(list) => yaml_edit(&old, |t| ai_yaml::remove(t, list)),
    }
    .ok_or_else(|| format!("couldn't take hubba out of {}", path.display()))?;
    save(path, format, Some(&old), &new)?;
    Ok(true)
}

pub fn state(path: &Path, format: Format, launch: &Launch) -> State {
    let root = match read(path).and_then(|t| values(path, format, t.as_deref().unwrap_or(""))) {
        Ok(v) => v,
        Err(e) => return State::Unreadable(e),
    };
    match entry_in(&root, format) {
        None => State::NotConnected,
        Some(e)
            if e.get("command") == Some(&json!(launch.exe.to_string_lossy()))
                && e.get("args") == Some(&json!(launch.args)) =>
        {
            State::Connected
        }
        Some(_) => State::Outdated,
    }
}

impl State {
    /// For agents and the command line.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Outdated => "old path",
            Self::NotConnected => "not connected",
            Self::Unreadable(_) => "unreadable settings",
        }
    }
}

pub fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".hubba-backup")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

// ---------------------------------------------------------------------------------------
// Files

/// `None`: there is no such file.
pub fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("can't read {}: {e}", path.display())),
    }
}

fn save(path: &Path, format: Format, old: Option<&str>, new: &str) -> Result<(), String> {
    let before = values(path, format, old.unwrap_or(""))?;
    let same = values(path, format, new)
        .is_ok_and(|after| without_hubba(before, format) == without_hubba(after, format));
    if !same {
        return Err(format!(
            "changing {} would have changed more than hubba's own entry; left it untouched",
            path.display()
        ));
    }
    replace(path, old, new)
}

/// Write `new` in one step, with a copy of the `old` text next to it. Nothing is written if
/// the file no longer says `old` (`None`: there was no file).
pub fn replace(path: &Path, old: Option<&str>, new: &str) -> Result<(), String> {
    // A settings file can be a link into a dotfiles folder: change what it points to.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let tmp = with_suffix(&target, ".hubba-tmp");
    let write = || -> Result<(), String> {
        if old.is_some() {
            // Copies (not fresh files), so both keep the access rights of the original:
            // these files can hold passwords.
            let backup = backup_path(path);
            std::fs::copy(&target, &backup)
                .map_err(|e| format!("can't save a backup at {}: {e}", backup.display()))?;
            std::fs::copy(&target, &tmp)
                .map_err(|e| format!("can't write {}: {e}", tmp.display()))?;
        }
        // On the disk before it takes the old file's place, also if the power is cut.
        std::fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(new.as_bytes()).and_then(|()| f.sync_all()))
            .map_err(|e| format!("can't write {}: {e}", tmp.display()))?;
        if read(path)?.as_deref() != old {
            return Err(format!(
                "{} was changed by another program just now; left it untouched. Try again.",
                path.display()
            ));
        }
        std::fs::rename(&tmp, &target).map_err(|e| format!("can't write {}: {e}", path.display()))
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Some Windows editors put an invisible mark first in the file.
fn split_bom(text: &str) -> (&str, &str) {
    text.strip_prefix('\u{feff}')
        .map_or(("", text), |rest| ("\u{feff}", rest))
}

// ---------------------------------------------------------------------------------------
// What a file says, whatever its format

fn values(path: &Path, format: Format, text: &str) -> Result<Value, String> {
    let (_, text) = split_bom(text);
    if text.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let untouched = |why: &str| {
        format!(
            "{} {why}; left it untouched. Fix it or add hubba by hand.",
            path.display()
        )
    };
    let (root, list) = match format {
        Format::Json(list) => {
            let root = CstRootNode::parse(text, &json_options())
                .map_err(|e| untouched(&format!("isn't valid JSON ({e})")))?;
            (root.to_serde_value().unwrap_or_default(), list)
        }
        Format::Toml(list) => {
            let doc: DocumentMut = text
                .parse()
                .map_err(|e| untouched(&format!("isn't valid TOML ({e})")))?;
            (toml_table(doc.as_table()), list)
        }
        Format::Yaml(list) => {
            let root = ai_yaml::values(text, list)
                .map_err(|e| untouched(&format!("isn't valid YAML ({e})")))?;
            (root, list)
        }
    };
    let ok = root.is_object()
        && root.get(list).is_none_or(|servers| {
            servers.is_object() && servers.get(SERVER_NAME).is_none_or(Value::is_object)
        });
    if ok {
        Ok(root)
    } else {
        Err(untouched("doesn't look like this app's settings"))
    }
}

fn list_name(format: Format) -> &'static str {
    match format {
        Format::Json(list) | Format::Toml(list) | Format::Yaml(list) => list,
    }
}

fn entry_in(root: &Value, format: Format) -> Option<Value> {
    root.get(list_name(format))?.get(SERVER_NAME).cloned()
}

fn without_hubba(mut root: Value, format: Format) -> Value {
    let list = list_name(format);
    if let Some(servers) = root.get_mut(list).and_then(Value::as_object_mut) {
        servers.shift_remove(SERVER_NAME);
        if servers.is_empty() {
            if let Some(root) = root.as_object_mut() {
                root.shift_remove(list);
            }
        }
    }
    root
}

fn toml_table(t: &dyn toml_edit::TableLike) -> Value {
    t.iter()
        .map(|(k, v)| (k.to_owned(), toml_item(v)))
        .collect::<Map<_, _>>()
        .into()
}

fn toml_item(item: &toml_edit::Item) -> Value {
    if let Some(t) = item.as_table_like() {
        return toml_table(t);
    }
    if let Some(list) = item.as_array_of_tables() {
        return list.iter().map(|t| toml_table(t)).collect();
    }
    item.as_value().map_or(Value::Null, toml_value)
}

fn toml_value(v: &toml_edit::Value) -> Value {
    use toml_edit::Value as T;
    match v {
        T::String(s) => json!(s.value()),
        T::Integer(n) => json!(n.value()),
        T::Boolean(b) => json!(b.value()),
        T::Array(a) => a.iter().map(toml_value).collect(),
        T::InlineTable(t) => toml_table(t),
        // JSON has no infinity and no dates: compare them as text.
        T::Float(f) => json!(f.value().to_string()),
        T::Datetime(d) => json!(d.value().to_string()),
    }
}

// ---------------------------------------------------------------------------------------
// JSON

/// JSON plus what editors commonly allow in settings files, nothing stranger.
fn json_options() -> ParseOptions {
    ParseOptions {
        allow_comments: true,
        allow_trailing_commas: true,
        allow_loose_object_property_names: false,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    }
}

fn json_input(v: &Value) -> CstInputValue {
    match v {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(a) => CstInputValue::Array(a.iter().map(json_input).collect()),
        Value::Object(o) => {
            CstInputValue::Object(o.iter().map(|(k, v)| (k.clone(), json_input(v))).collect())
        }
    }
}

fn json_set(text: &str, list: &str, set: &[(&str, Value)]) -> Option<String> {
    let (bom, text) = split_bom(text);
    if text.trim().is_empty() {
        let entry: Map<String, Value> = set
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        let root = json!({list: {SERVER_NAME: entry}});
        return Some(serde_json::to_string_pretty(&root).ok()? + "\n");
    }
    let root = CstRootNode::parse(text, &json_options()).ok()?;
    let entry = root
        .object_value()?
        .object_value_or_create(list)?
        .object_value_or_create(SERVER_NAME)?;
    for (k, v) in set {
        match entry.get(k) {
            Some(prop) => prop.set_value(json_input(v)),
            None => {
                entry.append(k, json_input(v));
            }
        }
    }
    Some(format!("{bom}{root}"))
}

fn json_remove(text: &str, list: &str) -> Option<String> {
    let (bom, text) = split_bom(text);
    let root = CstRootNode::parse(text, &json_options()).ok()?;
    root.object_value()?
        .object_value(list)?
        .get(SERVER_NAME)?
        .remove();
    Some(format!("{bom}{root}"))
}

// ---------------------------------------------------------------------------------------
// TOML

fn toml_input(v: &Value) -> Option<toml_edit::Value> {
    Some(match v {
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => n.as_i64()?.into(),
        Value::String(s) => s.as_str().into(),
        Value::Array(a) => {
            toml_edit::Value::Array(a.iter().map(toml_input).collect::<Option<_>>()?)
        }
        Value::Null | Value::Object(_) => return None,
    })
}

fn toml_set(text: &str, list: &str, set: &[(&str, Value)]) -> Option<String> {
    let (bom, body) = split_bom(text);
    let mut doc: DocumentMut = body.parse().ok()?;
    let servers = doc
        .entry(list)
        .or_insert_with(|| {
            // No `[mcp_servers]` line of its own, only `[mcp_servers.hubba]`.
            let mut t = toml_edit::Table::new();
            t.set_implicit(true);
            t.into()
        })
        .as_table_like_mut()?;
    if servers.get(SERVER_NAME).is_none() {
        servers.insert(SERVER_NAME, toml_edit::table());
    }
    let entry = servers.get_mut(SERVER_NAME)?.as_table_like_mut()?;
    for (k, v) in set {
        let mut new = toml_input(v)?;
        if let Some(old) = entry.get(k).and_then(toml_edit::Item::as_value) {
            // Keeps a comment behind the value.
            *new.decor_mut() = old.decor().clone();
        }
        entry.insert(k, new.into());
    }
    Some(format!("{bom}{}", same_line_ends(body, doc.to_string())))
}

fn toml_remove(text: &str, list: &str) -> Option<String> {
    let (bom, body) = split_bom(text);
    let mut doc: DocumentMut = body.parse().ok()?;
    doc.get_mut(list)?
        .as_table_like_mut()?
        .remove(SERVER_NAME)?;
    Some(format!("{bom}{}", same_line_ends(body, doc.to_string())))
}

fn yaml_edit(text: &str, edit: impl FnOnce(&str) -> Option<String>) -> Option<String> {
    let (bom, body) = split_bom(text);
    Some(format!("{bom}{}", same_line_ends(body, edit(body)?)))
}

/// New lines are written with `\n`; a Windows file keeps its `\r\n`.
fn same_line_ends(old: &str, new: String) -> String {
    let windows = old.matches("\r\n").count();
    if windows > 0 && windows == old.matches('\n').count() {
        new.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: Format = Format::Json("mcpServers");
    const TOML: Format = Format::Toml("mcp_servers");
    const YAML: Format = Format::Yaml("mcp_servers");

    fn launch() -> Launch {
        Launch {
            exe: PathBuf::from("/opt/hubba/hubba"),
            args: vec!["mcp".into()],
        }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hubba-aiconf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(dir: &Path, text: &str) -> PathBuf {
        let f = dir.join("config");
        std::fs::write(&f, text).unwrap();
        f
    }

    fn get(f: &Path) -> String {
        std::fs::read_to_string(f).unwrap()
    }

    #[test]
    fn json_with_comments_keeps_every_other_character() {
        let d = temp("jsonc");
        let old = "// My settings\n{\n  \"theme\": \"One\", // nice\n  \"mcpServers\": {\n    /* work */\n    \"other\": { \"command\": \"x\" },\n  },\n  \"n\": 1.50,\n}\n";
        let f = put(&d, old);
        assert_eq!(state(&f, JSON, &launch()), State::NotConnected);
        assert_eq!(connect(&f, JSON, &launch(), &[]), Ok(Change::Added));
        let new = get(&f);
        assert_eq!(state(&f, JSON, &launch()), State::Connected);
        assert_eq!(get(&backup_path(&f)), old);
        for keep in [
            "// My settings\n{\n  \"theme\": \"One\", // nice\n",
            "    /* work */\n    \"other\": { \"command\": \"x\" },\n",
            "  \"n\": 1.50,\n}\n",
        ] {
            assert!(new.contains(keep), "{new}");
        }
        assert_eq!(connect(&f, JSON, &launch(), &[]), Ok(Change::AlreadySet));
        assert_eq!(disconnect(&f, JSON), Ok(true));
        assert_eq!(get(&f), old, "taking hubba out again leaves no trace");
        assert_eq!(disconnect(&f, JSON), Ok(false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn toml_keeps_comments_and_other_servers() {
        let d = temp("toml");
        let old = "# Codex\nmodel = \"gpt\" # best\n\n[mcp_servers.docs]\ncommand = \"npx\"\nargs = [\"-y\", \"docs\"]\n\n[projects.\"/a b\"]\ntrust_level = \"trusted\"\n";
        let f = put(&d, old);
        assert_eq!(connect(&f, TOML, &launch(), &[]), Ok(Change::Added));
        let new = get(&f);
        assert!(
            new.contains("[mcp_servers.hubba]\ncommand = \"/opt/hubba/hubba\"\nargs = [\"mcp\"]\n"),
            "{new}"
        );
        for line in old.lines() {
            assert!(new.contains(line), "{line} in {new}");
        }
        assert_eq!(state(&f, TOML, &launch()), State::Connected);
        assert_eq!(disconnect(&f, TOML), Ok(true));
        assert_eq!(get(&f), old);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_older_entry_is_corrected_and_its_extras_kept() {
        let d = temp("update");
        let f = put(
            &d,
            "[mcp_servers.hubba]\ncommand = 'C:\\old\\hubba.exe' # mine\nargs = [\"mcp\"]\nenabled = false\n\n[mcp_servers.hubba.env]\nA = \"b\"\n",
        );
        assert_eq!(state(&f, TOML, &launch()), State::Outdated);
        assert_eq!(connect(&f, TOML, &launch(), &[]), Ok(Change::Updated));
        let new = get(&f);
        assert!(
            new.contains("command = \"/opt/hubba/hubba\" # mine"),
            "{new}"
        );
        assert!(new.contains("enabled = false") && new.contains("A = \"b\""));

        let f = put(
            &d,
            r#"{"mcpServers": {"hubba": {"type": "local", "command": "old", "env": {"A": "b"}}}}"#,
        );
        let extra = [("type", json!("stdio")), ("tools", json!(["*"]))];
        assert_eq!(connect(&f, JSON, &launch(), &extra), Ok(Change::Updated));
        let v: Value = serde_json::from_str(&get(&f)).unwrap();
        assert_eq!(
            v["mcpServers"]["hubba"],
            json!({"type": "local", "command": "/opt/hubba/hubba", "env": {"A": "b"},
                   "args": ["mcp"], "tools": ["*"]})
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The new text is only saved when nothing else changed; these can't be done safely.
    #[test]
    fn yaml_where_something_else_would_change_is_left_alone() {
        let d = temp("yaml-odd");
        for text in [
            // Text that runs to the end of the file, and takes a line more with it.
            "a: |\n  text",
            // Something after the end mark.
            "a: 1\n...\n",
        ] {
            let f = put(&d, text);
            assert!(connect(&f, YAML, &launch(), &[]).is_err(), "{text}");
            assert_eq!(get(&f), text);
            assert!(!backup_path(&f).exists());
        }
        // Another entry uses a piece of ours.
        let text =
            "mcp_servers:\n  hubba:\n    command: x\n    env: &e {A: b}\n  other:\n    env: *e\n";
        let f = put(&d, text);
        assert!(disconnect(&f, YAML).is_err());
        assert_eq!(get(&f), text);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn toml_written_in_one_line_works_too() {
        let d = temp("inline");
        let f = put(&d, "mcp_servers = { docs = { command = \"npx\" } }\n");
        assert_eq!(connect(&f, TOML, &launch(), &[]), Ok(Change::Added));
        assert_eq!(state(&f, TOML, &launch()), State::Connected);
        assert!(get(&f).contains("docs = { command = \"npx\" }"));
        assert_eq!(disconnect(&f, TOML), Ok(true));
        assert_eq!(state(&f, TOML, &launch()), State::NotConnected);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_and_empty_files_get_only_hubba() {
        let d = temp("empty");
        for format in [JSON, TOML, YAML] {
            let f = d.join("new").join("config");
            assert_eq!(state(&f, format, &launch()), State::NotConnected);
            assert_eq!(disconnect(&f, format), Ok(false));
            assert_eq!(connect(&f, format, &launch(), &[]), Ok(Change::Added));
            assert_eq!(state(&f, format, &launch()), State::Connected);
            assert!(!backup_path(&f).exists(), "nothing to back up");
            std::fs::write(&f, " \n").unwrap();
            assert_eq!(connect(&f, format, &launch(), &[]), Ok(Change::Added));
            assert_eq!(state(&f, format, &launch()), State::Connected);
            std::fs::remove_dir_all(d.join("new")).unwrap();
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn files_it_cant_understand_are_never_touched() {
        let d = temp("broken");
        for (format, text) in [
            (JSON, "{ not json"),
            (JSON, "[]"),
            (JSON, r#"{"mcpServers": []}"#),
            (JSON, r#"{"mcpServers": {"hubba": "x"}}"#),
            (JSON, r#"{"a": 1 "b": 2}"#),
            (TOML, "a = "),
            (TOML, "mcp_servers = 1"),
            (TOML, "[[mcp_servers]]\nname = \"x\""),
            (YAML, "a: [1"),
            (YAML, "- a\n- b\n"),
            (YAML, "mcp_servers: [x]\n"),
            (YAML, "mcp_servers:\n  hubba: x\n"),
            (YAML, "a: 1\na: 2\n"),
            (YAML, "a: 1\n---\nb: 2\n"),
            (YAML, "base: &b\n  x: {url: y}\nmcp_servers: *b\n"),
        ] {
            let f = put(&d, text);
            assert!(connect(&f, format, &launch(), &[]).is_err(), "{text}");
            assert_ne!(disconnect(&f, format), Ok(true), "{text}");
            assert!(matches!(state(&f, format, &launch()), State::Unreadable(_)));
            assert_eq!(get(&f), text);
            assert!(!backup_path(&f).exists());
        }
        let f = d.join("latin1");
        std::fs::write(&f, b"{\"a\": \"\xe5\"}").unwrap();
        assert!(connect(&f, JSON, &launch(), &[]).is_err());
        assert_eq!(std::fs::read(&f).unwrap(), b"{\"a\": \"\xe5\"}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn windows_line_ends_and_byte_order_mark_stay() {
        let d = temp("crlf");
        for (format, old) in [
            (JSON, "\u{feff}{\r\n  \"a\": 1\r\n}\r\n"),
            (TOML, "\u{feff}a = 1\r\n\r\n[b]\r\nc = 2\r\n"),
            (
                YAML,
                "\u{feff}a: 1\r\nmcp_servers:\r\n  b:\r\n    url: x\r\nc: 2\r\n",
            ),
        ] {
            let f = put(&d, old);
            assert_eq!(connect(&f, format, &launch(), &[]), Ok(Change::Added));
            let new = get(&f);
            assert!(new.starts_with('\u{feff}'));
            assert_eq!(
                new.matches('\n').count(),
                new.matches("\r\n").count(),
                "{new:?}"
            );
            assert_eq!(state(&f, format, &launch()), State::Connected);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn links_and_access_rights_stay() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("link");
        let real = d.join("dotfiles");
        std::fs::write(&real, "a = 1\n").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = d.join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(connect(&link, TOML, &launch(), &[]), Ok(Change::Added));
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert!(get(&real).contains("hubba"));
        for f in [&real, &backup_path(&link)] {
            assert_eq!(f.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
