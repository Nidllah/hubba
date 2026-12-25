//! Runs real plugin files. `fixtures/testkit-api1.wasm` was built for plugin API 1 as
//! released and is never rebuilt: if these tests pass, plugins people made for API 1
//! still work. `fixtures/testkit-latest.wasm` is the same testkit built with today's SDK,
//! for what was added since (how to rebuild it: tests/testkit/Cargo.toml).

use std::path::{Path, PathBuf};
use std::time::Instant;

use hubba_core::serde_json::{self, json, Value};
use hubba_core::{NavStatus, Plugin, PluginContext};
use hubba_wasm::{load_all, WasmPlugin};

const TESTKIT: &[u8] = include_bytes!("fixtures/testkit-api1.wasm");
const TESTKIT_LATEST: &[u8] = include_bytes!("fixtures/testkit-latest.wasm");

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hubba-wasm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(hubba_wasm::folder(&dir)).unwrap();
    dir
}

fn install(dir: &Path, file: &str, bytes: &[u8]) {
    std::fs::write(hubba_wasm::folder(dir).join(file), bytes).unwrap();
}

fn testkit(name: &str) -> (PathBuf, WasmPlugin) {
    testkit_from(name, TESTKIT)
}

fn testkit_from(name: &str, bytes: &[u8]) -> (PathBuf, WasmPlugin) {
    let dir = data_dir(name);
    install(&dir, "testkit.wasm", bytes);
    let (mut plugins, errors) = load_all(&PluginContext::new(&dir), &["tasks", "devices"]);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(plugins.len(), 1);
    (dir, plugins.remove(0))
}

#[test]
fn describes_itself_and_offers_tools() {
    let (_, p) = testkit("info");
    assert_eq!((p.id(), p.name(), p.icon()), ("testkit", "Testkit", "T"));
    assert_eq!(p.description(), "Misbehaves on purpose.");
    assert_eq!(p.agent_guide(), "Only for tests.");
    let tools: Vec<String> = p.tools().into_iter().map(|t| t.name).collect();
    assert!(tools.contains(&"echo".to_owned()), "{tools:?}");
}

#[test]
fn tool_calls_answer_and_errors_dont_break_it() {
    let (_, mut p) = testkit("tools");
    let args = json!({"text": "hej", "n": [1, 2]});
    assert_eq!(p.call_tool("echo", args.clone()), Ok(args));
    assert_eq!(p.call_tool("fail", json!({})), Err("refused".into()));
    assert!(p.crash().is_none());
    let now = p.call_tool("now", json!({})).unwrap().as_i64().unwrap();
    assert!(now > 1_700_000_000_000, "{now}");
}

#[test]
fn a_crash_is_reported_and_it_starts_again() {
    let (_, mut p) = testkit("panic");
    let err = p.call_tool("panic", json!({})).unwrap_err();
    assert!(err.contains("on purpose"), "{err}");
    assert!(p.crash().is_some_and(|c| c.contains("on purpose")));
    assert_eq!(p.nav_status(), NavStatus::Attention);
    assert_eq!(p.call_tool("echo", json!(1)), Ok(json!(1)));
    assert!(p.crash().is_none());
}

#[test]
fn an_endless_loop_is_stopped() {
    let (_, mut p) = testkit("spin");
    p.set_tool_fuel(20_000_000);
    let t = Instant::now();
    let err = p.call_tool("spin", json!({})).unwrap_err();
    assert!(err.contains("took too long"), "{err}");
    eprintln!("endless loop stopped after {:?}", t.elapsed());
    assert_eq!(p.call_tool("echo", json!(2)), Ok(json!(2)));
}

#[test]
fn too_much_memory_is_stopped() {
    let (_, mut p) = testkit("grow");
    let err = p.call_tool("grow", json!({})).unwrap_err();
    assert!(err.contains("too much memory"), "{err}");
    assert_eq!(p.call_tool("echo", json!(3)), Ok(json!(3)));
}

#[test]
fn data_is_saved_in_its_folder_and_survives_a_restart() {
    let (dir, mut p) = testkit("store");
    let value = json!({"lights": ["kitchen", "hall"]});
    p.call_tool("save", json!({"value": value})).unwrap();
    assert!(dir.join("plugins/testkit/data.json").exists());
    drop(p);
    let (mut again, _) = load_all(&PluginContext::new(&dir), &[]);
    assert_eq!(again[0].call_tool("load", json!({})), Ok(value));
}

