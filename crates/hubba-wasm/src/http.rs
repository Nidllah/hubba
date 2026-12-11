//! Network access for plugin files: HTTP(S) requests to the hosts the plugin named in
//! `info` (`net`) and the user allowed (see `permissions.rs`).
//!
//! A request never blocks the window: it runs on its own thread and the plugin picks the
//! answer up later (`http_poll`), usually in `refresh` or while drawing; hubba redraws
//! when it arrives. Tool calls (in `hubba mcp`, no window) may wait for it (`http_wait`).

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::OnceLock;
use std::time::Duration;

use hubba_core::serde_json::{self, json, Value};
use hubba_core::PluginContext;
use serde::Deserialize;

/// Most requests one plugin may have running at once.
const MAX_RUNNING: usize = 8;
/// Largest answer body handed to a plugin.
const MAX_BODY: u64 = 16 << 20;
/// Longest any request may take.
const MAX_TIMEOUT_MS: u64 = 120_000;

/// What the plugin asks for (`http_request`, JSON).
#[derive(Deserialize)]
pub struct Request {
    #[serde(default = "get")]
    method: String,
    url: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

impl Request {
    pub fn url(&self) -> &str {
        &self.url
    }
}

fn get() -> String {
    "GET".into()
}

/// The host name of an `http(s)` URL, lowercase, without port or user info. Parsed the
/// same way the request itself will be, so the checked host is the one connected to.
pub fn host_of(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) {
        return None;
    }
    let host = uri.host()?.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The running and finished requests of one plugin instance.
#[derive(Default)]
pub struct Requests {
    next: i64,
    running: HashMap<i64, Receiver<Value>>,
    done: HashMap<i64, Value>,
}

impl Requests {
    /// Start a request (already checked against the permissions) or record why it can't
    /// start. Returns its handle.
    pub fn start(&mut self, ctx: &PluginContext, request: Result<Request, Value>) -> i64 {
        self.next += 1;
        let handle = self.next;
        let request = match request {
            Ok(r) if self.running.len() >= MAX_RUNNING => {
                let _ = r;
                Err(json!({"error": format!("more than {MAX_RUNNING} requests at once")}))
            }
            other => other,
        };
        match request {
            Err(answer) => {
                self.done.insert(handle, answer);
            }
            Ok(request) => {
                let (tx, rx) = mpsc::channel();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("hubba-plugin-http".into())
                    .spawn(move || {
                        let _ = tx.send(run(&request));
                        ctx.request_repaint();
                    });
                match spawned {
                    Ok(_) => {
                        self.running.insert(handle, rx);
                    }
                    Err(e) => {
                        self.done.insert(handle, json!({"error": e.to_string()}));
                    }
                }
            }
        }
        handle
    }

    /// The answer, if it has arrived (`None` = still running). Each answer is handed out
    /// once; an unknown handle gives an error answer.
    pub fn poll(&mut self, handle: i64, wait: Option<Duration>) -> Option<Value> {
        if let Some(answer) = self.done.remove(&handle) {
            return Some(answer);
        }
        let Some(rx) = self.running.get(&handle) else {
            return Some(json!({"error": "unknown request (already picked up?)"}));
        };
        let answer = match wait {
            None => rx.try_recv().ok(),
            Some(d) => match rx.recv_timeout(d) {
                Ok(a) => Some(a),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(json!({"error": "request failed"})),
            },
        };
        if answer.is_some() {
            self.running.remove(&handle);
        }
        answer
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .user_agent("hubba-plugin")
            // Trust the same certificates as the OS (works behind company proxies too).
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .build()
            .into()
    })
}

/// Do one request (on its own thread). The answer is `{status, headers, body}` or
/// `{error}`.
fn run(r: &Request) -> Value {
    let timeout = Duration::from_millis(r.timeout_ms.unwrap_or(30_000).clamp(1, MAX_TIMEOUT_MS));
    let method = r.method.to_ascii_uppercase();
    let result = match method.as_str() {
        "GET" | "DELETE" | "HEAD" => {
            let mut b = match method.as_str() {
                "GET" => agent().get(&r.url),
                "DELETE" => agent().delete(&r.url),
                _ => agent().head(&r.url),
            }
            .config()
            .timeout_global(Some(timeout))
            .build();
            for (k, v) in &r.headers {
                b = b.header(k, v);
            }
            b.call()
        }
        "POST" | "PUT" | "PATCH" => {
            let mut b = match method.as_str() {
                "POST" => agent().post(&r.url),
                "PUT" => agent().put(&r.url),
                _ => agent().patch(&r.url),
            }
            .config()
            .timeout_global(Some(timeout))
            .build();
            for (k, v) in &r.headers {
                b = b.header(k, v);
            }
            b.send(r.body.as_deref().unwrap_or_default())
        }
        other => return json!({"error": format!("unsupported method {other}")}),
    };
    match result {
        Ok(mut res) => {
            let status = res.status().as_u16();
            let headers: BTreeMap<String, String> = res
                .headers()
                .iter()
                .map(|(k, v)| {
                    (
                        k.as_str().to_owned(),
                        String::from_utf8_lossy(v.as_bytes()).into_owned(),
                    )
                })
                .collect();
            match res.body_mut().with_config().limit(MAX_BODY).read_to_vec() {
                Ok(body) => json!({
                    "status": status,
                    "headers": headers,
                    "body": String::from_utf8_lossy(&body),
                }),
                Err(e) => json!({"error": format!("reading the answer failed: {e}")}),
            }
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Parse a plugin's request.
pub fn parse(bytes: &[u8]) -> Result<Request, Value> {
    serde_json::from_slice(bytes).map_err(|e| json!({"error": format!("bad request: {e}")}))
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn hosts() {
        assert_eq!(
            host_of("https://API.open-meteo.com/v1?x=1").as_deref(),
            Some("api.open-meteo.com")
        );
        assert_eq!(
            host_of("http://homeassistant.local:8123/api/").as_deref(),
            Some("homeassistant.local")
        );
        assert_eq!(
            host_of("http://192.168.1.10:8123").as_deref(),
            Some("192.168.1.10")
        );
        assert_eq!(
            host_of("http://user:pw@good.com/").as_deref(),
            Some("good.com")
        );
        assert_ne!(
            host_of("http://good.com\\@evil.com/").as_deref(),
            Some("good.com")
        );
        assert_eq!(host_of("http://[::1]:80/").as_deref(), Some("::1"));
        for bad in ["ftp://x.com", "file:///etc/passwd", "https://", "x.com"] {
            assert_eq!(host_of(bad), None, "{bad}");
        }
    }
}
