//! A small MCP (Model Context Protocol) server so AI agents can use hubba.
//!
//! Run `hubba mcp`. It speaks JSON-RPC 2.0 over stdin/stdout, one message per line
//! (the MCP "stdio" transport). Every plugin's tools are offered as
//! `<plugin id>_<tool name>`, e.g. `tasks_create_task`, plus the app's own `hubba_search`,
//! `hubba_window` and `hubba_set_close_to_tray`.
//!
//! The server reads and writes the same data files as the window, so you can keep the
//! app open while an agent works: changes show up within a second.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::OnceLock;

use hubba_core::search::Matcher;
use hubba_core::{Plugin, PluginContext};
use serde_json::{json, Value};

const SUPPORTED_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The data folder of this server, for the app's own tools (set by [`serve`]).
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Every tool from every plugin, in MCP's `tools/list` shape.
pub fn tool_list(plugins: &[Box<dyn Plugin>]) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "hubba_search",
            "description": "Fuzzy search across everything in hubba (all plugins). Word order doesn't matter and small typos are fine.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string"},
                "limit": {"type": "integer", "description": "Max results, default 20"}
            }, "required": ["query"]}
        }),
        json!({
            "name": "hubba_window",
            "description": "Show, hide or quit the hubba window. `show` brings it to the front (also from the tray), `hide` puts it in the tray (hubba keeps running, devices and sync keep working), `quit` closes hubba completely. Fails if the window isn't running.",
            "inputSchema": {"type": "object", "properties": {
                "action": {"type": "string", "enum": ["show", "hide", "quit"]}
            }, "required": ["action"]}
        }),
        json!({
            "name": "hubba_set_close_to_tray",
            "description": "Choose what closing the hubba window does: on = keep running in the tray (default), off = quit hubba.",
            "inputSchema": {"type": "object", "properties": {
                "on": {"type": "boolean"}
            }, "required": ["on"]}
        }),
    ];
    for p in plugins {
        for t in p.tools() {
            tools.push(json!({
                "name": format!("{}_{}", p.id(), t.name),
                "description": format!("[{}] {}", p.name(), t.description),
                "inputSchema": t.input_schema,
            }));
        }
    }
    tools
}