#[test]
fn sees_changes_made_by_another_process() {
    let (dir, mut window) = testkit("two");
    let (mut mcp, _) = load_all(&PluginContext::new(&dir), &[]);
    window.call_tool("save", json!({"value": 1})).unwrap();
    // The MCP server refreshes before each tool call.
    std::thread::sleep(std::time::Duration::from_millis(20));
    mcp[0].refresh();
    assert_eq!(mcp[0].call_tool("load", json!({})), Ok(json!(1)));
}

/// The window and an AI's hubba both change the plugin's file, many times at once.
#[test]
fn two_that_save_at_once_lose_nothing() {
    const EACH: usize = 60;
    let (dir, mut p) = testkit_from("at-once", TESTKIT_LATEST);
    let start = std::sync::Barrier::new(3);
    std::thread::scope(|s| {
        for who in 0..3 {
            let (dir, start) = (&dir, &start);
            s.spawn(move || {
                let ctx = PluginContext::new(dir).with_background_services(who == 0);
                let (mut plugins, _) = load_all(&ctx, &[]);
                start.wait();
                for n in 0..EACH {
                    let r = plugins[0].call_tool("push", json!({"value": [who, n]}));
                    assert!(r.is_ok(), "{r:?}");
                }
            });
        }
    });
    let all = p.call_tool("load", json!({})).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 3 * EACH);
}

/// A new version of a plugin whose data has another shape.
#[test]
fn data_a_new_version_cant_read_is_put_aside() {
    let (dir, mut p) = testkit_from("new-shape", TESTKIT_LATEST);
    let old = json!({"lights": ["kitchen"]});
    p.call_tool("save", json!({"value": old})).unwrap();
    let add = json!({"value": 1});
    assert_eq!(p.call_tool("save_as_list", add.clone()), Ok(json!([1])));
    assert_eq!(p.call_tool("save_as_list", add), Ok(json!([1, 1])));
    let aside: Vec<Value> = std::fs::read_dir(dir.join("plugins/testkit"))
        .unwrap()
        .flatten()
        .filter(|f| hubba_core::storage::is_set_aside(f.file_name().to_str().unwrap()))
        .map(|f| serde_json::from_str(&std::fs::read_to_string(f.path()).unwrap()).unwrap())
        .collect();
    assert_eq!(aside, std::slice::from_ref(&old));

    // Someone else is saving: the file they are writing isn't moved, and the AI is told.
    p.call_tool("save", json!({"value": old})).unwrap();
    let mut other: hubba_core::JsonStore<Value> =
        hubba_core::JsonStore::open(dir.join("plugins/testkit/data.json"));
    let held = other.hold().unwrap();
    let e = p
        .call_tool("save_as_list", json!({"value": 2}))
        .unwrap_err();
    assert!(e.contains("could not be saved"), "{e}");
    drop(held);
    assert_eq!(p.call_tool("load", json!({})), Ok(old));
}

/// Also a plugin that doesn't notice, or was built before hubba could put a file aside.
#[test]
fn the_file_before_a_new_build_first_saves_is_kept() {
    let (dir, mut p) = testkit("new-build");
    let save = |p: &mut WasmPlugin, n: i32| p.call_tool("save", json!({"value": n})).unwrap();
    let kept = || {
        hubba_core::JsonStore::<Value>::open(dir.join("plugins/testkit/data.json"))
            .versions()
            .iter()
            .map(|c| serde_json::from_slice(&c.read().unwrap()).unwrap())
            .collect::<Vec<Value>>()
    };
    save(&mut p, 1);
    save(&mut p, 2);
    save(&mut p, 3); // too soon after the last copy: 2 isn't kept
    drop(p);
    let (mut again, _) = load_all(&PluginContext::new(&dir), &[]);
    save(&mut again[0], 4); // the same build: nothing special
    drop(again);
    assert_eq!(kept(), [json!(1)]);

    install(&dir, "testkit.wasm", TESTKIT_LATEST);
    let (mut new, _) = load_all(&PluginContext::new(&dir), &[]);
    save(&mut new[0], 5);
    save(&mut new[0], 6);
    drop(new);
    assert_eq!(kept(), [json!(1), json!(4)]);
}

