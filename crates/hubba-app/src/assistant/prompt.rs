//! What the model is told before the person says anything.
//!
//! A small model does best with short rules and the whole board in front of it. Measured with
//! 36 everyday requests: these rules, a few tools and the task list gave 35 right answers,
//! hubba's full guide and every tool 21 (T-32).

use std::fmt::Write as _;

use serde_json::{json, Value};

use crate::mcp::Server;

const RULES: &str = include_str!("RULES.md");

/// Tokens the model can keep in mind: normally, and with a lot of tasks.
const ROOM: u32 = 16_384;
const MORE_ROOM: u32 = 32_768;

/// The task list may take this many characters before it needs [`MORE_ROOM`], and before
/// tasks are left out of it.
const LIST: usize = 18_000;
const LONGEST_LIST: usize = 45_000;

/// Longest title in the list. The model sees the rest when it opens the task.
const TITLE: usize = 140;

/// The rules, with the boards and tasks as they are now.
pub fn write(server: &mut Server) -> String {
    let boards = ask(server, "tasks_list_boards", json!({}));
    let mut board_lines = String::new();
    let mut open = Vec::new();
    let mut done = Vec::new();
    for board in array(&boards, "boards") {
        let name = text(board, "name");
        let list = ask(server, "tasks_list_tasks", json!({"board": name}));
        let mut tags: Vec<&str> = Vec::new();
        for task in array(&list, "tasks") {
            let own: Vec<&str> = array(task, "tags").filter_map(Value::as_str).collect();
            for tag in &own {
                if *tag != name && !tags.contains(tag) {
                    tags.push(tag);
                }
            }
            let status = text(task, "status");
            let line = format!(
                "{} | {} | {status} | {} | {}\n",
                text(task, "key"),
                one_line(text(task, "title")),
                text(task, "priority"),
                own.join(", "),
            );
            if status == "done" {
                &mut done
            } else {
                &mut open
            }
            .push(line);
        }
        let _ = writeln!(
            board_lines,
            "- {name} (keys {}-n), tags: {}",
            text(board, "key_prefix"),
            tags.join(", ")
        );
    }
    // Finished tasks are the first to go when there isn't room for all.
    let mut tasks = String::new();
    let mut left_out = 0;
    for line in open.iter().chain(&done) {
        if tasks.len() + line.len() > LONGEST_LIST {
            left_out += 1;
        } else {
            tasks.push_str(line);
        }
    }
    if left_out > 0 {
        let _ = writeln!(
            tasks,
            "({left_out} more tasks, mostly finished, are not in this list: use tasks_list_tasks or hubba_search)"
        );
    }
    RULES
        .replace("\r\n", "\n")
        .replace("{boards}", board_lines.trim_end())
        .replace("{tasks}", tasks.trim_end())
}

/// The names of the boards in [`write`]'s rules.
pub fn boards_in(rules: &str) -> Vec<String> {
    let lines = rules.lines().filter_map(|l| l.strip_prefix("- "));
    lines
        .filter_map(|l| Some(l.rsplit_once(" (keys ")?.0.to_owned()))
        .collect()
}

/// The key and title of every task in [`write`]'s list.
pub fn tasks_in(rules: &str) -> Vec<(String, String)> {
    let (_, list) = (rules.split_once("Every task right now")).unwrap_or_default();
    (list.lines().skip(1))
        .filter_map(|line| line.split_once(" | "))
        .filter_map(|(key, rest)| Some((key.to_owned(), rest.rsplitn(4, " | ").nth(3)?.to_owned())))
        .collect()
}

/// How much the model must keep in mind to have this in front of it and still talk.
pub fn room_for(rules: &str) -> u32 {
    if rules.len() > LIST {
        MORE_ROOM
    } else {
        ROOM
    }
}

fn ask(server: &mut Server, tool: &str, args: Value) -> Value {
    server.call_tool(tool, args).unwrap_or_default()
}

fn array<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn one_line(title: &str) -> String {
    let title: String = title.chars().take(TITLE).collect();
    title.replace(['\n', '\r'], " ")
}
