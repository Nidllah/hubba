//! What the assistant may do in hubba, and the care taken around it.
//!
//! It uses the same tools as every other AI ([`crate::mcp::Server`]), but only some of them:
//! a small model picks the right one more often from a short list. Around each call hubba
//! itself, not the model, decides whether to ask the person first ([`question`]) and
//! remembers how to take it back ([`Change`]).

use hubba_core::chat::{self, Question};
use serde_json::{json, Map, Value};

use crate::mcp::Server;

/// The tools the assistant has. Anything else it asks for is refused.
const TOOLS: &[&str] = &[
    "hubba_search",
    "tasks_list_tasks",
    "tasks_get_task",
    "tasks_create_task",
    "tasks_update_task",
    "tasks_add_note",
    "tasks_add_steps",
    "tasks_update_step",
    "tasks_move_task",
    "tasks_archive_task",
    "tasks_archive_done",
    "tasks_delete_task",
    "tasks_create_board",
    "hubba_update_settings",
    "devices_list_devices",
    "devices_send_text",
    "devices_open_link",
    "devices_run_command",
];

/// Those that reach the person's other devices.
pub fn is_for_devices(tool: &str) -> bool {
    tool.starts_with("devices_") && TOOLS.contains(&tool)
}

/// May a chat on another device use this? The tasks, and what that device then does itself
/// ([`super::errand`]). Not how this computer looks.
pub fn is_for_others(tool: &str) -> bool {
    TOOLS.contains(&tool) && tool != "hubba_update_settings"
}

/// Leave only tasks in what a search found: other plugins are this computer's own business.
pub fn only_tasks(found: &str) -> String {
    let mut found: Value = serde_json::from_str(found).unwrap_or_default();
    if let Some(results) = found["results"].as_array_mut() {
        results.retain(|r| r["plugin"] == "tasks");
    }
    found.to_string()
}

/// The settings it may change: how hubba looks. Not what hubba does on the computer.
const LOOKS: &[&str] = &[
    "theme",
    "dark_theme",
    "light_theme",
    "accent",
    "sidebar_width",
    "sidebar_icons",
];

/// More changes than this for one request, and the person is asked first.
pub const MANY: usize = 5;

/// Who wrote it, on notes.
const NAME: &str = "Assistant";

/// Longest answer from a tool the model gets to read.
pub const LONGEST_ANSWER: usize = 12_000;

/// The tools in the shape Ollama wants, for the plugins that are switched on.
pub fn list(server: &mut Server) -> Vec<Value> {
    (server.tool_list().into_iter())
        .filter(|t| TOOLS.iter().any(|n| t["name"] == **n))
        .map(|mut t| {
            fit(&mut t);
            json!({"type": "function", "function": {
                "name": t["name"], "description": t["description"], "parameters": t["inputSchema"],
            }})
        })
        .collect()
}

/// Small changes to a tool, so that a small model does less harm with it.
fn fit(tool: &mut Value) {
    let name = tool["name"].as_str().unwrap_or_default().to_owned();
    let Some(args) = tool["inputSchema"]["properties"].as_object_mut() else {
        return;
    };
    match name.as_str() {
        // "Send the full list" made it lose tags. It says what to add and remove instead.
        "tasks_update_task" => {
            args.remove("tags");
            let tags = |what: &str| {
                json!({"type": "array", "items": {"type": "string"},
                       "description": format!("Tags to {what}, e.g. [\"bug\"]. The task's other tags stay")})
            };
            args.insert("add_tags".into(), tags("add"));
            args.insert("remove_tags".into(), tags("remove"));
            tool["description"] = "[Tasks] Change fields of a task. Only the fields you pass are changed. Move it between columns with `status`. To move it to another board, use tasks_move_task.".into();
        }
        "tasks_add_note" => {
            args.remove("author");
        }
        "hubba_update_settings" => args.retain(|k, _| LOOKS.contains(&k.as_str())),
        _ => {}
    }
}