/// Someone else keeps the file to themselves.
#[test]
fn what_cant_be_saved_is_told_or_saved_later() {
    let (dir, mut agent) = testkit_from("busy", TESTKIT_LATEST);
    agent.call_tool("push", json!({"value": 1})).unwrap();
    let file = dir.join("plugins/testkit/data.json");
    let mut other: hubba_core::JsonStore<hubba_core::serde_json::Value> =
        hubba_core::JsonStore::open(&file);
    let held = other.hold().unwrap();
    let ctx = PluginContext::new(&dir).with_background_services(true);
    let (mut window, _) = load_all(&ctx, &[]);
    window[0].refresh();
    std::thread::scope(|s| {
        // An AI hears that it isn't saved, and it isn't done later behind its back.
        s.spawn(|| {
            let e = agent.call_tool("push", json!({"value": 2})).unwrap_err();
            assert!(e.contains("could not be saved"), "{e}");
            agent.refresh();
            assert_eq!(agent.call_tool("load", json!({})), Ok(json!([1])));
        });
        // The window doesn't stand still for long.
        let start = Instant::now();
        window[0].run_action("push 3");
        let took = start.elapsed();
        assert!((1..4).contains(&took.as_secs()), "{took:?}");
    });
    drop(held);
    // What the person did there is saved once it can be.
    window[0].refresh();
    agent.refresh();
    assert_eq!(agent.call_tool("load", json!({})), Ok(json!([1, 3])));
}

#[test]
fn waiting_for_the_network_while_saving_is_stopped() {
    let (_, mut p) = testkit_from("wait-saving", TESTKIT_LATEST);
    let e = p.call_tool("wait_while_saving", json!({})).unwrap_err();
    assert!(e.contains("get the answer first"), "{e}");
    assert_eq!(p.call_tool("push", json!({"value": 1})), Ok(json!(1)));
}

#[test]
fn search_location_and_sidebar() {
    let (_, mut p) = testkit("search");
    let items = p.search_items();
    assert_eq!(items[0].title, "First item");
    assert!(p.search_revision().is_some());
    assert_eq!(p.location(), "");
    p.open_item("one");
    assert_eq!(p.location(), "one");
    assert_eq!(p.nav_status(), NavStatus::Active(1));
    p.go_home();
    assert_eq!(p.location(), "");
    assert_eq!(p.nav_status(), NavStatus::Idle);
}

#[test]
fn actions_in_the_search_bar() {
    // A plugin from before there were actions has none, and doesn't mind being asked.
    let (_, mut old) = testkit("actions-old");
    assert!(old.actions(true).is_empty());
    old.run_action("open");
    assert_eq!(old.crash(), None);

    let dir = data_dir("actions");
    install(&dir, "testkit.wasm", TESTKIT_LATEST);
    let (mut plugins, _) = load_all(&PluginContext::new(&dir), &[]);
    let p = &mut plugins[0];
    assert_eq!(p.actions(false).len(), 1);
    let all = p.actions(true);
    assert_eq!(all[1].title, "Switch it off");
    assert_eq!(all[1].keywords, "lamp");
    p.run_action(&all[0].id);
    assert_eq!(p.location(), "one");
}

#[test]
fn bad_files_and_taken_ids_are_reported_not_loaded() {
    let dir = data_dir("bad");
    install(&dir, "a.wasm", TESTKIT);
    install(&dir, "b.wasm", TESTKIT);
    install(&dir, "broken.wasm", b"not wasm");
    install(&dir, "notes.txt", b"ignored");
    let (plugins, errors) = load_all(&PluginContext::new(&dir), &[]);
    assert_eq!(plugins.len(), 1);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().any(|e| e.error.contains("already uses")));
    assert!(errors
        .iter()
        .any(|e| e.error.contains("not a WebAssembly file")));

    let (plugins, errors) = load_all(&PluginContext::new(&dir), &["testkit"]);
    assert!(plugins.is_empty());
    assert_eq!(errors.len(), 3);
}

#[test]
fn no_folder_no_plugins() {
    let dir = std::env::temp_dir().join(format!("hubba-wasm-none-{}", std::process::id()));
    let (plugins, errors) = load_all(&PluginContext::new(&dir), &[]);
    assert!(plugins.is_empty() && errors.is_empty());
}

