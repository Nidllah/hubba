//! Connections that stay open (`ws.rs`), with a real plugin and a server on this computer.

use std::io::Write as _;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use hubba_core::egui;
use hubba_core::serde_json::{json, Value};
use hubba_core::{Plugin as _, PluginContext};
use hubba_wasm::WasmPlugin;
use tungstenite::{Message, WebSocket};

const TESTKIT: &[u8] = include_bytes!("fixtures/testkit-latest.wasm");

/// A plugin that may reach 127.0.0.1. `window`: as in the window, not as in `hubba mcp`.
fn plugin(name: &str, window: bool) -> (PluginContext, WasmPlugin) {
    let dir = std::env::temp_dir().join(format!("hubba-live-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ctx = PluginContext::new(&dir).with_background_services(window);
    let file = hubba_wasm::folder(&dir).join("testkit.wasm");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, TESTKIT).unwrap();
    let p = WasmPlugin::load(&file, &ctx).unwrap();
    p.allow_host("127.0.0.1", true);
    (ctx, p)
}

type Server = WebSocket<TcpStream>;

/// A server that does `serve` for every connection. Hears when each has ended.
fn server(serve: impl Fn(&mut Server) + Send + Clone + 'static) -> (String, Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    let (ended, wait): (Sender<()>, _) = channel();
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let (serve, ended) = (serve.clone(), ended.clone());
            std::thread::spawn(move || {
                let mut ws = tungstenite::accept(tcp).unwrap();
                serve(&mut ws);
                // Until the plugin's side hangs up.
                while ws.read().is_ok() {}
                let _ = ended.send(());
            });
        }
    });
    (url, wait)
}

fn echo(ws: &mut Server) {
    ws.send(Message::text("welcome")).unwrap();
    while let Ok(m) = ws.read() {
        if m.is_text() && ws.send(m).is_err() {
            break;
        }
    }
}

fn live(p: &mut WasmPlugin, args: Value) -> Value {
    p.call_tool("live", args).unwrap()
}

/// What the plugin has heard, once it is `n` things.
fn heard(p: &mut WasmPlugin, n: usize) -> Vec<String> {
    let mut all = Vec::new();
    let start = Instant::now();
    while all.len() < n {
        assert!(start.elapsed() < Duration::from_secs(20), "only {all:?}");
        let Value::Array(new) = p.call_tool("heard", json!({})).unwrap() else {
            panic!("not a list");
        };
        all.extend(new.iter().map(|t| t.as_str().unwrap().to_owned()));
        std::thread::sleep(Duration::from_millis(2));
    }
    all
}

#[test]
fn talk_both_ways() {
    let (_, mut p) = plugin("talk", false);
    let (url, ended) = server(echo);
    // Said before the connection is there, it goes out when it is.
    assert_eq!(live(&mut p, json!({"url": url, "say": "one"})), true);
    assert_eq!(heard(&mut p, 2), ["welcome", "one"]);
    let long = "å".repeat(100_000);
    assert_eq!(live(&mut p, json!({"say": long})), true);
    assert_eq!(live(&mut p, json!({"say": "two"})), true);
    assert_eq!(heard(&mut p, 2), [long.as_str(), "two"]);
    p.call_tool("hang_up", json!({})).unwrap();
    ended.recv_timeout(Duration::from_secs(10)).unwrap();
}

/// In the window nothing waits: what came is there at the next refresh or frame.
#[test]
fn the_page_is_drawn_again_when_something_comes() {
    let (ctx, mut p) = plugin("window", true);
    let egui_ctx = egui::Context::default();
    ctx.set_window(egui_ctx.clone());
    let (asked, wants) = channel();
    let asked = std::sync::Mutex::new(asked);
    egui_ctx.set_request_repaint_callback(move |_| {
        let _ = asked.lock().unwrap().send(());
    });
    let draw = |p: &mut WasmPlugin| {
        let mut out = egui_ctx.run_ui(egui::RawInput::default(), |ui| p.ui(ui));
        out.textures_delta.clear();
    };
    let (say, says) = channel::<String>();
    let says = std::sync::Arc::new(std::sync::Mutex::new(says));
    let (url, _ended) = server(move |ws| {
        while let Ok(text) = says.lock().unwrap().recv() {
            ws.send(Message::text(text)).unwrap();
        }
    });
    let start = Instant::now();
    live(&mut p, json!({"url": url}));
    assert_eq!(p.call_tool("heard", json!({})).unwrap(), json!([]));
    assert!(start.elapsed() < Duration::from_secs(5), "it didn't wait");
    // Connected, and egui's own wishes for the first frames.
    for _ in 0..5 {
        draw(&mut p);
        std::thread::sleep(Duration::from_millis(60));
    }
    while wants.try_recv().is_ok() {}

    say.send("on".into()).unwrap();
    wants.recv_timeout(Duration::from_secs(10)).unwrap();
    draw(&mut p);
    assert_eq!(heard(&mut p, 1), ["on"]);
    while wants.recv_timeout(Duration::from_millis(200)).is_ok() {}

    // A flood while another page is shown is one wish at most, not one per message.
    draw(&mut p);
    while wants.recv_timeout(Duration::from_millis(200)).is_ok() {}
    for i in 0..500 {
        say.send(i.to_string()).unwrap();
    }
    assert_eq!(heard(&mut p, 500).len(), 500);
    assert!(wants.try_iter().count() <= 2);
}

