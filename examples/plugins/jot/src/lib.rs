//! Jot: quick notes your AI can write and read. An example hubba plugin.
//!
//! Build: `cargo build --release --target wasm32-unknown-unknown`
//! Install: copy `target/wasm32-unknown-unknown/release/jot.wasm` into hubba's
//! `my-plugins` folder (`hubba where` prints it) and restart hubba.

use hubba_plugin::{
    args, json, register, Info, JsonStore, Plugin, SearchItem, Tool, ToolResult, Value,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Data {
    notes: Vec<Note>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Note {
    id: u64,
    text: String,
    /// Milliseconds since 1970.
    created: i64,
}

pub struct Jot {
    data: JsonStore<Data>,
}

impl Plugin for Jot {
    fn info() -> Info {
        Info {
            id: "jot",
            name: "Jot",
            icon: "✎",
            description: "Quick notes your AI can write and read.",
            guide: "Jot keeps short notes. Use jot_add to save one, jot_list to read them, \
                    jot_delete to remove one by its id.",
        }
    }

    fn new() -> Self {
        Self {
            data: JsonStore::open("notes.json"),
        }
    }

    fn refresh(&mut self) {
        self.data.reload_if_changed();
    }

    fn tools(&self) -> Vec<Tool> {
        vec![
            Tool::new(
                "add",
                "Save a short note. Returns the new note with its id.",
                json!({
                    "type": "object",
                    "properties": {"text": {"type": "string", "description": "The note"}},
                    "required": ["text"]
                }),
            ),
            Tool::new(
                "list",
                "All notes, newest first: [{id, text, created}].",
                json!({"type": "object", "properties": {}}),
            ),
            Tool::new(
                "delete",
                "Delete the note with this id.",
                json!({
                    "type": "object",
                    "properties": {"id": {"type": "integer"}},
                    "required": ["id"]
                }),
            ),
        ]
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        match name {
            "add" => {
                let text = args::required_str(&args, "text")?.trim().to_owned();
                if text.is_empty() {
                    return Err("the note is empty".into());
                }
                let note = Note {
                    id: hubba_plugin::random_u64() >> 12,
                    text,
                    created: hubba_plugin::now_ms(),
                };
                self.data.update(|d| d.notes.push(note.clone()));
                Ok(note_json(&note))
            }
            "list" => Ok(Value::Array(
                self.data.get().notes.iter().rev().map(note_json).collect(),
            )),
            "delete" => {
                let id = args::i64(&args, "id").ok_or("missing `id`")?;
                let removed = self.data.update(|d| {
                    let before = d.notes.len();
                    d.notes.retain(|n| i64::try_from(n.id).ok() != Some(id));
                    before != d.notes.len()
                });
                if removed {
                    Ok(json!("deleted"))
                } else {
                    Err(format!("no note with id {id}"))
                }
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    fn search_items(&self) -> Vec<SearchItem> {
        self.data
            .get()
            .notes
            .iter()
            .map(|n| SearchItem {
                id: n.id.to_string(),
                title: n.text.clone(),
                subtitle: "Note".into(),
                ..SearchItem::default()
            })
            .collect()
    }

    fn search_revision(&self) -> Option<u64> {
        Some(self.data.generation())
    }
}

fn note_json(n: &Note) -> Value {
    json!({"id": n.id, "text": n.text, "created": n.created})
}

register!(Jot);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_list_delete() {
        let mut jot = Jot::new();
        let note = jot.call_tool("add", json!({"text": "buy milk"})).unwrap();
        let list = jot.call_tool("list", json!({})).unwrap();
        assert_eq!(list[0]["text"], "buy milk");
        jot.call_tool("delete", json!({"id": note["id"]})).unwrap();
        assert_eq!(jot.call_tool("list", json!({})).unwrap(), json!([]));
        assert!(jot.call_tool("add", json!({"text": " "})).is_err());
    }
}
