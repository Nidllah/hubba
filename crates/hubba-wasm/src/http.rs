//! Network access for plugin files: HTTP(S) requests to the hosts the plugin named in
//! `info` (`net`) and the user allowed (see `permissions.rs`).
//!
//! A request never blocks the window: it runs on its own thread and the plugin picks the
//! answer up later (`http_poll`), usually in `refresh` or while drawing; hubba redraws
//! when it arrives. Tool calls (in `hubba mcp`, no window) may wait for it (`http_wait`).

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use hubba_core::serde_json::{self, json, Value};
use hubba_core::PluginContext;
use serde::Deserialize;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::login::{Hide, Key};

/// Most requests one plugin may have running at once.
const MAX_RUNNING: usize = 8;
/// Most answers kept that say why a request never started. A plugin that doesn't pick them
/// up loses the newer ones.
const MAX_WAITING: usize = 64;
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
    /// Of the user's login, when it goes to their server (see `login.rs`).
    #[serde(skip)]
    key: Option<Key>,
}

impl Request {
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Its headers, and the user's key if it goes to their server.
    pub fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
        let own = self.headers.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        own.chain(self.key.as_ref().and_then(|k| k.header_for(&self.url)))
    }

    /// Send it to the user's own server (`url`), with their key.
    pub fn log_in(&mut self, url: String, key: Option<Key>) {
        self.url = url;
        if let Some((name, _)) = key.as_ref().and_then(|k| k.header_for(&self.url)) {
            self.headers
                .retain(|k, _| !k.trim().eq_ignore_ascii_case(name));
        }
        self.key = key;
    }

    pub fn first_message(&self) -> Option<&str> {
        self.key.as_ref()?.first_message()
    }

    /// Takes the user's key out of what comes back.
    pub fn hide(&self) -> Hide {
        self.key.as_ref().map_or_default(|k| k.hide().clone())
    }

    /// The same, to open a connection (`ws.rs`). Its address is checked as `http(s)://`.
    pub fn for_connection(mut self) -> Result<Self, Value> {
        if crate::login::split(&self.url).is_none() {
            self.url = crate::ws::as_http(&self.url).ok_or_else(
                || json!({"error": "only ws:// and wss:// addresses can be connected to"}),
            )?;
        }
        match crate::ws::own_header(&self.headers) {
            Some(name) => Err(json!({"error": format!("the header `{name}` is written by hubba")})),
            None => Ok(self),
        }
    }
}

fn get() -> String {
    "GET".into()
}

/// Where a request goes, as far as permissions care.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Host name, lowercase, without port or user info.
    pub host: String,
    /// `http://` to another computer: anyone on the network in between can read and
    /// change it (T-153). Not set for this computer itself.
    pub plain: bool,
}

impl Target {
    /// Of an `http(s)` URL. Parsed the same way the request itself will be, so the
    /// checked host is the one connected to.
    pub fn of(url: &str) -> Option<Self> {
        let uri: ureq::http::Uri = url.parse().ok()?;
        let plain = match uri.scheme_str() {
            Some("http") => true,
            Some("https") => false,
            _ => return None,
        };
        let host = uri.host()?.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() {
            return None;
        }
        let host = host.to_ascii_lowercase();
        let here = host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        Some(Self {
            plain: plain && !here,
            host,
        })
    }
}