/// Something the assistant changed, and how to take it back.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// "Created HEMM-5 · Buy milk"
    pub text: String,
    /// The task it is about, so the board can show where it is.
    pub task: Option<String>,
    /// The calls that take it back. Empty: it can't be taken back.
    undo: Vec<(&'static str, Value)>,
}

impl Change {
    /// As the chat shows it.
    pub fn shown(&self) -> chat::Change {
        chat::Change {
            text: self.text.clone(),
            task: self.task.clone(),
            can_undo: !self.undo.is_empty(),
        }
    }

    /// Take it back.
    pub fn undo(&self, server: &mut Server) -> Result<(), String> {
        for (tool, args) in &self.undo {
            if *tool == "tasks_delete_board" && !is_empty_board(server, args) {
                return Err("The board has tasks now, so it stays.".into());
            }
            server.call_tool(tool, args.clone())?;
        }
        Ok(())
    }
}

fn is_empty_board(server: &mut Server, args: &Value) -> bool {
    let boards = (server.call_tool("tasks_list_boards", json!({}))).unwrap_or_default();
    let mut boards = boards["boards"].as_array().into_iter().flatten();
    boards.any(|b| b["name"] == args["name"] && b["tasks"] == 0 && b["archived"] == 0)
}

/// Does this tool change anything on this computer or another?
pub fn changes(tool: &str) -> bool {
    !matches!(
        tool,
        "hubba_search" | "tasks_list_tasks" | "tasks_get_task" | "devices_list_devices"
    )
}

/// Does this tool show what people and AIs have written in the tasks? They may ask there.
pub fn reads_text(tool: &str) -> bool {
    matches!(tool, "hubba_search" | "tasks_get_task")
}

/// What the person must say yes to before this is done, if anything. Decided from the call
/// itself, so that no text on a board can talk the assistant out of asking. An error: what it
/// is about can't be found, so nobody could say yes to it and it must not be done.
///
/// `args` then names exactly what the question shows.
pub fn question(
    server: &mut Server,
    tool: &str,
    args: &mut Value,
) -> Result<Option<Question>, String> {
    let (title, key, yes) = match tool {
        "tasks_delete_task" => {
            let task = task(server, args)?;
            *args = json!({"id": task["key"]});
            let title = "Delete this task?";
            let question = ask(title, &label(&task), "Delete", "Keep it");
            return Ok(Some(Question {
                danger: true,
                ..question
            }));
        }
        "tasks_archive_done" => {
            let mut of = args.clone();
            of["status"] = "done".into();
            let done = server.call_tool("tasks_list_tasks", of)?;
            let count = done["tasks"].as_array().map_or(0, Vec::len);
            let board = done["board"].as_str().unwrap_or_default();
            let about = format!("{count} finished tasks on {board}");
            let question = ask("Archive all of these?", &about, "Archive", "Leave them");
            return Ok((count > MANY).then_some(question));
        }
        "devices_run_command" => ("Run this on", "command", "Run it"),
        "devices_open_link" => ("Open this on", "url", "Open it"),
        "devices_send_text" => ("Send this to", "text", "Send"),
        _ => return Ok(None),
    };
    let (id, name) = device(server, args)?;
    lets(server, tool, &id, &name)?;
    let about = args[key].as_str().unwrap_or_default().to_owned();
    *args = json!({"device": id, key: about});
    let title = format!("{title} {name}?");
    Ok(Some(ask(&title, &about, yes, "Don't")))
}