#[test]
fn only_where_the_user_allowed() {
    let (_, mut p) = plugin("allowed", false);
    let (url, ended) = server(echo);
    let try_it = |p: &mut WasmPlugin, url: &str| {
        live(p, json!({"url": url, "say": "hi"}));
        heard(p, 1).remove(0)
    };
    let elsewhere = url.replace("127.0.0.1", "localhost");
    assert!(try_it(&mut p, &elsewhere).contains("`net` list"));
    for not_ws in [url.replace("ws:", "http:"), "file:///etc/passwd".into()] {
        assert!(try_it(&mut p, &not_ws).contains("only ws://"), "{not_ws}");
    }

    // Taking back the yes closes what is open.
    assert_eq!(try_it(&mut p, &url), "welcome");
    p.allow_host("127.0.0.1", false);
    ended.recv_timeout(Duration::from_secs(10)).unwrap();
    let last = heard(&mut p, 1).pop().unwrap();
    assert!(last.starts_with("closed refused:"), "{last}");
    assert!(try_it(&mut p, &url).starts_with("closed refused:"));

    // Also when another hubba (the window, say) took it back.
    p.allow_host("127.0.0.1", true);
    assert_eq!(try_it(&mut p, &url), "welcome");
    let mut elsewhere =
        hubba_wasm::permissions::Permissions::open(p.file().parent().unwrap().parent().unwrap());
    elsewhere.decide("testkit", "127.0.0.1", false);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(live(&mut p, json!({"say": "psst"})), false);
    ended.recv_timeout(Duration::from_secs(10)).unwrap();
}

#[test]
fn switched_off_is_hung_up() {
    let (_, mut p) = plugin("off", false);
    let (url, ended) = server(echo);
    live(&mut p, json!({"url": url}));
    assert_eq!(heard(&mut p, 1), ["welcome"]);
    p.switched_off();
    ended.recv_timeout(Duration::from_secs(10)).unwrap();
}

/// A server that isn't nice: says no, sends elsewhere, breaks off, says too much.
#[test]
fn servers_that_misbehave() {
    let (_, mut p) = plugin("bad", false);
    let answer = |text: &'static str| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://127.0.0.1:{}/", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for mut tcp in listener.incoming().flatten() {
                let _ = std::io::Read::read(&mut tcp, &mut [0; 2048]);
                let _ = tcp.write_all(text.as_bytes());
            }
        });
        url
    };
    let mut hears = |url: String| {
        live(&mut p, json!({"url": url}));
        heard(&mut p, 1).pop().unwrap()
    };
    let no = hears(answer("HTTP/1.1 403 No\r\nContent-Length: 0\r\n\r\n"));
    assert!(no.contains("answered 403"), "{no}");
    let away = "HTTP/1.1 302 Found\r\nLocation: ws://localhost/\r\nContent-Length: 0\r\n\r\n";
    let away = hears(answer(away));
    assert!(away.contains("answered 302"), "{away}");
    let off = TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = off.local_addr().unwrap();
    drop(off);
    let nobody = hears(format!("ws://{nobody}/"));
    assert!(nobody.contains("127.0.0.1 doesn't answer."), "{nobody}");
    let mute = hears(answer(""));
    assert!(mute.starts_with("closed"), "{mute}");
    let (huge, _) = server(|ws| {
        let _ = ws.send(Message::text("x".repeat(9 << 20)));
    });
    let huge = hears(huge);
    assert!(huge.contains("the connection broke"), "{huge}");
    let (bye, _) = server(|ws| {
        let _ = ws.close(None);
    });
    let bye = hears(bye);
    assert!(bye.contains("the server closed"), "{bye}");
}