/// `location` (from a redirect) as a full URL, seen from `url`.
fn resolve(url: &str, location: &str) -> Option<String> {
    let location = location.split('#').next()?.trim();
    // Not "/login?next=http://…", which is a place on the same server.
    if location
        .split(['/', '?'])
        .next()
        .is_some_and(|start| start.ends_with(':'))
    {
        return Some(location.to_owned());
    }
    let uri: ureq::http::Uri = url.parse().ok()?;
    let scheme = uri.scheme_str()?;
    if let Some(rest) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    let root = format!("{scheme}://{}", uri.authority()?);
    let path = uri.path();
    Some(if location.starts_with('/') {
        format!("{root}{location}")
    } else if location.starts_with('?') {
        format!("{root}{path}{location}")
    } else {
        let folder = path.rfind('/').map_or("", |i| &path[..i]);
        format!("{root}{folder}/{location}")
    })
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
    /// start. `may`: where redirects may lead. Returns its handle.
    pub fn start(
        &mut self,
        ctx: &PluginContext,
        request: Result<Request, Value>,
        may: impl Fn(&Target) -> bool + Send + 'static,
    ) -> i64 {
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
            Err(_) if self.done.len() >= MAX_WAITING => {}
            Err(answer) => {
                self.done.insert(handle, answer);
            }
            Ok(request) => {
                let (tx, rx) = mpsc::channel();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("hubba-plugin-http".into())
                    .spawn(move || {
                        let _ = tx.send(run(request, &may));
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
            None => rx.try_recv().map_err(|e| e == TryRecvError::Disconnected),
            Some(d) => rx
                .recv_timeout(d)
                .map_err(|e| e == RecvTimeoutError::Disconnected),
        };
        let answer = match answer {
            Ok(a) => Some(a),
            Err(gone) => gone.then(|| json!({"error": "request failed"})),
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
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // See `redirect`.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(15)))
            .user_agent("hubba-plugin")
            // Trust the same certificates as the OS (works behind company proxies too).
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .build();
        ureq::Agent::with_parts(config, DefaultConnector::default(), Names::default())
    })
}

/// Most redirects followed for one request.
const MAX_REDIRECTS: usize = 10;

/// Do one request (on its own thread). The answer is `{status, headers, body}` or
/// `{error}`. `may`: whether the plugin may reach a place the answer sends it on to; the
/// first address is already checked.
fn run(mut r: Request, may: &dyn Fn(&Target) -> bool) -> Value {
    let timeout = Duration::from_millis(r.timeout_ms.unwrap_or(30_000).clamp(1, MAX_TIMEOUT_MS));
    let deadline = Instant::now() + timeout;
    let hide = r.hide();
    r.method = r.method.to_ascii_uppercase();
    for _ in 0..=MAX_REDIRECTS {
        let left = deadline.saturating_duration_since(Instant::now());
        let mut res = match send(&r, left.max(Duration::from_millis(1))) {
            Ok(res) => res,
            Err(e) => return json!({"error": hide.from(e)}),
        };
        let status = res.status().as_u16();
        let onward = res
            .headers()
            .get("location")
            .filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308))
            .map(|l| String::from_utf8_lossy(l.as_bytes()).into_owned());
        if let Some(location) = onward {
            // Checked here and not left to ureq: an allowed server must not be able to
            // send the plugin's request (and what it says) somewhere else (T-153).
            match redirect(&mut r, status, &location, may) {
                Ok(()) => continue,
                Err(e) => return json!({"error": hide.from(e)}),
            }
        }
        let headers: BTreeMap<String, String> = res
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    hide.from(String::from_utf8_lossy(v.as_bytes()).into_owned()),
                )
            })
            .collect();
        return match res.body_mut().with_config().limit(MAX_BODY).read_to_vec() {
            Ok(body) => json!({
                "status": status,
                "headers": headers,
                "body": hide.from(String::from_utf8_lossy(&body).into_owned()),
            }),
            Err(e) => json!({"error": format!("reading the answer failed: {e}")}),
        };
    }
    json!({"error": "too many redirects"})
}

/// Turn `r` into the request a redirect asks for, if the plugin may reach that.
fn redirect(
    r: &mut Request,
    status: u16,
    location: &str,
    may: &dyn Fn(&Target) -> bool,
) -> Result<(), String> {
    let from = Target::of(&r.url).map_or_default(|t| t.host);
    let to = resolve(&r.url, location).and_then(|url| Some((Target::of(&url)?, url)));
    let Some((target, url)) = to else {
        return Err(format!(
            "{from} answered with a redirect that isn't an address"
        ));
    };
    // The user's own server may send it on to itself: typing its address was the yes.
    let home = r.key.as_ref().is_some_and(|k| k.is_for(&url));
    if !home && !may(&target) {
        let place = if target.plain {
            format!("http://{} (not encrypted)", target.host)
        } else {
            target.host
        };
        return Err(format!(
            "{from} redirects to {place}, which the user hasn't allowed this plugin to reach"
        ));
    }
    if target.host != from {
        // Keys and passwords were meant for the first host only.
        r.headers.retain(|k, _| {
            ["accept", "accept-language", "content-type"]
                .iter()
                .any(|keep| k.eq_ignore_ascii_case(keep))
        });
    }
    // As browsers do: only 307 and 308 repeat a POST.
    if status == 303 || (matches!(status, 301 | 302) && r.method == "POST") {
        if r.method != "HEAD" {
            r.method = get();
        }
        r.body = None;
        r.headers
            .retain(|k, _| !k.to_ascii_lowercase().starts_with("content-"));
    }
    r.url = url;
    Ok(())
}