/// CI builds `examples/plugins/jot` with the current `hubba-plugin` crate and points
/// `HUBBA_JOT_WASM` at it, so the example in the guide is proven to work.
#[test]
fn fresh_example_plugin() {
    let Ok(file) = std::env::var("HUBBA_JOT_WASM") else {
        eprintln!("HUBBA_JOT_WASM not set: skipped");
        return;
    };
    let dir = data_dir("jot");
    install(&dir, "jot.wasm", &std::fs::read(file).unwrap());
    let (mut plugins, errors) = load_all(&PluginContext::new(&dir), &[]);
    assert!(errors.is_empty(), "{errors:?}");
    let jot = &mut plugins[0];
    jot.call_tool("add", json!({"text": "buy milk"})).unwrap();
    let list = jot.call_tool("list", json!({})).unwrap();
    assert_eq!(list[0]["text"], "buy milk");
    assert_eq!(jot.search_items()[0].title, "buy milk");
}

/// Draw `p`'s page (or settings) once, headless, like the window does.
fn draw(ctx: &hubba_core::egui::Context, p: &mut WasmPlugin, settings: bool) -> usize {
    let mut out = ctx.run_ui(hubba_core::egui::RawInput::default(), |ui| {
        if settings {
            p.settings_ui(ui);
        } else {
            p.ui(ui);
        }
    });
    out.textures_delta.clear();
    out.shapes.len()
}

#[test]
fn draws_its_own_page_and_settings() {
    let (_, mut p) = testkit("page");
    let ctx = hubba_core::egui::Context::default();
    assert!(draw(&ctx, &mut p, false) > 20);
    draw(&ctx, &mut p, false);
    assert_eq!(p.call_tool("frames", json!({})), Ok(json!(2)));
    assert!(p.has_settings());
    assert!(draw(&ctx, &mut p, true) > 0);
    assert!(p.crash().is_none());
}

#[test]
fn a_crash_while_drawing_waits_for_start_again_in_the_window() {
    let dir = data_dir("page-crash");
    install(&dir, "testkit.wasm", TESTKIT);
    let window = PluginContext::new(&dir).with_background_services(true);
    let (mut plugins, _) = load_all(&window, &[]);
    let p = &mut plugins[0];
    let ctx = hubba_core::egui::Context::default();
    p.call_tool("crash_ui", json!({})).unwrap();
    draw(&ctx, p, false);
    assert!(p.crash().is_some_and(|c| c.contains("crash while drawing")));
    // The crash card is drawn instead of the page, without calling the plugin.
    assert!(draw(&ctx, p, false) > 0);
    assert!(p.call_tool("echo", json!(1)).is_err());
    p.restart();
    assert!(p.crash().is_none());
    assert_eq!(p.call_tool("echo", json!(1)), Ok(json!(1)));
    assert_eq!(p.call_tool("frames", json!({})), Ok(json!(0)));
}

/// Clicks into the example's "New note" field, types and presses Enter, like a person.
#[test]
fn fresh_example_plugin_page_takes_typing() {
    use hubba_core::egui::{self, Event, Key, PointerButton, Pos2, RawInput};
    let Ok(file) = std::env::var("HUBBA_JOT_WASM") else {
        eprintln!("HUBBA_JOT_WASM not set: skipped");
        return;
    };
    let dir = data_dir("jot-page");
    install(&dir, "jot.wasm", &std::fs::read(file).unwrap());
    let (mut plugins, _) = load_all(&PluginContext::new(&dir), &[]);
    let jot = &mut plugins[0];
    let ctx = egui::Context::default();
    let screen = Some(egui::Rect::from_min_size(
        Pos2::ZERO,
        egui::vec2(1000.0, 700.0),
    ));
    // The field is the first thing under the heading and the grey line.
    let at = Pos2::new(100.0, 84.0);
    let click = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    let enter = Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    };
    let frames = [
        vec![Event::PointerMoved(at)],
        vec![click(true)],
        vec![click(false)],
        vec![Event::Text("ring mamma".into())],
        vec![enter],
        vec![],
    ];
    for events in frames {
        let input = RawInput {
            screen_rect: screen,
            events,
            ..RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| jot.ui(ui));
        out.textures_delta.clear();
    }
    let list = jot.call_tool("list", json!({})).unwrap();
    assert_eq!(list[0]["text"], "ring mamma", "{list}");
}

