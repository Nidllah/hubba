//! # Tasks plugin
//!
//! A Jira-style board for coding work: tasks move between **To do**, **In progress**
//! and **Done**, each with a description, priority, tags and a log of notes.
//! Agents can do everything the UI can through the MCP tools in [`TasksPlugin::tools`].
//!
//! Files: `model.rs` (data + rules, no UI), `view.rs` (filter + sort on this computer),
//! `ui.rs` (the board), `settings_ui.rs` (tag colours in Settings), this file (glue).

mod conflict_ui;
mod model;
mod settings_ui;
mod sync;
mod ui;
mod view;

use std::sync::Arc;

use hubba_core::sync::SyncHub;

use hubba_core::plugin::args;
use hubba_core::serde_json::{json, Value};
use hubba_core::{JsonStore, Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};

pub use model::{Board, Conflict, Note, Priority, Sort, Status, Task, Version};
pub use sync::Keep;
pub use view::View;

pub const ID: &str = "tasks";

pub struct TasksPlugin {
    store: JsonStore<Board>,
    view: JsonStore<View>,
    ui: ui::UiState,
    /// Only in the window: keeps the board the same on paired devices.
    sync: Option<SyncState>,
}

struct SyncState {
    hub: Arc<SyncHub>,
    replica: String,
    /// Store generation we last stamped and published.
    done: Option<u64>,
}

impl TasksPlugin {
    pub fn new(ctx: &PluginContext) -> Self {
        let sync = ctx.background_services().then(|| {
            let hub = ctx.sync_hub();
            SyncState {
                replica: hub.replica_id(),
                hub,
                done: None,
            }
        });
        Self {
            store: ctx.store(ID, "tasks.json"),
            view: ctx.store(ID, "view.json"),
            ui: ui::UiState::default(),
            sync,
        }
    }

    pub fn board(&self) -> &Board {
        self.store.get()
    }

    /// Record local changes, merge what other devices sent, and share the result.
    /// Cheap when nothing changed (called about once a second).
    fn sync_tick(&mut self) {
        let Some(s) = &mut self.sync else { return };
        let remotes: Vec<Board> = s
            .hub
            .take_inbox(sync::DOC)
            .into_iter()
            .filter_map(|inc| match hubba_core::serde_json::from_str(&inc.data) {
                Ok(b) => Some(b),
                Err(e) => {
                    eprintln!("hubba: tasks from {} could not be read: {e}", inc.from);
                    None
                }
            })
            .collect();
        if remotes.is_empty() && s.done == Some(self.store.generation()) {
            return;
        }
        let me = sync::Me {
            id: s.replica.clone(),
            name: s.hub.device_name(),
        };
        let work = |b: &mut Board| {
            let mut changed = sync::stamp(b, &me);
            for r in &remotes {
                changed |= sync::merge(b, r.clone());
            }
            changed |= sync::stamp(b, &me);
            changed
        };
        // Try on a copy first so the file is only written when something changed.
        let mut probe = self.store.get().clone();
        if work(&mut probe) {
            self.store.update(work);
            self.ui.external_change = true;
        }
        s.done = Some(self.store.generation());
        match hubba_core::serde_json::to_string(self.store.get()) {
            Ok(json) => s.hub.publish(sync::DOC, json),
            Err(e) => eprintln!("hubba: could not share tasks: {e}"),
        }
    }
}

/// How a task looks to an agent: the stored fields plus its human key ("T-12").
fn task_json(t: &Task) -> Value {
    let mut v = hubba_core::serde_json::to_value(t).unwrap_or_default();
    v["key"] = json!(t.key());
    // Sync bookkeeping is noise for agents.
    if let Some(o) = v.as_object_mut() {
        o.remove("clocks");
        o.remove("uid");
    }
    v
}

fn view_json(v: &View) -> Value {
    let sort: hubba_core::serde_json::Map<String, Value> = Status::ALL
        .iter()
        .map(|s| (s.as_str().to_owned(), json!(v.sort(*s).as_str())))
        .collect();
    json!({ "filter": v.filter, "sort": sort })
}

fn id_arg(a: &Value) -> Result<u64, String> {
    match a.get("id") {
        Some(Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| "`id` must be a positive number".into()),
        Some(Value::String(s)) => model::parse_id(s).ok_or_else(|| format!("bad task id `{s}`")),
        _ => Err("missing `id` (e.g. \"T-12\" or 12)".into()),
    }
}