fn send(r: &Request, timeout: Duration) -> Result<ureq::http::Response<ureq::Body>, String> {
    let result = match r.method.as_str() {
        "GET" | "DELETE" | "HEAD" => {
            let mut b = match r.method.as_str() {
                "GET" => agent().get(&r.url),
                "DELETE" => agent().delete(&r.url),
                _ => agent().head(&r.url),
            }
            .config()
            .timeout_global(Some(timeout))
            .build();
            for (k, v) in r.headers() {
                b = b.header(k, v);
            }
            match &r.body {
                // Unusual, but some servers want to be told what to delete this way.
                Some(body) if r.method == "DELETE" => b.force_send_body().send(body),
                _ => b.call(),
            }
        }
        "POST" | "PUT" | "PATCH" => {
            let mut b = match r.method.as_str() {
                "POST" => agent().post(&r.url),
                "PUT" => agent().put(&r.url),
                _ => agent().patch(&r.url),
            }
            .config()
            .timeout_global(Some(timeout))
            .build();
            for (k, v) in r.headers() {
                b = b.header(k, v);
            }
            b.send(r.body.as_deref().unwrap_or_default())
        }
        other => return Err(format!("unsupported method {other}")),
    };
    result.map_err(|e| explain(&Target::of(&r.url).map_or_default(|t| t.host), &e))
}

/// Headers hubba writes itself. `Host` most of all: with another name there, a server that
/// carries many sites would answer for one the user never allowed.
const OWN_HEADERS: [&str; 10] = [
    "host",
    "connection",
    "content-length",
    "expect",
    "keep-alive",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "via",
];

/// Parse a plugin's request.
pub fn parse(bytes: &[u8]) -> Result<Request, Value> {
    let r: Request =
        serde_json::from_slice(bytes).map_err(|e| json!({"error": format!("bad request: {e}")}))?;
    for name in r.headers.keys().map(|k| k.trim().to_ascii_lowercase()) {
        if OWN_HEADERS.contains(&name.as_str()) || name.starts_with("proxy-") {
            return Err(json!({"error": format!("the header `{name}` is written by hubba")}));
        }
    }
    Ok(r)
}

/// Is this a name or address a plugin can ask for? Only plain characters, since it is shown
/// in the question to the user, and no number that is an address in disguise ("2130706433"
/// is this computer).
pub fn valid_host(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let last = host.rsplit('.').next().unwrap_or_default();
    (1..=253).contains(&host.len())
        && host.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        })
        && !last.starts_with(|c: char| c.is_ascii_digit())
}

/// Why a request to `host` failed, in words for the user: a plugin shows them as they are.
pub fn explain(host: &str, e: &ureq::Error) -> String {
    use ureq::{Error, Timeout};
    match e {
        Error::HostNotFound => not_found(host),
        Error::ConnectionFailed | Error::Timeout(Timeout::Resolve | Timeout::Connect) => {
            no_answer(host)
        }
        Error::Timeout(_) => format!("{host} took too long to answer"),
        Error::Io(e) => broken(host, e),
        e => format!("no answer from {host} that makes sense: {e}"),
    }
}

pub fn not_found(host: &str) -> String {
    format!("{host} can't be found. Is the address right, and is this computer online?")
}

fn no_answer(host: &str) -> String {
    format!("{host} doesn't answer. Is it switched on, and are the address and port right?")
}

/// The network said no.
pub fn broken(host: &str, e: &std::io::Error) -> String {
    use std::io::ErrorKind as Kind;
    match e.kind() {
        Kind::ConnectionRefused
        | Kind::HostUnreachable
        | Kind::NetworkUnreachable
        | Kind::NetworkDown
        | Kind::TimedOut => no_answer(host),
        // Said by hubba itself (see `stays_outside`), or about the certificate.
        Kind::Other | Kind::InvalidData => e.to_string(),
        _ => format!("the connection to {host} broke: {e}"),
    }
}

/// Names that are meant for the home network.
pub fn home_name(host: &str) -> bool {
    !host.contains('.')
        || [
            ".local",
            ".lan",
            ".home",
            ".internal",
            ".intranet",
            ".localdomain",
            ".localhost",
            ".home.arpa",
            ".fritz.box",
        ]
        .iter()
        .any(|end| host.ends_with(end))
        || host == "fritz.box"
}

/// Is this address on the home network or this computer?
pub fn home_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => home_address(v4.into()),
            None => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
            }
        },
    }
}

/// Looks names up like ureq does, but an internet name can't lead into the home network
/// over `http://`: whoever owns "example.com" decides what address it has, and could point
/// it at the user's router the moment "example.com" is allowed. With `https://` the
/// certificate stops that by itself.
#[derive(Debug, Default)]
struct Names(DefaultResolver);