/// The page asks about each declared host until the person answers; "Allow" decides.
#[test]
fn the_page_asks_before_the_plugin_may_reach_a_host() {
    use hubba_core::egui::{self, epaint::Shape, Event, PointerButton, RawInput};
    let (_, mut p) = testkit_from("net-page", TESTKIT_LATEST);
    let ctx = egui::Context::default();
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1000.0, 700.0),
    ));
    let frame = |p: &mut WasmPlugin, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: screen,
            events,
            ..RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| p.ui(ui));
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .filter_map(|c| match c.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let texts = frame(&mut p, vec![]);
    assert!(
        texts
            .iter()
            .any(|(t, _)| t.contains("wants to reach 127.0.0.1")),
        "{texts:?}"
    );
    // Settings shows the host as a switch even though the plugin has no settings page.
    assert!(p.has_settings());
    let at = texts.iter().find(|(t, _)| t == "Allow").unwrap().1.center();
    let click = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    for events in [
        vec![Event::PointerMoved(at)],
        vec![click(true)],
        vec![click(false)],
    ] {
        frame(&mut p, events);
    }
    assert_eq!(p.network_decisions().allowed_hosts, ["127.0.0.1"]);
    let texts = frame(&mut p, vec![]);
    assert!(!texts.iter().any(|(t, _)| t.contains("wants to reach")));
}

/// A tiny web server on this computer that answers every request with "hello".
fn serve_hello() -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
            let to = if asked.starts_with("GET /away") {
                format!("http://localhost:{port}/")
            } else {
                "/".to_owned()
            };
            let answer = if asked.starts_with("GET / ") {
                "200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".to_owned()
            } else {
                format!(
                    "302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
            };
            let _ = s.write_all(format!("HTTP/1.1 {answer}").as_bytes());
        }
    });
    port
}

#[test]
fn network_only_to_declared_hosts_the_user_allowed() {
    let (_, mut p) = testkit_from("net", TESTKIT_LATEST);
    let port = serve_hello();
    let url = format!("http://127.0.0.1:{port}/");
    let fetch =
        |p: &mut WasmPlugin, url: &str| p.call_tool("fetch", json!({ "url": url })).unwrap();

    assert_eq!(p.declared_hosts(), ["127.0.0.1"]);
    assert_eq!(p.undecided_hosts(), ["127.0.0.1"]);
    let r = fetch(&mut p, &url);
    assert_eq!(r["permission"], "ask", "{r}");
    assert_eq!(p.asked_hosts(), ["127.0.0.1"]);

    p.allow_host("127.0.0.1", true);
    assert!(p.asked_hosts().is_empty());
    assert!(p.undecided_hosts().is_empty());
    let r = fetch(&mut p, &url);
    assert_eq!(
        (r["status"].as_u64(), r["body"].as_str()),
        (Some(200), Some("hello")),
        "{r}"
    );

    p.allow_host("127.0.0.1", false);
    assert_eq!(fetch(&mut p, &url)["permission"], "refused");

    // An allowed host can't send the request on to one that isn't.
    p.allow_host("127.0.0.1", true);
    let r = fetch(&mut p, &format!("{url}away"));
    let e = r["error"].as_str().unwrap_or_default();
    assert!(e.contains("redirects to localhost"), "{r}");
    let r = fetch(&mut p, &format!("{url}here"));
    assert_eq!(r["body"], "hello", "{r}");

    // A server that is off: the plugin shows this text to the user.
    let off = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = off.local_addr().unwrap();
    drop(off);
    let r = fetch(&mut p, &format!("http://{nobody}/"));
    assert_eq!(
        r["error"],
        "127.0.0.1 doesn't answer. Is it switched on, and are the address and port right?"
    );

    // Not declared: never reachable, whatever the user said.
    let r = fetch(&mut p, &format!("http://localhost:{port}/"));
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("not in this plugin's `net` list"),
        "{r}"
    );
    p.allow_host("localhost", true);
    assert_eq!(p.network_decisions().allowed_hosts, ["127.0.0.1"]);
    assert!(fetch(&mut p, "file:///etc/passwd")["error"].is_string());
}

/// A value a slider can't show stays as it is until the user moves it. (A lamp that is off
/// has brightness 0. If drawing it made that 1, the plugin would switch the lamp.)
#[test]
fn drawing_a_slider_changes_nothing() {
    let (_, mut p) = testkit_from("slider", TESTKIT_LATEST);
    let ctx = hubba_core::egui::Context::default();
    // On the page: a slider from 0 to 1, and one from 0 to 10 in whole steps.
    for level in [0.5, 7.25, -3.0] {
        p.call_tool("level", json!({ "to": level })).unwrap();
        for _ in 0..3 {
            draw(&ctx, &mut p, false);
        }
        assert_eq!(p.call_tool("level", json!({})), Ok(json!(level)));
    }
}
