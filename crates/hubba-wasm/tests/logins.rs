//! Logins (`login.rs`), with a real plugin and servers on this computer. The plugin tries to
//! get hold of the user's key, or to have it sent somewhere else.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use hubba_core::serde_json::{json, Value};
use hubba_core::{Plugin as _, PluginContext};
use hubba_wasm::WasmPlugin;
use tungstenite::Message;

const TESTKIT: &[u8] = include_bytes!("fixtures/testkit-latest.wasm");
const KEY: &str = "eyJhbGciOi.secret-of-the-user_123";

fn plugin(name: &str) -> WasmPlugin {
    let dir = std::env::temp_dir().join(format!("hubba-login-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = hubba_wasm::folder(&dir).join("testkit.wasm");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, TESTKIT).unwrap();
    WasmPlugin::load(&file, &PluginContext::new(&dir)).unwrap()
}

/// A server that repeats everything it was asked, in a header and in the answer. `/to/<url>`
/// redirects there. Returns its address and what it heard.
fn parrot() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let all = heard.clone();
    std::thread::spawn(move || {
        for mut tcp in listener.incoming().flatten() {
            let mut buf = [0u8; 8192];
            let n = tcp.read(&mut buf).unwrap_or(0);
            let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
            all.lock().unwrap().push(asked.clone());
            let path = asked.split(' ').nth(1).unwrap_or_default();
            let answer = match path.strip_prefix("/to/") {
                Some(to) => format!("302 Found\r\nLocation: {to}"),
                None => format!("200 OK\r\nX-Heard: {}", asked.replace("\r\n", " | ")),
            };
            let whole = format!(
                "HTTP/1.1 {answer}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{asked}",
                asked.len()
            );
            let _ = tcp.write_all(whole.as_bytes());
        }
    });
    (address, heard)
}

fn fetch(p: &mut WasmPlugin, url: &str) -> Value {
    p.call_tool("fetch", json!({ "url": url })).unwrap()
}

#[test]
fn the_plugin_uses_the_key_and_never_sees_it() {
    let mut p = plugin("http");
    let (server, heard) = parrot();
    let missing = |p: &WasmPlugin| -> Vec<String> {
        p.missing_logins().iter().map(|l| l.key.clone()).collect()
    };
    assert_eq!(missing(&p), ["home", "printer"]);
    let r = fetch(&mut p, "login:home/api");
    assert_eq!(r["permission"], "ask", "{r}");
    assert!(r["error"].as_str().unwrap().contains("log in to Home"));

    p.log_in("home", &server, KEY).unwrap();
    p.log_in("printer", &server, "").unwrap();
    assert!(missing(&p).is_empty());
    assert_eq!(p.login_address("home").as_deref(), Some(server.as_str()));

    // Its own idea of who it is doesn't count, and it can't choose where the key goes.
    let args = json!({
        "url": "login:home/api?x={secret}",
        "headers": {"authorization": "Bearer mine", "X-Name": "{secret}"},
    });
    let r = p.call_tool("fetch", args).unwrap();
    let asked = heard.lock().unwrap().pop().unwrap();
    assert!(asked.contains(&format!("Bearer {KEY}\r\n")), "{asked}");
    assert!(!asked.contains("mine"), "{asked}");
    assert_eq!(asked.matches(KEY).count(), 1, "{asked}");
    assert_eq!(r["status"], 200, "{r}");
    assert!(!r.to_string().contains(KEY), "{r}");
    assert!(r["body"].as_str().unwrap().contains("Bearer •••"), "{r}");
    assert!(r["headers"]["x-heard"].is_string(), "{r}");

    // Only an address: no key goes with it.
    assert_eq!(fetch(&mut p, "login:printer/")["status"], 200);
    assert!(!heard.lock().unwrap().pop().unwrap().contains("Bearer"));

    p.log_out("home");
    assert_eq!(fetch(&mut p, "login:home/api")["permission"], "ask");
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn the_key_goes_to_no_other_server() {
    let mut p = plugin("elsewhere");
    let ((server, heard), (other, others)) = (parrot(), parrot());
    p.log_in("home", &server, KEY).unwrap();

    // The server itself may move the plugin around at home.
    let r = fetch(&mut p, "login:home/to//inside");
    assert_eq!(r["status"], 200, "{r}");
    assert!(heard.lock().unwrap().iter().all(|h| h.contains(KEY)));

    // Another port of the same computer is another server: not without the user's yes…
    let away = format!("login:home/to/{other}/");
    let r = fetch(&mut p, &away);
    assert!(r["error"].as_str().unwrap().contains("redirects"), "{r}");
    assert!(others.lock().unwrap().is_empty());
    // …and with it, still without the key.
    p.allow_host("127.0.0.1", true);
    assert_eq!(fetch(&mut p, &away)["status"], 200);
    assert!(!others.lock().unwrap().pop().unwrap().contains(KEY));

    heard.lock().unwrap().clear();
    // Asked for by its address, the server is a host like any other: no key.
    assert_eq!(fetch(&mut p, &server)["status"], 200);
    assert!(!heard.lock().unwrap().pop().unwrap().contains(KEY));

    let port = other.rsplit(':').next().unwrap();
    for trick in [
        format!("login:home@127.0.0.1:{port}/"),
        format!("login:home:{port}/"),
        "login:other/".into(),
        "login:/".into(),
        "LOGIN:home/".into(),
        " login:home/".into(),
    ] {
        let r = fetch(&mut p, &trick);
        assert!(r["error"].is_string(), "{trick}: {r}");
    }
    assert!(others.lock().unwrap().is_empty() && heard.lock().unwrap().is_empty());
}

#[test]
fn connections_log_in_by_themselves() {
    let mut p = plugin("live");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut ws = tungstenite::accept(tcp).unwrap();
                // Like Home Assistant: the key comes first, or nothing works. Then it repeats
                // whatever it is told, the key included.
                let first = ws.read().unwrap().into_text().unwrap();
                let first: Value = hubba_core::serde_json::from_str(&first).unwrap();
                assert_eq!(first, json!({"type": "auth", "access_token": KEY}));
                ws.send(Message::text(format!("hello {KEY}"))).unwrap();
                while let Ok(m) = ws.read() {
                    let _ = ws.send(m);
                }
            });
        }
    });
    p.log_in("home", &server, KEY).unwrap();
    let live = |p: &mut WasmPlugin, args: Value| p.call_tool("live", args).unwrap();
    let heard = |p: &mut WasmPlugin| p.call_tool("heard", json!({})).unwrap();
    let url = "login:home/api/websocket";
    live(&mut p, json!({ "url": url }));
    assert_eq!(heard(&mut p), json!(["hello •••"]));
    // Not filled in: the plugin can't send the key as something it can read back.
    live(&mut p, json!({"say": "{secret}"}));
    assert_eq!(heard(&mut p), json!(["{secret}"]));

    // Another key. The plugin starts over here, and in the other hubba (the window and
    // `hubba mcp` each run it) the connection made with the old key is over.
    let data = p.file().ancestors().nth(2).unwrap().to_owned();
    let mut other = WasmPlugin::load(p.file(), &PluginContext::new(data)).unwrap();
    let closed = |p: &mut WasmPlugin| heard(p)[0].as_str().unwrap().to_owned();
    live(&mut other, json!({ "url": url }));
    assert_eq!(heard(&mut other), json!(["hello •••"]));
    p.log_in("home", &server, "another-key").unwrap();
    assert_eq!(heard(&mut p), json!([]));
    // (It looks at most once a second, like for a host the user takes back.)
    let a_second = || std::thread::sleep(std::time::Duration::from_millis(1100));
    a_second();
    assert!(closed(&mut other).contains("changed the login"));
    p.log_in("home", &server, KEY).unwrap();
    for p in [&mut p, &mut other] {
        live(p, json!({ "url": url }));
        assert_eq!(heard(p), json!(["hello •••"]));
    }
    p.log_out("home");
    assert_eq!(heard(&mut p), json!([]));
    a_second();
    assert!(closed(&mut other).starts_with("closed ask"));

    // Refreshed (once a second, and before every tool call) it starts over there too.
    p.log_in("home", &server, KEY).unwrap();
    live(&mut other, json!({ "url": url }));
    other.refresh();
    assert_eq!(heard(&mut other), json!([]));
}

/// A plugin that is taken away takes its logins with it: whoever gets its id next has none.
#[test]
fn removed_with_the_plugin() {
    let p = plugin("removed");
    p.log_in("home", "nas:8123", KEY).unwrap();
    let data = p.file().ancestors().nth(2).unwrap().to_owned();
    let file = data.join("my-plugins/logins.json");
    assert!(std::fs::read_to_string(&file).unwrap().contains(KEY));
    hubba_wasm::install::remove("testkit", &data).unwrap();
    // Nowhere: not in an old version either.
    let mut folders = vec![data];
    while let Some(folder) = folders.pop() {
        for f in std::fs::read_dir(folder).unwrap().flatten() {
            if f.path().is_dir() {
                folders.push(f.path());
            } else {
                let text = std::fs::read(f.path()).unwrap();
                let text = String::from_utf8_lossy(&text);
                assert!(!text.contains(KEY), "{}", f.path().display());
            }
        }
    }
}