impl Resolver for Names {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout).map_err(|e| match e {
            ureq::Error::Io(_) => ureq::Error::HostNotFound,
            e => e,
        })?;
        // Through a proxy, it is the proxy that looks the name up.
        if config.proxy().is_none() {
            stays_outside(uri, found.iter().map(std::net::SocketAddr::ip))?;
        }
        Ok(found)
    }
}

pub fn stays_outside(
    uri: &ureq::http::Uri,
    found: impl IntoIterator<Item = IpAddr>,
) -> Result<(), ureq::Error> {
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    let literal = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
    if uri.scheme_str() == Some("http")
        && !literal
        && !home_name(&host)
        && found.into_iter().any(home_address)
    {
        return Err(ureq::Error::Io(std::io::Error::other(format!(
            "{host} leads to a device on the home network: use its address there, or https://"
        ))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{explain, redirect, resolve, stays_outside, valid_host, Request, Target};

    #[test]
    fn a_failed_request_is_explained_in_plain_words() {
        use std::io::{Error as Io, ErrorKind};
        use ureq::Error;
        let says = |e: &Error| explain("nas.local", e);
        for e in [
            Error::Io(Io::from(ErrorKind::ConnectionRefused)),
            Error::Io(Io::from(ErrorKind::HostUnreachable)),
            Error::Timeout(ureq::Timeout::Connect),
            Error::ConnectionFailed,
        ] {
            assert!(says(&e).starts_with("nas.local doesn't answer."), "{e}");
        }
        assert!(says(&Error::HostNotFound).starts_with("nas.local can't be found."));
        let slow = says(&Error::Timeout(ureq::Timeout::Global));
        assert_eq!(slow, "nas.local took too long to answer");
        let uri = "http://example.com/".parse().unwrap();
        let home = stays_outside(&uri, ["192.168.1.1".parse().unwrap()]).unwrap_err();
        assert!(says(&home).starts_with("example.com leads to a device"));
    }

    #[test]
    fn targets() {
        let of = |url: &str| Target::of(url).map(|t| (t.host, t.plain));
        for (url, host, plain) in [
            (
                "https://API.open-meteo.com/v1?x=1",
                "api.open-meteo.com",
                false,
            ),
            (
                "http://homeassistant.local:8123/api/",
                "homeassistant.local",
                true,
            ),
            ("http://192.168.1.10:8123", "192.168.1.10", true),
            ("http://user:pw@good.com/", "good.com", true),
            // Never leaves this computer.
            ("http://[::1]:80/", "::1", false),
            ("http://127.0.0.1:8080/", "127.0.0.1", false),
            ("http://localhost/", "localhost", false),
        ] {
            assert_eq!(of(url), Some((host.to_owned(), plain)), "{url}");
        }
        assert_ne!(
            of("http://good.com\\@evil.com/").map(|t| t.0).as_deref(),
            Some("good.com")
        );
        for bad in ["ftp://x.com", "file:///etc/passwd", "https://", "x.com"] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }

    #[test]
    fn redirect_addresses() {
        let at = |l| resolve("https://a.com:8443/x/y?q=1", l).unwrap();
        assert_eq!(at("https://b.com/z#top"), "https://b.com/z");
        assert_eq!(at("//b.com/z"), "https://b.com/z");
        assert_eq!(at("/z"), "https://a.com:8443/z");
        assert_eq!(at("z"), "https://a.com:8443/x/z");
        assert_eq!(at("?q=2"), "https://a.com:8443/x/y?q=2");
        let login = "/login?next=http://a.com/z";
        assert_eq!(at(login), format!("https://a.com:8443{login}"));
        assert_eq!(resolve("https://a.com", "z").unwrap(), "https://a.com/z");
    }

    #[test]
    fn delete_can_say_what_to_delete() {
        use std::io::{Read as _, Write as _};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/lamps", server.local_addr().unwrap());
        let hear = std::thread::spawn(move || {
            [(); 2].map(|()| {
                let (mut s, _) = server.accept().unwrap();
                let mut heard = String::new();
                let mut buf = [0; 1000];
                // The body may come after the headers.
                while !heard.contains("\r\n\r\n")
                    || (heard.contains("content-length: 8") && !heard.ends_with("[\"hall\"]"))
                {
                    let n = s.read(&mut buf).unwrap();
                    assert!(n > 0, "{heard}");
                    heard += std::str::from_utf8(&buf[..n]).unwrap();
                }
                let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n");
                heard
            })
        });
        for body in [Some("[\"hall\"]"), None] {
            let r = serde_json::json!({"method": "DELETE", "url": url, "body": body});
            let r: Request = serde_json::from_value(r).unwrap();
            let answer = super::send(&r, super::Duration::from_secs(10)).unwrap();
            assert_eq!(answer.status(), 204);
        }
        let [with, without] = hear.join().unwrap();
        assert!(with.starts_with("DELETE /lamps ") && with.ends_with("[\"hall\"]"));
        assert!(without.ends_with("\r\n\r\n"), "{without}");
    }

    #[test]
    fn a_request_whose_thread_died_ends() {
        let mut r = super::Requests::default();
        r.running.insert(1, std::sync::mpsc::channel().1);
        let answer = r.poll(1, None).unwrap();
        assert_eq!(answer["error"], "request failed");
        assert!(r.running.is_empty());
    }

    #[test]
    fn hosts_a_plugin_can_ask_for() {
        for ok in [
            "api.open-meteo.com",
            "homeassistant.local",
            "nas",
            "192.168.1.10",
            "::1",
            "xn--rksmrgs-5wao1o.se",
        ] {
            assert!(valid_host(ok), "{ok}");
        }
        for bad in [
            "",
            "github.com (hubba updates)",
            "a b",
            "https://x.com",
            "x.com:80",
            "x.com/",
            "x.com.",
            "2130706433",
            "127.1",
            "0x7f.1",
            "räksmörgås.se",
            "API.com",
        ] {
            assert!(!valid_host(bad), "{bad}");
        }
    }

    #[test]
    fn an_internet_name_cant_lead_into_the_home_network() {
        let ok = |url: &str, ip: &str| {
            stays_outside(&url.parse().unwrap(), [ip.parse().unwrap()]).is_ok()
        };
        for ip in [
            "192.168.1.1",
            "10.0.0.2",
            "127.0.0.1",
            "169.254.1.1",
            "100.100.1.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(!ok("http://evil.com/", ip), "{ip}");
            assert!(ok("http://homeassistant.local:8123/", ip), "{ip}");
            assert!(ok("https://my-home.duckdns.org/", ip), "{ip}");
        }
        assert!(ok("http://192.168.1.10:8123/", "192.168.1.10"));
        assert!(ok("http://example.com/", "93.184.216.34"));
    }

    #[test]
    fn headers_that_arent_the_plugins() {
        for name in [
            "Host",
            "content-length",
            " Transfer-Encoding",
            "Proxy-Authorization",
        ] {
            let r = format!(r#"{{"url": "https://a.com", "headers": {{"{name}": "x"}}}}"#);
            assert!(super::parse(r.as_bytes()).is_err(), "{name}");
        }
        let r = br#"{"url": "https://a.com", "headers": {"Authorization": "Bearer x"}}"#;
        assert!(super::parse(r).is_ok());
    }

    fn post() -> Request {
        super::parse(
            br#"{"method": "POST", "url": "https://a.com/in", "body": "hi",
                "headers": {"X-Api-Key": "secret", "Accept": "text/plain", "Content-Type": "x"}}"#,
        )
        .unwrap()
    }

    #[test]
    fn redirects_only_go_where_the_plugin_may() {
        // Allowed: a.com and b.com, encrypted only.
        let may = |t: &Target| !t.plain && ["a.com", "b.com"].contains(&t.host.as_str());
        let to = |status, location| {
            let mut r = post();
            redirect(&mut r, status, location, &may).map(|()| r)
        };
        let r = to(307, "/in/").unwrap();
        assert_eq!(
            (r.url.as_str(), r.method.as_str()),
            ("https://a.com/in/", "POST")
        );
        assert_eq!(r.body.as_deref(), Some("hi"));
        assert!(r.headers.contains_key("X-Api-Key"));

        let r = to(302, "/done").unwrap();
        assert_eq!((r.method.as_str(), r.body), ("GET", None));

        // Another allowed host doesn't get the first one's key.
        let r = to(308, "https://b.com/").unwrap();
        assert_eq!(r.body.as_deref(), Some("hi"));
        assert!(!r.headers.contains_key("X-Api-Key") && r.headers.contains_key("Accept"));

        for bad in [
            "https://evil.com/",
            "//evil.com",
            "http://a.com/",
            "ftp://a.com/",
            "https://",
        ] {
            assert!(to(302, bad).is_err(), "{bad}");
        }
    }
}
