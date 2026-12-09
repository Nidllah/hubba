//! The workloads behind hubba's heap test (tests/heap.rs) and instruction-count
//! benchmarks (examples/bench), so both measure exactly the same thing: what an agent and
//! a person typically do with a big board.

use hubba_core::search::{Matcher, SearchIndex};
use hubba_core::serde_json::json;
use hubba_core::{Plugin, PluginContext};
use hubba_tasks::TasksPlugin;

pub const TASKS: u64 = 300;

const WORDS: [&str; 12] = [
    "login",
    "sync",
    "tray",
    "board",
    "drag",
    "theme",
    "clipboard",
    "notes",
    "search",
    "devices",
    "picture",
    "update",
];

/// A tasks plugin in `dir` with nothing on its board.
pub fn plugin(dir: &std::path::Path) -> TasksPlugin {
    TasksPlugin::new(&PluginContext::new(dir))
}

/// Create TASKS tasks (with descriptions, tags and some notes) through the agent tools.
pub fn fill(p: &mut TasksPlugin) {
    for i in 0..TASKS {
        let (a, b) = (WORDS[(i % 12) as usize], WORDS[((i * 7 + 3) % 12) as usize]);
        let priority = ["low", "medium", "high"][(i % 3) as usize];
        let r = p.call_tool(
            "create_task",
            json!({
                "title": format!("Fix {a} {b} number {i}"),
                "description": format!("When {a} meets {b} things go wrong. ").repeat(3),
                "priority": priority,
                "tags": [a, "perf"],
            }),
        );
        assert!(r.is_ok(), "{r:?}");
        if i % 4 == 0 {
            let r = p.call_tool(
                "add_note",
                json!({"id": i + 1, "text": format!("Looked at {a}.")}),
            );
            assert!(r.is_ok(), "{r:?}");
        }
    }
}

/// What the search bar does while someone types "sync login" (one search per keystroke).
pub fn type_search(p: &TasksPlugin) -> usize {
    let query = "sync login";
    let mut hits = 0;
    // Kept between keystrokes, like the window's search bar (T-85).
    let mut index = SearchIndex::default();
    for n in 1..=query.len() {
        index.refresh(p.search_revision(), || p.search_items());
        let m = Matcher::new(&query[..n]);
        hits = index.search(&m).count();
    }
    hits
}

/// An agent reading the board: everything, then filtered by status and by text.
pub fn list(p: &mut TasksPlugin) {
    for args in [
        json!({}),
        json!({"status": "todo"}),
        json!({"query": "clipboard notes"}),
    ] {
        let r = p.call_tool("list_tasks", args);
        assert!(r.is_ok(), "{r:?}");
    }
}

/// A fresh, empty folder under the system's temp folder.
pub fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("hubba-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
