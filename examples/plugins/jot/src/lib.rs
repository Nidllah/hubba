//! Jot: quick notes your AI can write and read. An example hubba plugin.
//!
//! Build: `cargo build --release --target wasm32-unknown-unknown`
//! Install: copy `target/wasm32-unknown-unknown/release/jot.wasm` into hubba's
//! `my-plugins` folder (`hubba where` prints it) and restart hubba.

use hubba_plugin::{
    args, json, register, Info, JsonStore, Plugin, SearchItem, Text, Tool, ToolResult, Ui, Value,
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
    /// What is typed in the "New note" field (not saved).
    draft: String,
    /// The note picked in the search bar, shown highlighted.
    open: Option<u64>,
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
            ..Info::default()
        }
    }

    fn new() -> Self {
        Self {
            data: JsonStore::open("notes.json"),
            draft: String::new(),
            open: None,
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

    fn open_item(&mut self, item_id: &str) {
        self.open = item_id.parse().ok();
    }

    fn go_home(&mut self) {
        self.open = None;
    }

    fn location(&self) -> String {
        self.open.map(|id| id.to_string()).unwrap_or_default()
    }

    /// The page: a field to add a note, then every note as a card, newest first.
    fn ui(&mut self, ui: &mut Ui) {
        ui.heading("Jot");
        ui.muted("Quick notes. Your AI can add and read them too.");
        ui.space(8.0);
        ui.row(|ui| {
            ui.text_input("New note…", &mut self.draft);
            let enter = ui.enter_pressed();
            let ok = !self.draft.trim().is_empty();
            let mut add = false;
            ui.enabled(ok, |ui| add = ui.primary_button("Add"));
            if ok && (add || enter) {
                let text = std::mem::take(&mut self.draft);
                let _ = self.call_tool("add", json!({ "text": text }));
            }
        });
        ui.space(12.0);
        let notes = self.data.get().notes.clone();
        if notes.is_empty() {
            ui.muted("No notes yet.");
        }
        let mut delete = None;
        for note in notes.iter().rev() {
            let draw = |ui: &mut Ui| {
                ui.row(|ui| {
                    ui.label(&note.text);
                    if ui.remove_button() {
                        delete = Some(note.id);
                    }
                    ui.tooltip("Delete this note");
                });
            };
            if self.open == Some(note.id) {
                ui.card_selected(draw);
            } else {
                ui.card(draw);
            }
            ui.space(6.0);
        }
        if let Some(id) = delete {
            self.data.update(|d| d.notes.retain(|n| n.id != id));
        }
        ui.text(&format!("{} notes", notes.len()), Text::SMALL | Text::MUTED);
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