/// The id and name of the paired device a call is about.
fn device(server: &mut Server, args: &Value) -> Result<(String, String), String> {
    let wanted = args["device"].as_str().unwrap_or_default().trim();
    let list = server.call_tool("devices_list_devices", json!({}))?;
    let all: Vec<(&str, &str)> = (list["devices"].as_array().into_iter().flatten())
        .filter_map(|d| Some((d["id"].as_str()?, d["name"].as_str()?)))
        .collect();
    let part = |name: &str| name.to_lowercase().contains(&wanted.to_lowercase());
    let mut fitting = all.iter().filter(|(id, name)| *id == wanted || part(name));
    match (fitting.next(), fitting.next()) {
        (Some((id, name)), None) => Ok(((*id).to_owned(), (*name).to_owned())),
        _ => Err(format!(
            "`{wanted}` is not one of the paired devices: {}. Only those can be reached, not \
             this computer itself",
            all.iter().map(|d| d.1).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Say it at once when that device doesn't let this one do it. It would refuse anyway, but
/// only after the person was asked, and where the model doesn't see it.
fn lets(server: &mut Server, tool: &str, id: &str, name: &str) -> Result<(), String> {
    let list = server.call_tool("devices_list_devices", json!({}))?;
    let mut all = list["devices"].as_array().into_iter().flatten();
    let Some(device) = all.find(|d| d["id"] == id && d["connected"] == true) else {
        return Ok(()); // hubba says itself that it can't be reached
    };
    let what = match tool {
        "devices_run_command" if device["commands"].as_array().is_none_or(Vec::is_empty) => {
            "run commands"
        }
        "devices_open_link" if device["opens_links"] != true => "open links",
        _ => return Ok(()),
    };
    Err(format!(
        "{name} doesn't let the device this chat is on {what} there. The person can allow it \
         in hubba on {name}, under Devices. Tell them that"
    ))
}

fn ask(title: &str, about: &str, yes: &str, no: &str) -> Question {
    Question {
        title: title.to_owned(),
        about: about.to_owned(),
        yes: yes.to_owned(),
        no: no.to_owned(),
        danger: false,
    }
}

/// Before the change that would make it more than [`MANY`] for one request.
pub fn too_many(calls: usize, done: usize) -> Question {
    let about = match done {
        0 => format!("{calls} changes in one go"),
        _ => format!("{calls} more changes, after the {done} already made"),
    };
    ask("Change this many things?", &about, "Go on", "Stop here")
}

/// Do what the model asked for. Gives back what it may read, and what changed (if anything).
pub fn call(
    server: &mut Server,
    tool: &str,
    args: Value,
) -> (Result<String, String>, Option<Change>) {
    match try_call(server, tool, args) {
        Ok((answer, change)) => {
            let mut text = match answer {
                Value::String(s) => s,
                v => v.to_string(),
            };
            if let Some((end, _)) = text.char_indices().nth(LONGEST_ANSWER) {
                text.truncate(end);
                text.push_str("… (cut: ask for less)");
            }
            (Ok(text), change)
        }
        Err(e) => (Err(e), None),
    }
}

fn try_call(
    server: &mut Server,
    tool: &str,
    args: Value,
) -> Result<(Value, Option<Change>), String> {
    if !TOOLS.contains(&tool) {
        return Err(format!("no tool `{tool}`. You have: {}", TOOLS.join(", ")));
    }
    let Value::Object(mut args) = args else {
        return Err("the arguments must be an object".into());
    };
    // How things are now, to be able to put them back.
    let before = match tool {
        "tasks_update_task" | "tasks_update_step" | "tasks_add_steps" | "tasks_move_task"
        | "tasks_archive_task" | "tasks_delete_task" | "tasks_add_note" => {
            task(server, &Value::Object(args.clone()))?
        }
        "hubba_update_settings" => server.call_tool("hubba_get_settings", json!({}))?,
        "devices_run_command" | "devices_open_link" | "devices_send_text" => {
            json!({"name": device(server, &Value::Object(args.clone()))?.1})
        }
        _ => Value::Null,
    };
    match tool {
        "tasks_update_task" => tags(server, &before, &mut args)?,
        "tasks_add_note" => {
            args.insert("author".into(), NAME.into());
        }
        "hubba_update_settings" => {
            if let Some(other) = args.keys().find(|k| !LOOKS.contains(&k.as_str())) {
                return Err(format!(
                    "you can't change `{other}`: the person does that in Settings"
                ));
            }
        }
        _ => {}
    }
    let args = Value::Object(args);
    let mut answer = server.call_tool(tool, args.clone())?;
    // Meant for an AI that does the work itself, not for one that writes down what was said.
    if let Some(answer) = answer.as_object_mut() {
        answer.remove("reminder");
        answer.remove("board_tags");
    }
    let change = changed(tool, &args, &before, &answer);
    if tool == "hubba_update_settings" {
        // The whole list of settings would only be in the way.
        answer = json!({"changed": args});
    }
    Ok((answer, change))
}

fn task(server: &mut Server, args: &Value) -> Result<Value, String> {
    let mut which = Map::new();
    for key in ["id", "board"] {
        if let Some(v) = args.get(key) {
            which.insert(key.into(), v.clone());
        }
    }
    server.call_tool("tasks_get_task", Value::Object(which))
}

/// Turn `add_tags` and `remove_tags` into the whole list hubba's own tool wants.
fn tags(server: &mut Server, task: &Value, args: &mut Map<String, Value>) -> Result<(), String> {
    if args.contains_key("tags") {
        return Err("use `add_tags` and `remove_tags` instead of `tags`".into());
    }
    let (add, remove) = (args.remove("add_tags"), args.remove("remove_tags"));
    if add.is_none() && remove.is_none() {
        return Ok(());
    }
    let (add, remove) = (words(add.as_ref()), words(remove.as_ref()));
    let boards = server.call_tool("tasks_list_boards", json!({}))?;
    let is_board = |t: &str| {
        let mut boards = boards["boards"].as_array().into_iter().flatten();
        boards.any(|b| b["name"].as_str().is_some_and(|n| same(n, t)))
    };
    let mut all = words(task.get("tags"));
    if let Some(board) = add.iter().find(|t| is_board(t) && !has(&all, t)) {
        return Err(format!(
            "\"{board}\" is a board, not a tag: use tasks_move_task to move the task there"
        ));
    }
    all.retain(|t| is_board(t) || !has(&remove, t));
    for tag in add {
        if !has(&all, &tag) {
            all.push(tag);
        }
    }
    args.insert("tags".into(), json!(all));
    Ok(())
}

/// A list of texts, also when the model sent one text instead of a list.
fn words(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.trim().to_owned()],
        Some(Value::Array(a)) => (a.iter().filter_map(Value::as_str))
            .map(|s| s.trim().to_owned())
            .collect(),
        _ => Vec::new(),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn has(tags: &[String], tag: &str) -> bool {
    tags.iter().any(|t| same(t, tag))
}

/// "HEMM-5 · Buy milk"
fn label(task: &Value) -> String {
    format!(
        "{} · {}",
        task["key"].as_str().unwrap_or_default(),
        task["title"].as_str().unwrap_or_default()
    )
}

/// The card for what a call did, and how to take it back.
fn changed(tool: &str, args: &Value, before: &Value, after: &Value) -> Option<Change> {
    let key = |v: &Value| v["key"].as_str().map(str::to_owned);
    let about = |text: String, task: Option<String>, undo| Some(Change { text, task, undo });
    let id = json!({"id": before["key"]});
    match tool {
        "tasks_create_task" => about(
            format!("Created {}", label(after)),
            key(after),
            vec![("tasks_delete_task", json!({"id": after["key"]}))],
        ),
        "tasks_update_task" => updated(before, after),
        "tasks_add_note" => about(
            format!("Added a note to {}", label(before)),
            key(before),
            vec![],
        ),
        "tasks_add_steps" => {
            let old = before["steps"].as_array().map_or(0, Vec::len);
            let new = after["steps"].as_array().map_or(0, Vec::len);
            // From the last one, so the numbers of the others stay right.
            let undo = (old + 1..=new).rev();
            let undo = undo.map(|n| ("tasks_remove_step", json!({"id": before["key"], "step": n})));
            let steps = if new - old.min(new) == 1 {
                "step"
            } else {
                "steps"
            };
            about(
                format!(
                    "Added {} {steps} to {}",
                    new.saturating_sub(old),
                    label(before)
                ),
                key(before),
                undo.collect(),
            )
        }
        "tasks_update_step" => {
            let old = before["steps"].as_array()?.iter();
            let mut pairs = old.zip(after["steps"].as_array()?);
            let (was, is) = pairs.find(|(a, b)| a != b)?;
            let what = match (was["done"] == true, is["done"] == true) {
                (false, true) => "Ticked",
                (true, false) => "Unticked",
                _ => "Changed",
            };
            let undo = json!({
                "id": before["key"], "step": is["step"], "done": was["done"], "text": was["text"],
            });
            about(
                format!(
                    "{what} \"{}\" in {}",
                    is["text"].as_str().unwrap_or_default(),
                    label(before)
                ),
                key(before),
                vec![("tasks_update_step", undo)],
            )
        }
        "tasks_move_task" => {
            let home = args["to_board"].as_str().unwrap_or_default();
            if before["key"] == after["key"] {
                return None;
            }
            let from = board_left(before, after)?;
            about(
                format!("Moved {} to {home}", label(before)),
                key(after),
                vec![(
                    "tasks_move_task",
                    json!({"id": after["key"], "to_board": from}),
                )],
            )
        }
        "tasks_archive_task" => (after["changed"] == true).then(|| Change {
            text: format!("Archived {}", label(before)),
            task: key(before),
            undo: vec![("tasks_unarchive_task", id)],
        }),
        "tasks_archive_done" => {
            let keys = after["archived"].as_array().filter(|k| !k.is_empty())?;
            let undo = keys
                .iter()
                .map(|k| ("tasks_unarchive_task", json!({"id": k})));
            let tasks = if keys.len() == 1 { "task" } else { "tasks" };
            about(
                format!("Archived {} finished {tasks}", keys.len()),
                None,
                undo.collect(),
            )
        }
        "tasks_delete_task" => about(
            format!("Deleted {}", label(before)),
            None,
            vec![("tasks_restore_task", id)],
        ),
        "tasks_create_board" => about(
            format!(
                "Created the board {}",
                after["board"].as_str().unwrap_or_default()
            ),
            None,
            vec![("tasks_delete_board", json!({"name": after["board"]}))],
        ),
        "hubba_update_settings" => {
            let mut old = Map::new();
            for setting in LOOKS.iter().filter(|s| before[**s] != after[**s]) {
                old.insert((*setting).to_owned(), before[*setting].clone());
            }
            if old.is_empty() {
                return None;
            }
            about(
                "Changed how hubba looks".into(),
                None,
                vec![("hubba_update_settings", Value::Object(old))],
            )
        }
        "devices_send_text" => about(
            format!(
                "Sent text to {}",
                before["name"].as_str().unwrap_or_default()
            ),
            None,
            vec![],
        ),
        "devices_open_link" | "devices_run_command" => about(
            format!("Sent to {}", before["name"].as_str().unwrap_or_default()),
            None,
            vec![],
        ),
        _ => None,
    }
}

/// The board a moved task was on: the one tag it lost.
fn board_left(before: &Value, after: &Value) -> Option<String> {
    let now = words(after.get("tags"));
    words(before.get("tags"))
        .into_iter()
        .find(|t| !has(&now, t))
}

fn updated(before: &Value, after: &Value) -> Option<Change> {
    const FIELDS: [&str; 5] = ["title", "description", "status", "priority", "tags"];
    let changed: Vec<&str> = (FIELDS.into_iter())
        .filter(|f| before[*f] != after[*f])
        .collect();
    let mut undo = json!({"id": before["key"]});
    for field in &changed {
        undo[*field] = before[*field].clone();
    }
    let text = match changed[..] {
        [] => return None,
        ["status"] => {
            let column = match after["status"].as_str() {
                Some("done") => "Done",
                Some("in_progress") => "In progress",
                _ => "To do",
            };
            format!("Moved {} to {column}", label(after))
        }
        ["priority"] => format!(
            "Set {} to {} priority",
            label(after),
            after["priority"].as_str().unwrap_or_default()
        ),
        ["title"] => format!("Renamed {}", label(after)),
        ["tags"] => format!("Changed the tags of {}", label(after)),
        _ => format!("Changed {}", label(after)),
    };
    Some(Change {
        text,
        task: after["key"].as_str().map(str::to_owned),
        undo: vec![("tasks_update_task", undo)],
    })
}
