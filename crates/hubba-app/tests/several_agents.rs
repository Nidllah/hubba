//! Several `hubba mcp` processes at once (an AI app starts one each), like the window and an
//! AI: they change the same files and must never undo each other's work (T-204). The same for
//! the files of the user's own plugins (T-207).

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use hubba_core::serde_json::{self, json, Value};

const AGENTS: usize = 3;
const TASKS: usize = 15;

/// Start `hubba mcp`, call each tool in turn, and return the answers.
fn agent(data: &Path, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut hubba = Command::new(env!("CARGO_BIN_EXE_hubba"))
        .arg("mcp")
        .env("HUBBA_DATA_DIR", data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = hubba.stdin.take().unwrap();
    let mut from = BufReader::new(hubba.stdout.take().unwrap()).lines();
    let mut ask = |id: usize, method: &str, params: Value| {
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(to, "{line}").unwrap();
        loop {
            let answer: Value = serde_json::from_str(&from.next().unwrap().unwrap()).unwrap();
            // Not a notice that something changed.
            if answer["id"] == id {
                return answer["result"].clone();
            }
        }
    };
    ask(
        0,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
    );
    let answers = calls
        .iter()
        .enumerate()
        .map(|(n, (tool, args))| {
            let r = ask(
                n + 1,
                "tools/call",
                json!({"name": tool, "arguments": args}),
            );
            assert_eq!(r["isError"], false, "{r}");
            r["structuredContent"].clone()
        })
        .collect();
    drop(to);
    hubba.wait().unwrap();
    answers
}

#[test]
fn several_agents_at_once_lose_no_task() {
    let data = std::env::temp_dir().join(format!("hubba-agents-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    agent(&data, &[("tasks_create_board", json!({"name": "App"}))]);
    let agents: Vec<_> = (0..AGENTS)
        .map(|a| {
            let data = data.clone();
            std::thread::spawn(move || {
                let calls: Vec<_> = (0..TASKS)
                    .map(|n| ("tasks_create_task", json!({"title": format!("{a}-{n}")})))
                    .collect();
                agent(&data, &calls)
            })
        })
        .collect();
    let answers: Vec<Value> = agents.into_iter().flat_map(|a| a.join().unwrap()).collect();
    let keys: BTreeSet<&str> = answers.iter().filter_map(|t| t["key"].as_str()).collect();
    assert_eq!(keys.len(), AGENTS * TASKS, "every task has its own key");
    let saved = std::fs::read(data.join("plugins/tasks/tasks.json")).unwrap();
    let saved: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(saved["tasks"].as_array().unwrap().len(), AGENTS * TASKS);
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn several_agents_at_once_lose_nothing_in_an_own_plugin() {
    let data = std::env::temp_dir().join(format!("hubba-agents-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(data.join("my-plugins")).unwrap();
    let plugin = include_bytes!("../../hubba-wasm/tests/fixtures/testkit-latest.wasm");
    std::fs::write(data.join("my-plugins/testkit.wasm"), plugin).unwrap();
    std::thread::scope(|s| {
        for a in 0..AGENTS {
            let data = &data;
            s.spawn(move || {
                let calls: Vec<_> = (0..TASKS)
                    .map(|n| ("testkit_push", json!({"value": [a, n]})))
                    .collect();
                agent(data, &calls)
            });
        }
    });
    let saved = std::fs::read(data.join("plugins/testkit/data.json")).unwrap();
    let saved: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(saved.as_array().unwrap().len(), AGENTS * TASKS);
    let _ = std::fs::remove_dir_all(&data);
}
