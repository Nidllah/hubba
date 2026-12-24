//! Connections that stay open (WebSocket), so a plugin hears what happens the moment it
//! happens instead of asking once a second: a lamp someone switched, a message that came.
//!
//! The same rules as for a request (`http.rs`): only to hosts the plugin declared and the
//! user allowed, never blocking the window. A yes that is taken back closes the connection.
//! Messages wait here until the plugin picks them up; when too many do, nothing more is read
//! and the other side has to wait.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use hubba_core::serde_json::{json, Value};
use hubba_core::PluginContext;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;
use tungstenite::client::ClientRequestBuilder;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{HandshakeError, Message, WebSocket};

use crate::http::Request;
use crate::login::Hide;
use crate::runtime::Place;

/// Most connections one plugin may have open at once.
const MAX_OPEN: usize = 4;
/// Most connections remembered that never opened or have closed.
const MAX_CLOSED: usize = 64;
/// Largest message in either direction.
pub const MESSAGE: usize = 8 << 20;
/// Messages that wait for the plugin, or to be sent: over this, no more are taken.
const WAITING: usize = 8 << 20;
const WAITING_MESSAGES: usize = 4096;
/// Connecting, and getting one message out.
const PATIENCE: Duration = Duration::from_secs(15);
/// After this long without a word the other side is asked if it is still there.
const QUIET: Duration = Duration::from_secs(60);
/// A page is redrawn for new messages at most this often.
const REDRAW: Duration = Duration::from_millis(50);
/// How often to look whether the user still allows it.
const RECHECK: Duration = Duration::from_secs(1);

/// The `ws(s)://` address of a request as `http(s)://`, which the permissions are about.
pub fn as_http(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    match scheme.to_ascii_lowercase().as_str() {
        "ws" => Some(format!("http://{rest}")),
        "wss" => Some(format!("https://{rest}")),
        _ => None,
    }
}

/// What a connection has for the plugin.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    Message(String),
    Nothing,
    Connecting,
    /// See [`Sockets::why_closed`].
    Closed,
}

/// The connections of one plugin instance.
#[derive(Default)]
pub struct Sockets {
    next: i64,
    open: HashMap<i64, Socket>,
    closed: HashMap<i64, Value>,
    /// The plugin's page was drawn since the last message, so it is worth drawing again.
    drawn: Arc<AtomicBool>,
}

struct Socket {
    place: Place,
    /// When the permission was last looked at.
    checked: Instant,
    line: Arc<Line>,
    /// Dropped to close the connection.
    out: Sender<String>,
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.line.state().gone = true;
        self.line.changed.notify_all();
    }
}

/// What the plugin's side and the connection's threads share.
struct Line {
    state: Mutex<State>,
    changed: Condvar,
    ctx: PluginContext,
    drawn: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    connected: bool,
    came: VecDeque<String>,
    came_bytes: usize,
    /// Handed over by the plugin and not sent yet.
    going: usize,
    going_bytes: usize,
    /// Why it ended.
    closed: Option<Value>,
    /// The plugin doesn't want it any more.
    gone: bool,
}

impl State {
    fn poll(&mut self) -> Poll {
        if let Some(text) = self.came.pop_front() {
            self.came_bytes -= text.len();
            return Poll::Message(text);
        }
        match (&self.closed, self.connected) {
            (Some(_), _) => Poll::Closed,
            (None, true) => Poll::Nothing,
            (None, false) => Poll::Connecting,
        }
    }
}

impl Line {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tell the plugin's side that something is new. (Reading waits meanwhile, which is
    /// what keeps a flood of messages from redrawing the window all the time.)
    fn tell(&self, last: &mut Instant) {
        self.changed.notify_all();
        if self.drawn.swap(false, Ordering::AcqRel) {
            std::thread::sleep(REDRAW.saturating_sub(last.elapsed()));
            *last = Instant::now();
            self.ctx.request_repaint();
        }
    }