fn apply_fields(t: &mut Task, a: &Value) -> Result<(), String> {
    if let Some(title) = args::str(a, "title") {
        if title.trim().is_empty() {
            return Err("title can't be empty".into());
        }
        t.title = title.trim().into();
    }
    if let Some(d) = args::str(a, "description") {
        t.description = d.into();
    }
    if let Some(s) = args::str(a, "status") {
        t.status = Status::parse(s).ok_or_else(|| format!("unknown status `{s}`"))?;
    }
    if let Some(p) = args::str(a, "priority") {
        t.priority = Priority::parse(p).ok_or_else(|| format!("unknown priority `{p}`"))?;
    }
    if let Some(tags) = args::string_list(a, "tags") {
        t.tags = tags;
    }
    t.touch();
    Ok(())
}

impl Plugin for TasksPlugin {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Tasks"
    }

    fn description(&self) -> &'static str {
        "Jira-style board for coding tasks: To do, In progress, Done, with notes."
    }

    fn icon(&self) -> &'static str {
        "☑"
    }

    fn badge(&self) -> Option<String> {
        let open = self
            .board()
            .tasks
            .iter()
            .filter(|t| t.status != Status::Done)
            .count();
        Some(open.to_string())
    }

    fn refresh(&mut self) {
        self.view.reload_if_changed();
        if self.store.reload_if_changed() {
            self.ui.external_change = true;
        }
        self.sync_tick();
    }

    fn search_items(&self) -> Vec<SearchItem> {
        self.board()
            .tasks
            .iter()
            .map(|t| SearchItem {
                id: t.id.to_string(),
                title: t.title.clone(),
                subtitle: format!("{} · {}", t.key(), t.status.label()),
                keywords: format!(
                    "{} {} {}",
                    t.tags.join(" "),
                    t.description,
                    t.notes
                        .iter()
                        .map(|n| n.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            })
            .collect()
    }

    fn open_item(&mut self, item_id: &str) {
        if let Ok(id) = item_id.parse() {
            self.ui.selected = Some(id);
        }
    }

    fn tools(&self) -> Vec<ToolSpec> {
        let status = json!({"type": "string", "enum": ["todo", "in_progress", "done"]});
        let priority = json!({"type": "string", "enum": ["low", "medium", "high"]});
        let id =
            json!({"type": ["string", "integer"], "description": "Task id, e.g. \"T-12\" or 12"});
        let tags = json!({"type": "array", "items": {"type": "string"}});
        vec![
            ToolSpec::new(
                "list_tasks",
                "List tasks on the board (without notes). Optionally filter by status, tag(s), or a fuzzy text query.",
                json!({"type": "object", "properties": {
                    "status": status, "tag": {"type": "string"},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Only tasks that have all of these tags"},
                    "query": {"type": "string", "description": "Fuzzy search, word order doesn't matter"}
                }}),
            ),
            ToolSpec::new(
                "get_task",
                "Get one task with its full description and note log.",
                json!({"type": "object", "properties": {"id": id}, "required": ["id"]}),
            ),
            ToolSpec::new(
                "create_task",
                "Create a task. Starts in `todo` unless a status is given.",
                json!({"type": "object", "properties": {
                    "title": {"type": "string"}, "description": {"type": "string"},
                    "status": status, "priority": priority, "tags": tags
                }, "required": ["title"]}),
            ),
            ToolSpec::new(
                "update_task",
                "Change fields of a task. Only the fields you pass are changed. Use this to move a task between columns (status).",
                json!({"type": "object", "properties": {
                    "id": id, "title": {"type": "string"}, "description": {"type": "string"},
                    "status": status, "priority": priority, "tags": tags
                }, "required": ["id"]}),
            ),
            ToolSpec::new(
                "add_note",
                "Append a note to a task's log, e.g. what you did, found, or what's left. Notes are shown with author and time.",
                json!({"type": "object", "properties": {
                    "id": id, "text": {"type": "string"},
                    "author": {"type": "string", "description": "Who is writing, e.g. your agent name. Default: \"agent\""}
                }, "required": ["id", "text"]}),
            ),
            ToolSpec::new(
                "list_conflicts",
                "Tasks that were changed on two devices before they could sync. The newest change is in use; each conflict shows both versions (value, device name, unix time). field \"deleted\" means one device deleted the task while another changed it. Answer with resolve_conflict.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "resolve_conflict",
                "Settle all open conflicts of a task. keep: \"current\" (the version in use; for a delete conflict, keep the task), \"other\" (switch to the other version; for a delete conflict, delete the task), or \"both\" (the other version becomes a new task). To merge the two by hand, call update_task with the merged text first, then resolve with \"current\".",
                json!({"type": "object", "properties": {
                    "id": id,
                    "keep": {"type": "string", "enum": ["current", "other", "both"]}
                }, "required": ["id", "keep"]}),
            ),
            ToolSpec::new(
                "list_tags",
                "Every tag used on the board with how many tasks have it and its colour (custom = picked by the person; otherwise automatic: issue/bug red, feature blue). Also returns the colours you can pick.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "set_tag_color",
                "Change the colour of a tag on the board (synced to paired devices). color: a name from list_tags' `colors`, \"#rrggbb\", or \"auto\" to go back to the automatic colour.",
                json!({"type": "object", "properties": {
                    "tag": {"type": "string"}, "color": {"type": "string"}
                }, "required": ["tag", "color"]}),
            ),
            ToolSpec::new(
                "get_board_view",
                "How the board is shown on this computer: the tag filter (only cards with all these tags are shown) and each column's sort order.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "set_board_view",
                "Change how the board is shown on this computer. filter: tags a card must all have to be shown ([] shows everything). sort: per column (todo, in_progress, done), one of priority (high first), recent (last changed first), oldest (created first), finished (most recently moved into the column first; the default for done). Only what you pass changes.",
                json!({"type": "object", "properties": {
                    "filter": tags,
                    "sort": {"type": "object", "properties": {
                        "todo": {"type": "string"}, "in_progress": {"type": "string"}, "done": {"type": "string"}
                    }}
                }}),
            ),
            ToolSpec::new(
                "copy_for_claude",
                "The text the board's \"Copy for Claude\" buttons put on the clipboard: a ready prompt (Swedish) asking Claude to solve the task(s), with key, title and description, to move them to In progress/Done and to ask for input when unsure. Pass ids for specific tasks, or status for a whole column (shown in the board's order and tag filter). Returns the text; it does not touch the clipboard.",
                json!({"type": "object", "properties": {
                    "ids": {"type": "array", "items": {"type": ["string", "integer"]}, "description": "Task ids, e.g. [\"T-12\", 13]"},
                    "status": status
                }}),
            ),
            ToolSpec::new(
                "delete_task",
                "Delete a task permanently. Prefer setting status to `done` unless asked to delete.",
                json!({"type": "object", "properties": {"id": id}, "required": ["id"]}),
            ),
        ]
    }

    fn call_tool(&mut self, name: &str, a: Value) -> ToolResult {
        self.store.reload_if_changed();
        match name {
            "list_tasks" => {
                let status = match args::str(&a, "status") {
                    Some(s) => {
                        Some(Status::parse(s).ok_or_else(|| format!("unknown status `{s}`"))?)
                    }
                    None => None,
                };
                let tag = args::str(&a, "tag").map(hubba_core::search::normalize);
                let all_tags = args::string_list(&a, "tags").unwrap_or_default();
                let matcher = args::str(&a, "query").map(hubba_core::search::Matcher::new);
                let items = self.search_items();
                let list: Vec<Value> = self
                    .board()
                    .tasks
                    .iter()
                    .zip(items.iter())
                    .filter(|(t, _)| status.is_none_or(|s| t.status == s))
                    .filter(|(t, _)| {
                        tag.as_ref().is_none_or(|g| {
                            t.tags
                                .iter()
                                .any(|x| hubba_core::search::normalize(x) == *g)
                        })
                    })
                    .filter(|(t, _)| t.has_tags(&all_tags))
                    .filter(|(_, it)| {
                        matcher
                            .as_ref()
                            .is_none_or(|m| m.is_empty() || m.score_item(it).is_some())
                    })
                    .map(|(t, _)| {
                        json!({
                            "key": t.key(), "id": t.id, "title": t.title,
                            "status": t.status.as_str(), "priority": t.priority.as_str(),
                            "tags": t.tags, "notes": t.notes.len(), "updated_at": t.updated_at
                        })
                    })
                    .collect();
                Ok(json!({ "tasks": list }))
            }
            "get_task" => {
                let id = id_arg(&a)?;
                self.board()
                    .get(id)
                    .map(task_json)
                    .ok_or_else(|| format!("no task T-{id}"))
            }
            "create_task" => {
                let title = args::required_str(&a, "title")?.to_owned();
                if title.trim().is_empty() {
                    return Err("title can't be empty".into());
                }
                // Check the arguments before anything is saved.
                apply_fields(Board::default().create("probe"), &a)?;
                self.store.update(|b| {
                    let t = b.create(&title);
                    apply_fields(t, &a)?;
                    Ok(task_json(t))
                })
            }
            "update_task" => {
                let id = id_arg(&a)?;
                self.store.update(|b| {
                    let t = b.get_mut(id).ok_or_else(|| format!("no task T-{id}"))?;
                    apply_fields(t, &a)?;
                    Ok(task_json(t))
                })
            }
            "add_note" => {
                let id = id_arg(&a)?;
                let text = args::required_str(&a, "text")?.trim().to_owned();
                let author = args::str(&a, "author").unwrap_or("agent").to_owned();
                self.store.update(|b| {
                    let t = b.get_mut(id).ok_or_else(|| format!("no task T-{id}"))?;
                    t.notes.push(Note {
                        at: hubba_core::time::now_unix(),
                        author,
                        text,
                    });
                    t.touch();
                    Ok(task_json(t))
                })
            }
            "list_conflicts" => {
                let b = self.board();
                let list: Vec<Value> = b
                    .open_conflicts(None)
                    .filter_map(|c| {
                        let t = b.by_uid(&c.task)?;
                        Some(json!({
                            "key": t.key(), "id": t.id, "title": t.title, "field": c.field,
                            "current": c.versions[0], "other": c.versions[1],
                        }))
                    })
                    .collect();
                Ok(json!({ "conflicts": list }))
            }
            "resolve_conflict" => {
                let id = id_arg(&a)?;
                let keep = args::required_str(&a, "keep")?;
                let keep = Keep::parse(keep).ok_or_else(|| {
                    format!("`keep` must be current, other or both, not `{keep}`")
                })?;
                self.store
                    .update(|b| sync::resolve(b, id, keep))
                    .map(|msg| json!({ "result": msg }))
            }
            "list_tags" => {
                let tags: Vec<Value> = self
                    .board()
                    .tags()
                    .into_iter()
                    .map(|t| {
                        json!({
                            "tag": t.name, "tasks": t.count,
                            "color": model::color_name(t.color), "custom": t.custom
                        })
                    })
                    .collect();
                let colors: Vec<&str> = model::TAG_COLORS.iter().map(|(n, _)| *n).collect();
                Ok(json!({ "tags": tags, "colors": colors }))
            }
            "set_tag_color" => {
                let tag = args::required_str(&a, "tag")?.to_owned();
                if model::tag_key(&tag).is_empty() {
                    return Err("`tag` can't be empty".into());
                }
                let color = model::parse_color(args::required_str(&a, "color")?)?;
                let c = self.store.update(|b| {
                    b.set_tag_color(&tag, color);
                    b.tag_color(&tag)
                });
                Ok(json!({ "tag": tag, "color": model::color_name(c), "custom": color.is_some() }))
            }
            "get_board_view" => Ok(view_json(self.view.get())),
            "set_board_view" => {
                let filter = match a.get("filter") {
                    None | Some(Value::Null) => None,
                    Some(_) => Some(
                        args::string_list(&a, "filter").ok_or("`filter` must be a list of tags")?,
                    ),
                };
                let mut sorts = Vec::new();
                if let Some(o) = a.get("sort").and_then(Value::as_object) {
                    for (col, v) in o {
                        let status =
                            Status::parse(col).ok_or_else(|| format!("unknown column `{col}`"))?;
                        let v = v.as_str().unwrap_or_default();
                        let sort = Sort::parse(v).ok_or_else(|| format!("unknown sort `{v}`"))?;
                        sorts.push((status, sort));
                    }
                }
                let v = self.view.update(|v| {
                    if let Some(f) = filter {
                        v.filter = f;
                    }
                    for (s, sort) in sorts {
                        v.set_sort(s, sort);
                    }
                    v.clone()
                });
                Ok(view_json(&v))
            }
            "copy_for_claude" => {
                let board = self.board();
                let tasks: Vec<&Task> = if let Some(ids) = a.get("ids").and_then(Value::as_array) {
                    ids.iter()
                        .map(|v| {
                            let id = id_arg(&json!({ "id": v }))?;
                            board.get(id).ok_or_else(|| format!("no task T-{id}"))
                        })
                        .collect::<Result<_, String>>()?
                } else if let Some(s) = args::str(&a, "status") {
                    let s = Status::parse(s).ok_or_else(|| format!("unknown status `{s}`"))?;
                    let v = self.view.get();
                    board.column(s, v.sort(s), &v.filter)
                } else {
                    return Err("pass `ids` or `status`".into());
                };
                if tasks.is_empty() {
                    return Err("no tasks to copy".into());
                }
                Ok(json!({ "text": model::claude_prompt(&tasks), "tasks": tasks.len() }))
            }
            "delete_task" => {
                let id = id_arg(&a)?;
                self.store
                    .update(|b| b.remove(id))
                    .map(|t| json!({ "deleted": t.key() }))
                    .ok_or_else(|| format!("no task T-{id}"))
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    fn ui(&mut self, ui: &mut hubba_core::egui::Ui) {
        ui::show(self, ui);
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings_title(&self) -> &'static str {
        "Tag colours"
    }

    fn settings_ui(&mut self, ui: &mut hubba_core::egui::Ui) {
        settings_ui::show(self, ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_tools_round_trip() {
        let dir = std::env::temp_dir().join(format!("hubba-tasks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = PluginContext::new(&dir);
        let mut p = TasksPlugin::new(&ctx);

        let t = p
            .call_tool(
                "create_task",
                json!({"title": "Larm för kattlåda", "tags": ["HA"], "priority": "high"}),
            )
            .unwrap();
        assert_eq!(t["key"], "T-1");
        p.call_tool("update_task", json!({"id": "T-1", "status": "in progress"}))
            .unwrap();
        p.call_tool("add_note", json!({"id": 1, "text": "Sensor works"}))
            .unwrap();

        let list = p
            .call_tool("list_tasks", json!({"query": "låda katt"}))
            .unwrap();
        assert_eq!(list["tasks"].as_array().unwrap().len(), 1);
        let list = p
            .call_tool("list_tasks", json!({"status": "done"}))
            .unwrap();
        assert_eq!(list["tasks"].as_array().unwrap().len(), 0);

        // A second instance (like the MCP server next to the open window) sees the same data.
        let p2 = TasksPlugin::new(&ctx);
        let task = p2.board().get(1).unwrap();
        assert_eq!(task.status, Status::InProgress);
        assert_eq!(task.notes[0].author, "agent");

        assert!(p.call_tool("update_task", json!({"id": 99})).is_err());
        // Tags, colours and the board view.
        let tags = p.call_tool("list_tags", json!({})).unwrap();
        assert_eq!(tags["tags"][0]["tag"], "HA");
        assert_eq!(tags["tags"][0]["custom"], false);
        let c = p
            .call_tool("set_tag_color", json!({"tag": "ha", "color": "pink"}))
            .unwrap();
        assert_eq!(c["color"], "pink");
        assert!(p
            .call_tool("set_tag_color", json!({"tag": "ha", "color": "plaid"}))
            .is_err());
        let v = p
            .call_tool(
                "set_board_view",
                json!({"filter": ["HA"], "sort": {"done": "oldest"}}),
            )
            .unwrap();
        assert_eq!(v["sort"]["done"], "oldest");
        assert_eq!(v["sort"]["todo"], "priority");
        let v = p.call_tool("get_board_view", json!({})).unwrap();
        assert_eq!(v["filter"], json!(["HA"]));
        assert!(p
            .call_tool("set_board_view", json!({"sort": {"todo": "random"}}))
            .is_err());
        let list = p
            .call_tool("list_tasks", json!({"tags": ["ha", "nope"]}))
            .unwrap();
        assert_eq!(list["tasks"].as_array().unwrap().len(), 0);

        let c = p
            .call_tool("copy_for_claude", json!({"ids": ["T-1"]}))
            .unwrap();
        assert!(c["text"]
            .as_str()
            .unwrap()
            .starts_with("Lös hubba-tasken T-1"));
        assert!(p
            .call_tool("copy_for_claude", json!({"ids": [99]}))
            .is_err());

        p.call_tool("delete_task", json!({"id": "T-1"})).unwrap();
        assert!(p.board().tasks.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
