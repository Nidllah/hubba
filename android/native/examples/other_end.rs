//! The phone's side of hubba on a Linux computer, to test it against a real hubba or
//! against the app in an emulator:
//!
//! ```text
//! cargo run --example other_end -- DATA_DIR NAME ADAPTER ROUTER [--trust] [--yes] [--again]
//! ```
//!
//! Takes requests as JSON lines (`hubba_devices::phone::Ask`; in `device`, `*` is the
//! first device there is) and prints what changes. It has a computer's task boards too: a
//! line `{"tool": …, "args": {…}}` calls one of the tools an AI has there
//! (`hubba_tasks::TasksPlugin`), and `TASKS` shows all tasks when they change. `--trust`: this network is ours.
//! `{"assistant": true}` lets the paired devices chat with a pretend assistant here: `ASKED`
//! shows what they send it, and a line `{"say": …}` (`hubba_core::chat::Event`) is its answer.
//! `--again`: another connection to it than without. `--yes`: say yes to every pairing code. That is the person's to do anywhere else.

use std::io::BufRead;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use hubba_core::chat::{Ask, Event};
use hubba_core::serde_json::{self, json, Value};
use hubba_core::{Plugin, PluginContext};
use hubba_tasks::TasksPlugin;

use hubba_devices::phone::{take_happened, wait, Phone};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [data, name, adapter, router, flags @ ..] = &args[..] else {
        panic!("DATA_DIR NAME ADAPTER ROUTER [--trust] [--yes] [--again]");
    };
    let has = |f: &str| flags.iter().any(|x| x == f);
    let (trust, yes) = (has("--trust"), has("--yes"));
    let connection = if has("--again") { "second" } else { "first" };
    let arrivals = std::path::Path::new(data).join("arrivals");
    let ctx = PluginContext::new(data).with_background_services(true);
    let phone: &Phone = Box::leak(Box::new(Phone::start(&ctx, arrivals, name).expect("start")));
    phone
        .set_networks(&format!(
            r#"[{{"adapter":"{adapter}","router":"{router}","connection":"{connection}","kind":"wifi"}}]"#
        ))
        .expect("networks");
    let (hub, chat) = (ctx.chats(), Arc::new(Mutex::new((String::new(), 0))));
    let (tool, tools) = mpsc::channel();
    std::thread::spawn(move || boards(&ctx, &tools));
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let ask: Value = serde_json::from_str(&line).unwrap_or_default();
            if ask["tool"].is_string() {
                let _ = tool.send(ask);
                continue;
            }
            if let Some(on) = ask["assistant"].as_bool() {
                let (answers, open) = (hub.clone(), chat.clone());
                hub.host(Some(Arc::new(move |device, number, ask| {
                    println!("ASKED {}", json!(ask));
                    let mut open = open.lock().expect("the open chat");
                    if ask == Ask::Close {
                        answers.say(&open.0, open.1, None);
                    } else {
                        *open = (device.to_owned(), number);
                    }
                })));
                phone.let_use_assistant(on);
                continue;
            }
            if !ask["say"].is_null() {
                let event: Event = serde_json::from_value(ask["say"].clone()).expect("an event");
                let to = chat.lock().expect("the open chat").clone();
                hub.say(&to.0, to.1, Some(event));
                continue;
            }
            let id = part(&phone.state(), r#""devices":[{"id":""#).unwrap_or_default();
            if let Err(e) = phone.command(&line.replace('*', &id)) {
                println!("REFUSED {e}");
            }
        }
    });
    let (mut seen, mut last) = (0, String::new());
    loop {
        seen = wait(seen, Duration::from_secs(60));
        let happened = take_happened();
        if happened != "[]" {
            println!("HAPPENED {happened}");
        }
        let state = phone.state();
        if state != last {
            println!("STATE {state}");
        }
        if trust && state.contains(r#""state":"new""#) {
            if let Some(n) = part(&state, r#""network":{"id":""#) {
                let _ = phone.command(&format!(
                    r#"{{"t":"trust_network","network":"{n}","yes":true}}"#
                ));
            }
        }
        if yes {
            for d in state.split(r#"{"id":""#).skip(1) {
                let id = d.split('"').next().unwrap_or_default();
                let asked = d.contains(r#""pairing":""#)
                    && !d.contains(r#""code":"""#)
                    && d.contains(r#""confirmed":false"#);
                if asked && id.len() == 64 {
                    let _ = phone.command(&format!(r#"{{"t":"accept_pair","device":"{id}"}}"#));
                }
            }
        }
        last = state;
    }
}

/// What hubba's window does with the boards, without drawing them.
fn boards(ctx: &PluginContext, tools: &mpsc::Receiver<Value>) {
    let mut tasks = TasksPlugin::new(ctx);
    let mut last = Value::Null;
    loop {
        tasks.refresh();
        let all: Vec<Value> = (tasks.board().tasks.iter())
            .map(|t| {
                json!({
                    "key": t.key(),
                    "title": t.title,
                    "description": t.description,
                    "status": t.status,
                    "steps_done": t.steps_done(),
                    "notes": t.notes.iter().map(|n| &n.text).collect::<Vec<_>>(),
                })
            })
            .collect();
        let now = json!({"tasks": all, "conflicts": tasks.board().open_conflicts(None).count()});
        if now != last {
            println!("TASKS {now}");
            last = now;
        }
        if let Ok(ask) = tools.recv_timeout(Duration::from_millis(200)) {
            let name = ask["tool"].as_str().unwrap_or_default();
            if let Err(e) = tasks.call_tool(name, ask["args"].clone()) {
                println!("REFUSED {e}");
            }
        }
    }
}

/// The text between `after` and the next quote.
fn part(json: &str, after: &str) -> Option<String> {
    let rest = &json[json.find(after)? + after.len()..];
    Some(rest.split('"').next()?.to_owned())
}