fn search(plugins: &[Box<dyn Plugin>], args: &Value) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or("missing `query`")?;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let m = Matcher::new(query);
    let mut hits: Vec<(i32, Value)> = Vec::new();
    for p in plugins {
        for it in p.search_items() {
            if let Some(score) = m.score_item(&it) {
                hits.push((score, json!({"plugin": p.id(), "id": it.id, "title": it.title, "subtitle": it.subtitle})));
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    Ok(json!({"results": hits.into_iter().take(limit).map(|h| h.1).collect::<Vec<_>>()}))
}

fn data_dir() -> Result<&'static PathBuf, String> {
    DATA_DIR.get().ok_or_else(|| "no data folder".to_owned())
}

fn window(args: &Value) -> Result<Value, String> {
    use crate::tray::Request;
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    let r = match action {
        "show" => Request::Show,
        "hide" => Request::Hide,
        "quit" => Request::Quit,
        _ => return Err("`action` must be show, hide or quit".into()),
    };
    if crate::instance::send(data_dir()?, r) {
        Ok(json!({"done": action}))
    } else {
        Err("the hubba window isn't running; the user can start hubba from the app menu".into())
    }
}

fn set_close_to_tray(args: &Value) -> Result<Value, String> {
    let on = args
        .get("on")
        .and_then(Value::as_bool)
        .ok_or("missing `on` (true or false)")?;
    let mut settings: hubba_core::JsonStore<crate::settings::Settings> =
        hubba_core::JsonStore::open(data_dir()?.join("settings.json"));
    settings.update(|s| s.close_to_tray = on);
    Ok(json!({"close_to_tray": on}))
}

fn call_tool(plugins: &mut [Box<dyn Plugin>], name: &str, args: Value) -> Result<Value, String> {
    for p in plugins.iter_mut() {
        p.refresh();
    }
    match name {
        "hubba_search" => return search(plugins, &args),
        "hubba_window" => return window(&args),
        "hubba_set_close_to_tray" => return set_close_to_tray(&args),
        _ => {}
    }
    for p in plugins.iter_mut() {
        if let Some(tool) = name.strip_prefix(p.id()).and_then(|r| r.strip_prefix('_')) {
            if p.tools().iter().any(|t| t.name == tool) {
                let id = p.id();
                return crate::guard::guard(|| p.call_tool(tool, args))
                    .unwrap_or_else(|e| Err(format!("plugin `{id}` crashed: {e}")));
            }
        }
    }
    Err(format!("unknown tool `{name}`"))
}

/// Handle one JSON-RPC message. Returns the response, or `None` for notifications.
/// `plugins` must hold only the enabled plugins.
pub fn handle(plugins: &mut [Box<dyn Plugin>], msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    id.as_ref()?; // notifications (no id) get no answer

    let result: Result<Value, (i64, String)> = match method {
        "initialize" => {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("");
            let version = if SUPPORTED_VERSIONS.contains(&asked) {
                asked
            } else {
                SUPPORTED_VERSIONS[0]
            };
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "hubba", "version": crate::updater::version_label(), "pluginApi": hubba_core::API_VERSION},
                "instructions": "hubba is the user's personal hub app. Use hubba_search to find things across all plugins. Task tools (tasks_*) manage a Jira-style board of coding tasks: To do / In progress / Done. When you work on a task, set it in_progress, add notes about what you did, and mark it done when finished."
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tool_list(plugins)})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            Ok(match call_tool(plugins, name, args) {
                Ok(v) => json!({
                    "content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}],
                    "structuredContent": v,
                    "isError": false
                }),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            })
        }
        "resources/list" => Ok(json!({"resources": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

/// Serve until stdin closes. Plugins switched off in Settings are left out; the settings
/// file is re-read before every message, so switching a plugin off applies right away.
pub fn serve(ctx: &PluginContext) {
    let _ = DATA_DIR.set(ctx.data_dir().to_path_buf());
    let mut settings = crate::settings::open(ctx);
    let mut all = crate::plugins::all(ctx);
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        settings.reload_if_changed();
        let s = settings.get();
        let (mut plugins, off): (Vec<_>, Vec<_>) = std::mem::take(&mut all)
            .into_iter()
            .partition(|p| s.is_enabled(p.id()));
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch
                    .iter()
                    .filter_map(|m| handle(&mut plugins, m))
                    .collect();
                (!r.is_empty()).then_some(Value::Array(r))
            }
            Ok(msg) => handle(&mut plugins, &msg),
            Err(e) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}),
            ),
        };
        all = plugins.into_iter().chain(off).collect();
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_session() {
        let dir = std::env::temp_dir().join(format!("hubba-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut plugins = crate::plugins::all(&PluginContext::new(&dir));
        let call = |plugins: &mut Vec<Box<dyn Plugin>>, method: &str, params: Value| {
            handle(
                plugins,
                &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
            )
            .unwrap()
        };

        let init = call(
            &mut plugins,
            "initialize",
            json!({"protocolVersion": "2025-06-18"}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(handle(
            &mut plugins,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .is_none());

        let list = call(&mut plugins, "tools/list", json!({}));
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"tasks_create_task"));
        assert!(names.contains(&"hubba_search"));

        let r = call(
            &mut plugins,
            "tools/call",
            json!({"name": "tasks_create_task", "arguments": {"title": "Tömma kattlådan"}}),
        );
        assert_eq!(r["result"]["isError"], false);
        let r = call(
            &mut plugins,
            "tools/call",
            json!({"name": "hubba_search", "arguments": {"query": "låda katt"}}),
        );
        assert_eq!(
            r["result"]["structuredContent"]["results"][0]["title"],
            "Tömma kattlådan"
        );
        let r = call(
            &mut plugins,
            "tools/call",
            json!({"name": "nope", "arguments": {}}),
        );
        assert_eq!(r["result"]["isError"], true);
        let r = call(&mut plugins, "bogus/method", json!({}));
        assert_eq!(r["error"]["code"], -32601);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_tools() {
        let dir = std::env::temp_dir().join(format!("hubba-mcp-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = PluginContext::new(&dir);
        let _ = DATA_DIR.set(ctx.data_dir().to_path_buf());
        let mut plugins = crate::plugins::all(&ctx);
        let names: Vec<String> = tool_list(&plugins)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        assert!(names.iter().any(|n| n == "hubba_window"));

        call_tool(
            &mut plugins,
            "hubba_set_close_to_tray",
            json!({"on": false}),
        )
        .unwrap();
        assert!(!crate::settings::open(&ctx).get().close_to_tray);
        // No window is running in a test.
        assert!(call_tool(&mut plugins, "hubba_window", json!({"action": "show"})).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