    /// Put a message where the plugin finds it, once there is room. `false`: nobody wants it.
    fn deliver(&self, text: String) -> bool {
        let mut state = self
            .changed
            .wait_while(self.state(), |s| {
                !s.gone && (s.came_bytes >= WAITING || s.came.len() >= WAITING_MESSAGES)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.gone {
            return false;
        }
        state.came_bytes += text.len();
        state.came.push_back(text);
        true
    }
}

impl Sockets {
    /// Open a connection (already checked against the permissions) or record why it can't
    /// be opened. Returns its handle.
    pub fn open(&mut self, ctx: &PluginContext, request: Result<(Request, Place), Value>) -> i64 {
        self.next += 1;
        let handle = self.next;
        let opened = request.and_then(|(request, place)| {
            if self.open.len() >= MAX_OPEN {
                return Err(json!({"error": format!("more than {MAX_OPEN} connections at once")}));
            }
            let line = Arc::new(Line {
                state: Mutex::default(),
                changed: Condvar::new(),
                ctx: ctx.clone(),
                drawn: self.drawn.clone(),
            });
            let (out, going) = mpsc::channel();
            let theirs = line.clone();
            std::thread::Builder::new()
                .name("hubba-plugin-ws".into())
                .spawn(move || run(&request, &theirs, going))
                .map_err(|e| json!({"error": e.to_string()}))?;
            Ok(Socket {
                place,
                checked: Instant::now(),
                line,
                out,
            })
        });
        match opened {
            Ok(socket) => {
                self.open.insert(handle, socket);
            }
            Err(why) => self.end(handle, why),
        }
        handle
    }

    /// The page is about to be drawn: from now on a message is a reason to draw it again.
    pub fn drawing(&self) {
        self.drawn.store(true, Ordering::Release);
    }

    /// Where `handle` leads, if it is time to check that the user still allows it.
    pub fn due_for_check(&mut self, handle: i64) -> Option<Place> {
        let socket = self.open.get_mut(&handle)?;
        if socket.checked.elapsed() < RECHECK {
            return None;
        }
        socket.checked = Instant::now();
        Some(socket.place.clone())
    }

    /// Every open connection and where it leads.
    pub fn places(&self) -> Vec<(i64, Place)> {
        self.open
            .iter()
            .map(|(h, s)| (*h, s.place.clone()))
            .collect()
    }

    /// Close `handle` because of `why`.
    pub fn end(&mut self, handle: i64, why: Value) {
        self.open.remove(&handle);
        if self.closed.len() < MAX_CLOSED {
            self.closed.insert(handle, why);
        }
    }

    /// The plugin is done with it.
    pub fn close(&mut self, handle: i64) {
        self.open.remove(&handle);
        self.closed.remove(&handle);
    }

    /// Send `text` (also while still connecting: it goes out then). `false`: the connection
    /// is closed, or doesn't get rid of what it already has.
    pub fn send(&mut self, handle: i64, text: String) -> bool {
        let Some(socket) = self.open.get(&handle) else {
            return false;
        };
        let mut state = socket.line.state();
        if state.closed.is_some()
            || state.going >= WAITING_MESSAGES
            || state.going_bytes + text.len() > WAITING
        {
            return false;
        }
        let len = text.len();
        let sent = socket.out.send(text).is_ok();
        if sent {
            state.going += 1;
            state.going_bytes += len;
        }
        sent
    }

    /// The next message. `wait`: how long to wait for one.
    pub fn poll(&mut self, handle: i64, wait: Option<Duration>) -> Poll {
        let Some(socket) = self.open.get(&handle) else {
            return Poll::Closed;
        };
        let line = socket.line.clone();
        let mut state = line.state();
        if let Some(wait) = wait {
            state = line
                .changed
                .wait_timeout_while(state, wait, |s| s.came.is_empty() && s.closed.is_none())
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let answer = state.poll();
        if answer == Poll::Closed {
            let why = state.closed.clone().unwrap_or_default();
            drop(state);
            self.end(handle, why);
        } else {
            drop(state);
            // There may be room again.
            line.changed.notify_all();
        }
        answer
    }

    /// Why `handle` is closed (told once), or `None` if it isn't.
    pub fn why_closed(&mut self, handle: i64) -> Option<Value> {
        if self.open.contains_key(&handle) {
            return None;
        }
        let unknown = || json!({"error": "unknown connection (already closed?)"});
        Some(self.closed.remove(&handle).unwrap_or_else(unknown))
    }
}

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

type Connection = WebSocket<Box<dyn Stream>>;

/// Connect and listen until it ends (on its own thread).
fn run(request: &Request, line: &Arc<Line>, going: Receiver<String>) {
    let mut told = Instant::now();
    let hide = request.hide();
    let connected = connect(request, tls()).and_then(|(mut connection, tcp)| {
        // The login, before anything of the plugin's.
        if let Some(first) = request.first_message() {
            connection
                .send(Message::text(first))
                .map_err(|e| describe(&e))?;
        }
        Ok((connection, tcp))
    });
    let why = match connected {
        Err(e) => e,
        Ok((connection, tcp)) => {
            line.state().connected = true;
            line.tell(&mut told);
            let connection = Arc::new(Mutex::new(connection));
            let (theirs, their_line) = (connection.clone(), line.clone());
            let writer = tcp.try_clone().and_then(|tcp| {
                std::thread::Builder::new()
                    .name("hubba-plugin-ws-out".into())
                    .spawn(move || send(&theirs, &tcp, &their_line, &going))
            });
            let why = match writer {
                Ok(_) => listen(&connection, &tcp, line, &hide, &mut told),
                Err(e) => e.to_string(),
            };
            let _ = tcp.shutdown(Shutdown::Both);
            why
        }
    };
    line.state().closed = Some(json!({ "error": hide.from(why) }));
    line.tell(&mut told);
}

fn lock(connection: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    connection.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hand over what comes. The connection is only locked while there is something to read, so
/// sending never waits for the other side to say something. Returns why it ended.
fn listen(
    connection: &Mutex<Connection>,
    tcp: &TcpStream,
    line: &Line,
    hide: &Hide,
    told: &mut Instant,
) -> String {
    if let Err(e) = tcp.set_read_timeout(Some(QUIET)) {
        return e.to_string();
    }
    let mut asked = false;
    loop {
        loop {
            match read(connection, tcp) {
                Ok(Some(Message::Text(text))) => {
                    if !line.deliver(hide.from(text.as_str().to_owned())) {
                        return "closed".into();
                    }
                    line.tell(told);
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) => return e,
            }
        }
        match tcp.peek(&mut [0]) {
            // Nothing at all means that it is closed: reading says so.
            Ok(_) => asked = false,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if [ErrorKind::WouldBlock, ErrorKind::TimedOut].contains(&e.kind()) => {
                if asked {
                    return "the other side stopped answering".into();
                }
                asked = true;
                let ping = Message::Ping(Vec::new().into());
                if let Err(e) = lock(connection).send(ping) {
                    return describe(&e);
                }
            }
            Err(e) => return e.to_string(),
        }
    }
}

/// One message, if a whole one has arrived.
fn read(connection: &Mutex<Connection>, tcp: &TcpStream) -> Result<Option<Message>, String> {
    use tungstenite::Error::Io;
    let mut connection = lock(connection);
    tcp.set_nonblocking(true).map_err(|e| e.to_string())?;
    let read = connection.read();
    tcp.set_nonblocking(false).map_err(|e| e.to_string())?;
    match read {
        Ok(message) => Ok(Some(message)),
        Err(Io(e)) if e.kind() == ErrorKind::WouldBlock => {
            // An answer to a ping may still have to go out.
            connection.flush().map_err(|e| describe(&e))?;
            Ok(None)
        }
        Err(e) => Err(describe(&e)),
    }
}

/// Send what the plugin hands over, and say goodbye when it is done.
fn send(connection: &Mutex<Connection>, tcp: &TcpStream, line: &Line, going: &Receiver<String>) {
    let mut fine = true;
    while let Ok(text) = going.recv() {
        let len = text.len();
        fine = fine && lock(connection).send(Message::text(text)).is_ok();
        {
            let mut state = line.state();
            state.going -= 1;
            state.going_bytes -= len;
        }
        if !fine {
            break;
        }
    }
    if fine {
        let mut connection = lock(connection);
        let _ = connection.close(None).and_then(|()| connection.flush());
    }
    // Wakes the thread that listens.
    let _ = tcp.shutdown(Shutdown::Both);
}

/// Encryption that trusts the same certificates as the computer does.
fn tls() -> Result<Arc<ClientConfig>, String> {
    static TLS: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    TLS.get_or_init(|| {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .and_then(BuilderVerifierExt::with_platform_verifier)
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(config.with_no_client_auth()))
    })
    .clone()
}

/// `request.url()` is `http(s)://` here, see [`as_http`]. Redirects aren't followed.
fn connect(
    request: &Request,
    tls: Result<Arc<ClientConfig>, String>,
) -> Result<(Connection, TcpStream), String> {
    let uri: ureq::http::Uri = request.url().parse().map_err(|_| "not an address")?;
    let secure = uri.scheme_str() == Some("https");
    let host = uri.host().unwrap_or_default();
    let bare = host.trim_matches(['[', ']']);
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let found: Vec<_> = (bare, port)
        .to_socket_addrs()
        .map_err(|e| format!("{bare} can't be found: {e}"))?
        .take(8)
        .collect();
    crate::http::stays_outside(&uri, found.iter().map(std::net::SocketAddr::ip))
        .map_err(|e| e.to_string())?;

    let mut tcp = Err(format!("{bare} can't be found"));
    for address in found {
        tcp = TcpStream::connect_timeout(&address, PATIENCE)
            .map_err(|e| format!("no connection to {bare}: {e}"));
        if tcp.is_ok() {
            break;
        }
    }
    let tcp = tcp?;
    let ours = tcp.try_clone().map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(PATIENCE))
        .and_then(|()| tcp.set_write_timeout(Some(PATIENCE)))
        .and_then(|()| tcp.set_nodelay(true))
        .map_err(|e| e.to_string())?;
    let stream: Box<dyn Stream> = if secure {
        let name = ServerName::try_from(bare.to_owned()).map_err(|e| e.to_string())?;
        let tls = ClientConnection::new(tls?, name).map_err(|e| e.to_string())?;
        Box::new(StreamOwned::new(tls, tcp))
    } else {
        Box::new(tcp)
    };

    // "http…" to "ws…": the rest of the address is the same.
    let address = format!("ws{}", &request.url()["http".len()..]);
    let mut ask = ClientRequestBuilder::new(address.parse().map_err(|_| "not an address")?);
    for (name, value) in request.headers() {
        ask = ask.with_header(name, value);
    }
    let config = WebSocketConfig::default()
        .read_buffer_size(16 << 10)
        .write_buffer_size(0)
        .max_message_size(Some(MESSAGE))
        .max_frame_size(Some(MESSAGE));
    match tungstenite::client::client_with_config(ask, stream, Some(config)) {
        Ok((connection, _)) => Ok((connection, ours)),
        Err(HandshakeError::Failure(e)) => Err(describe(&e)),
        Err(HandshakeError::Interrupted(_)) => Err(format!("{bare} didn't answer in time")),
    }
}

fn describe(e: &tungstenite::Error) -> String {
    use tungstenite::Error;
    match e {
        Error::ConnectionClosed | Error::AlreadyClosed => "the server closed the connection".into(),
        Error::Http(r) => format!("the server answered {} instead of connecting", r.status()),
        e => format!("the connection broke: {e}"),
    }
}

/// Headers of the handshake itself. A plugin may only choose among the server's protocols.
pub fn own_header(headers: &BTreeMap<String, String>) -> Option<&str> {
    headers.keys().map(String::as_str).find(|k| {
        let k = k.trim().to_ascii_lowercase();
        k.starts_with("sec-websocket-") && k != "sec-websocket-protocol"
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use hubba_core::PluginContext;
    use tungstenite::Message;

    use super::{as_http, connect, own_header, tls, Poll, Sockets};
    use crate::http::Target;
    use crate::runtime::Place;

    #[test]
    fn addresses() {
        let of = |url| as_http(url);
        assert_eq!(of("ws://a.com:81/x").as_deref(), Some("http://a.com:81/x"));
        assert_eq!(of("WSS://a.com/").as_deref(), Some("https://a.com/"));
        for bad in ["https://a.com", "a.com", "file:///x", ""] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }

    #[test]
    fn headers_of_the_handshake() {
        let with = |name: &str| own_header(&[(name.to_owned(), String::new())].into()).is_some();
        assert!(with("Sec-WebSocket-Key") && with(" sec-websocket-extensions"));
        assert!(!with("Sec-WebSocket-Protocol") && !with("Authorization"));
    }

    /// Messages nobody picks up stop at a limit, and the rest is not lost.
    #[test]
    fn a_flood_waits_outside() {
        const ALL: usize = 60;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let sent = Arc::new(AtomicUsize::new(0));
        let count = sent.clone();
        std::thread::spawn(move || {
            let mut ws = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            for i in 0..ALL {
                let text = format!("{i:02}{}", "x".repeat(1 << 20));
                if ws.send(Message::text(text)).is_err() {
                    return;
                }
                count.store(i + 1, Ordering::Relaxed);
            }
            let _ = ws.read();
        });
        let mut sockets = Sockets::default();
        let request = format!(r#"{{"url": "ws://127.0.0.1:{port}/"}}"#);
        let request = crate::http::parse(request.as_bytes()).unwrap();
        let request = request.for_connection().unwrap();
        let target = Target::of(request.url()).unwrap();
        let handle = sockets.open(&PluginContext::new(""), Ok((request, Place::Host(target))));

        let mut before = usize::MAX;
        while sent.load(Ordering::Relaxed) != before || before == 0 {
            before = sent.load(Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(500));
        }
        // 8 MB here, and what the network itself holds.
        assert!((8..ALL).contains(&before), "{before} MB taken in");
        for i in 0..ALL {
            match sockets.poll(handle, Some(Duration::from_secs(10))) {
                Poll::Message(text) => assert!(text.starts_with(&format!("{i:02}x")), "{i}"),
                other => panic!("{i}: {other:?}"),
            }
        }
    }

    /// `wss://` works, but only with a certificate the computer trusts.
    #[test]
    fn encrypted() {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let made = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der());
        let server = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key.unwrap())
            .unwrap();
        let server = Arc::new(server);
        let listener = TcpListener::bind("localhost:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for tcp in listener.incoming().flatten() {
                let tls = rustls::ServerConnection::new(server.clone()).unwrap();
                let mut stream = rustls::StreamOwned::new(tls, tcp);
                let mut first = [0; 1];
                // The first byte only comes once the certificate was accepted.
                if stream.read_exact(&mut first).is_ok() {
                    let _ = stream.write_all(b"HTTP/1.1 418 Teapot\r\nContent-Length: 0\r\n\r\n");
                    let _ = stream.flush();
                }
            }
        });
        let request = format!(r#"{{"url": "https://localhost:{port}/"}}"#);
        let request = crate::http::parse(request.as_bytes()).unwrap();
        let why = |tls| connect(&request, tls).err().unwrap();

        let e = why(tls());
        assert!(!e.contains("418"), "a certificate nobody trusts: {e}");

        let mut roots = rustls::RootCertStore::empty();
        roots.add(made.cert.der().clone()).unwrap();
        let trusting = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let e = why(Ok(Arc::new(trusting)));
        assert!(e.contains("418"), "{e}");
    }
}
