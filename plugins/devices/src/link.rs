//! One encrypted connection to one other device, run on its own thread.
//!
//! The thread owns the TLS state; two more only read and write the socket, so it never
//! waits for the network with something to do. It:
//! - sends what the service asks it to ([`LinkCmd`]),
//! - streams files (one at a time, in order, resuming where a broken transfer stopped),
//! - receives files straight to disk and checks them with SHA-256,
//! - hands every other message to the service ([`Event::Msg`]),
//! - sends a ping when quiet and gives up when the other side goes silent.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;

use crate::crypto::{fingerprint, hex};
use crate::docs;
use crate::guard::Slot;
use crate::input::InputIn;
use crate::model::{part_path, safe_file_name};
use crate::service::{Ends, Event, Shared, TransferKey, TransferState, TransferUpdate};
use crate::wire::{self, Frame, InputEv, Msg};

/// What the service can ask a link to do.
pub enum LinkCmd {
    Send(Msg),
    /// Send a plugin's synced data (to a device that takes it in pieces, see `docs`).
    SendDoc {
        doc: String,
        data: Arc<str>,
        hash: u64,
    },
    /// `dest`: a folder on the other device to put it in (see `Msg::FileOffer`).
    SendFile {
        tid: u64,
        path: PathBuf,
        dest: Option<String>,
    },
    Cancel {
        tid: u64,
        incoming: bool,
    },
    Close,
    /// It isn't paired any more: stop what is going on now, not at the next message.
    Unpaired,
}

/// The SHA-256 of the first `len` bytes of `file` (or all of it, if it is shorter), which
/// is left standing after them.
fn hash_start(file: &mut File, len: u64) -> io::Result<aws_lc_rs::digest::Context> {
    let mut hasher = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    file.seek(SeekFrom::Start(0))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        let n = file.read(&mut buf[..left.min(1 << 20) as usize])?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(hasher)
}

/// What wakes a link thread: bytes from the socket, or a request waiting.
enum Inbound {
    /// From the socket reader. An empty chunk means the other side closed the
    /// connection.
    Data(io::Result<Vec<u8>>),
    Wake,
}

/// Hands requests to a link and wakes it at once, instead of when it next looks
/// (it may be waiting for the network). Mouse moves can't wait.
#[derive(Clone)]
pub struct LinkTx {
    tx: Sender<LinkCmd>,
    wake: SyncSender<Inbound>,
    /// Mouse and keyboard events not sent yet. A busy link sends what piled up as
    /// one message.
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    input: Arc<Mutex<Vec<InputEv>>>,
}

impl LinkTx {
    pub fn send(&self, cmd: LinkCmd) -> Result<(), ()> {
        self.tx.send(cmd).map_err(|_| ())?;
        self.wake();
        Ok(())
    }

    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    pub fn send_input(&self, evs: impl IntoIterator<Item = InputEv>) {
        if let Ok(mut q) = self.input.lock() {
            q.extend(evs);
            // A link that stopped reading would grow this without end. Mouse moves on the
            // way go first: without a key's or a button's release it would stay down there.
            if q.len() > MAX_WAITING {
                *q = coalesce(std::mem::take(&mut *q));
                if q.len() > MAX_WAITING / 2 {
                    q.drain(..MAX_WAITING / 2);
                }
            }
        }
        self.wake();
    }

    fn wake(&self) {
        // Full means the link has plenty to wake up for already.
        let _ = self.wake.try_send(Inbound::Wake);
    }
}

#[cfg(all(test, target_os = "linux"))]
impl LinkTx {
    /// A link to nowhere: the input it would send piles up in the returned list.
    pub fn for_test() -> (Self, Arc<Mutex<Vec<InputEv>>>) {
        let input = Arc::new(Mutex::new(Vec::new()));
        let tx = Self {
            tx: std::sync::mpsc::channel().0,
            wake: std::sync::mpsc::sync_channel(1).0,
            input: input.clone(),
        };
        (tx, input)
    }
}

/// Pending input as one message, keeping only the last of consecutive mouse moves
/// (positions are absolute, so the ones in between don't matter).
fn coalesce(evs: Vec<InputEv>) -> Vec<InputEv> {
    let mut out: Vec<InputEv> = Vec::with_capacity(evs.len());
    for ev in evs {
        if let (InputEv::Move { .. }, Some(InputEv::Move { .. })) = (&ev, out.last()) {
            out.pop();
        }
        out.push(ev);
    }
    out
}

/// Most mouse and keyboard events waiting to be sent.
const MAX_WAITING: usize = 4096;
/// For the whole start of a connection (encryption and hellos), however slowly the other
/// side sends it.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Most messages a device may send on one connection before it is paired (pairing takes
/// four, and a ping now and then).
const MAX_STRANGER_MESSAGES: u32 = 200;
const PING_AFTER: Duration = Duration::from_secs(15);
const DEAD_AFTER: Duration = Duration::from_secs(45);
/// Why something with a device stopped when it was unpaired.
pub const NOT_PAIRED: &str = "not paired any more";
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// How many raw chunks the socket reader may run ahead of the link (about 1 MB).
const READ_AHEAD: usize = 16;

/// While this much still waits to go out, no more file pieces or mouse moves are added:
/// what matters more would have to wait behind them.
const PLENTY: usize = 256 * 1024;

/// Connect to `addr` and run the link. Blocks until the link ends; call on a new thread.
pub fn run_outgoing(shared: Arc<Shared>, addr: SocketAddr, expect: Option<String>) {
    // Only over a network we may use (T-152), or quietly to a paired device.
    let quietly = || {
        let paired = expect.as_ref().is_some_and(|id| shared.is_paired(id));
        paired && shared.gate.may_knock(addr)
    };
    let stream = (shared.gate.may_reach(addr) || quietly())
        .then(|| TcpStream::connect_timeout(&addr, Duration::from_secs(4)));
    let Some(Ok(stream)) = stream else {
        let _ = shared.events.send(Event::ConnectFailed { addr, expect });
        return;
    };
    let server_name = ServerName::IpAddress(addr.ip().into());
    let tls = match &expect {
        Some(id) => shared.tls.client_for(id),
        None => shared.tls.client.clone(),
    };
    let conn = match rustls::ClientConnection::new(tls, server_name) {
        Ok(c) => rustls::Connection::Client(c),
        Err(_) => return,
    };
    run(shared, stream, conn, addr, expect, None);
}

/// Run a link for a connection someone made to us. Call on a new thread. `slot`: its
/// place among the connections from strangers, given back once it proves to be paired.
pub fn run_incoming(shared: Arc<Shared>, stream: TcpStream, addr: SocketAddr, slot: Slot) {
    let conn = match rustls::ServerConnection::new(shared.tls.server.clone()) {
        Ok(c) => rustls::Connection::Server(c),
        Err(_) => return,
    };
    run(shared, stream, conn, addr, None, Some(slot));
}

struct Tls {
    conn: rustls::Connection,
    sock: TcpStream,
    /// Raw bytes from the socket reader thread, once the link is up. An empty chunk
    /// means the other side closed the connection.
    from_reader: Option<Receiver<Inbound>>,
    /// Writes to the socket, once the link is up.
    writer: Option<Writer>,
}

/// A thread that writes to the socket, so the link never waits there. If both sides did,
/// each sending a big file, neither read any more and both stood still.
struct Writer {
    tx: Sender<Vec<u8>>,
    /// Bytes given to it that aren't written yet.
    waiting: Arc<AtomicUsize>,
    /// Closes when it is done.
    done: Receiver<()>,
}

impl Writer {
    fn start(mut sock: TcpStream, wake: SyncSender<Inbound>) -> io::Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let (ending, done) = std::sync::mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = waiting.clone();
        std::thread::Builder::new()
            .name("hubba-devices-write".into())
            .spawn(move || {
                let _ending: Sender<()> = ending;
                for bytes in rx {
                    if sock.write_all(&bytes).is_err() {
                        // The reader notices, and the link ends once it has handled what
                        // still came in.
                        let _ = sock.shutdown(Shutdown::Both);
                        return;
                    }
                    let before = left.fetch_sub(bytes.len(), Ordering::AcqRel);
                    if before >= PLENTY && before - bytes.len() < PLENTY {
                        // Full means the link has plenty to wake up for already.
                        let _ = wake.try_send(Inbound::Wake);
                    }
                }
            })?;
        Ok(Self { tx, waiting, done })
    }

    fn send(&self, bytes: Vec<u8>) {
        self.waiting.fetch_add(bytes.len(), Ordering::AcqRel);
        // It only stops when the connection is gone, which the reader tells.
        let _ = self.tx.send(bytes);
    }
}

impl Tls {
    fn flush(&mut self) -> io::Result<()> {
        if let Some(writer) = &self.writer {
            let mut bytes = Vec::new();
            while self.conn.wants_write() {
                self.conn.write_tls(&mut bytes)?;
            }
            if !bytes.is_empty() {
                writer.send(bytes);
            }
            return Ok(());
        }
        while self.conn.wants_write() {
            self.conn.write_tls(&mut self.sock)?;
        }
        Ok(())
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut rest = bytes;
        while !rest.is_empty() {
            let n = self.conn.writer().write(rest)?;
            rest = &rest[n..];
            self.flush()?;
        }
        Ok(())
    }

    /// Is enough on its way out already (see [`PLENTY`])? The link is woken when it isn't.
    fn has_plenty(&self) -> bool {
        self.writer
            .as_ref()
            .is_some_and(|w| w.waiting.load(Ordering::Acquire) >= PLENTY)
    }

    /// Say goodbye and close, giving what is on its way out up to `wait` to get there.
    fn close(&mut self, wait: Duration) {
        self.conn.send_close_notify();
        let _ = self.flush();
        if let Some(Writer { tx, done, .. }) = self.writer.take() {
            drop(tx);
            let _ = done.recv_timeout(wait);
        }
        // Wakes the reader thread, which then ends.
        let _ = self.sock.shutdown(Shutdown::Both);
    }

    fn send_msg(&mut self, msg: &Msg) -> io::Result<()> {
        self.send(&wire::encode_msg(msg))
    }

    /// Move decrypted bytes rustls already holds into `inbuf`. Returns `false` once the
    /// other side has closed the connection.
    fn drain(&mut self, inbuf: &mut Vec<u8>) -> io::Result<bool> {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match self.conn.reader().read(&mut buf) {
                Ok(0) => return Ok(false),
                Ok(n) => inbuf.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                Err(e) => return Err(e),
            }
        }
    }

    /// While the link is starting: read the socket directly, at the latest until
    /// `deadline`. Returns `None` when that has passed (or on any error), and `false`
    /// when the other side closed the connection. Either ends the attempt.
    fn read_before(&mut self, deadline: Instant, inbuf: &mut Vec<u8>) -> Option<bool> {
        let left = deadline.checked_duration_since(Instant::now())?;
        // Zero would mean "wait forever".
        let left = left.max(Duration::from_millis(1));
        self.sock.set_read_timeout(Some(left)).ok()?;
        let mut buf = [0u8; 16 * 1024];
        match self.sock.read(&mut buf) {
            Ok(0) => Some(false),
            Ok(n) => {
                let fed = self.feed(&buf[..n], inbuf);
                if fed.is_err() {
                    // Tell the other side why (a TLS alert).
                    let _ = self.flush();
                }
                fed.ok()
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Some(true),
            Err(_) => None,
        }
    }

    /// Read what has arrived into `inbuf`. Waits for it up to `wait` (`None`: not at
    /// all) unless data is already there. Returns `false` when the other side closed
    /// the connection.
    fn read_some(&mut self, inbuf: &mut Vec<u8>, wait: Option<Duration>) -> io::Result<bool> {
        // Take what already sits decrypted inside rustls first, or we'd wait on the
        // socket for bytes that have already been read.
        let before = inbuf.len();
        if !self.drain(inbuf)? {
            return Ok(false);
        }
        if inbuf.len() > before {
            return Ok(true);
        }
        let Some(rx) = &self.from_reader else {
            return Err(io::Error::other("the link has no reader"));
        };
        let chunk = if let Some(wait) = wait {
            match rx.recv_timeout(wait) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => return Ok(true),
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
        } else {
            match rx.try_recv() {
                Ok(c) => c,
                Err(TryRecvError::Empty) => return Ok(true),
                Err(TryRecvError::Disconnected) => return Ok(false),
            }
        };
        let Inbound::Data(chunk) = chunk else {
            return Ok(true);
        };
        let bytes = chunk?;
        if bytes.is_empty() {
            return Ok(false);
        }
        self.feed(&bytes, inbuf)
    }

    /// Hand raw bytes from the socket to rustls and collect what they decrypt to.
    fn feed(&mut self, bytes: &[u8], inbuf: &mut Vec<u8>) -> io::Result<bool> {
        let mut rest = bytes;
        while !rest.is_empty() {
            self.conn.read_tls(&mut rest)?;
            self.conn.process_new_packets().map_err(io::Error::other)?;
            if !self.drain(inbuf)? {
                return Ok(false);
            }
        }
        self.flush()?;
        Ok(true)
    }

    /// From now on one thread reads the socket and one writes to it, with no timeouts, and
    /// the link waits on a channel instead.
    ///
    /// Waiting on the socket with a short read timeout is not safe on Windows: once a
    /// receive times out the socket's state is undefined, and the link sooner or later
    /// dies with "Overlapped I/O operation is in progress" (os error 997).
    /// Returns a sender that can wake the link (see [`LinkTx`]).
    fn start_threads(&mut self) -> io::Result<SyncSender<Inbound>> {
        self.sock.set_read_timeout(None)?;
        // The link itself notices a silent device (see [`DEAD_AFTER`]). One that reads
        // through a big file may well take nothing for longer than a timeout here.
        self.sock.set_write_timeout(None)?;
        let mut sock = self.sock.try_clone()?;
        let (tx, rx) = std::sync::mpsc::sync_channel(READ_AHEAD);
        let wake = tx.clone();
        std::thread::Builder::new()
            .name("hubba-devices-read".into())
            .spawn(move || read_socket(&mut sock, &tx))?;
        self.from_reader = Some(rx);
        self.writer = Some(Writer::start(self.sock.try_clone()?, wake.clone())?);
        Ok(wake)
    }
}

/// Read the socket until it closes or the link goes away.
fn read_socket(sock: &mut TcpStream, tx: &SyncSender<Inbound>) {
    loop {
        let mut buf = vec![0u8; 64 * 1024];
        let chunk = match sock.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => Err(e),
        };
        let last = !matches!(&chunk, Ok(b) if !b.is_empty());
        if tx.send(Inbound::Data(chunk)).is_err() || last {
            return;
        }
    }
}

fn setup_socket(sock: &TcpStream) {
    let _ = sock.set_nodelay(true);
    let ka = socket2::TcpKeepalive::new()
        .with_time(Duration::from_secs(30))
        .with_interval(Duration::from_secs(10));
    let _ = socket2::SockRef::from(sock).set_tcp_keepalive(&ka);
    let _ = sock.set_write_timeout(Some(Duration::from_secs(30)));
}

fn run(
    shared: Arc<Shared>,
    sock: TcpStream,
    conn: rustls::Connection,
    addr: SocketAddr,
    expect: Option<String>,
    slot: Option<Slot>,
) {
    setup_socket(&sock);
    let mut tls = Tls {
        conn,
        sock,
        from_reader: None,
        writer: None,
    };
    let Some((peer_id, hello, mut inbuf)) = handshake(&shared, &mut tls) else {
        if expect.is_some() {
            let _ = shared.events.send(Event::ConnectFailed { addr, expect });
        }
        return;
    };
    if let Some(want) = &expect {
        if *want != peer_id {
            // Something else answers at a paired device's old address.
            let _ = shared.events.send(Event::ConnectFailed { addr, expect });
            return;
        }
    }
    let Ok(wake) = tls.start_threads() else {
        if expect.is_some() {
            let _ = shared.events.send(Event::ConnectFailed { addr, expect });
        }
        return;
    };

    let (tx, rx) = std::sync::mpsc::channel();
    let input = Arc::new(Mutex::new(Vec::new()));
    let tx = LinkTx {
        tx,
        wake,
        input: input.clone(),
    };
    let conn_id = shared.next_id();
    let _ = shared.events.send(Event::Up {
        conn: conn_id,
        peer: peer_id.clone(),
        hello,
        ends: Ends {
            addr,
            local: tls.sock.local_addr().ok().map(|a| a.ip()),
        },
        outgoing: matches!(tls.conn, rustls::Connection::Client(_)),
        tx,
    });
    let mut link = Link {
        shared: shared.clone(),
        peer: peer_id.clone(),
        out: VecDeque::new(),
        incoming: HashMap::new(),
        last_sent: Instant::now(),
        last_recv: Instant::now(),
        input,
        mouse: MouseState::default(),
        slot,
        intake: Intake::default(),
        docs_out: docs::Outgoing::default(),
        doc_in: None,
    };
    let why = link.run(&mut tls, &rx, &mut inbuf);
    if let Err(e) = &why {
        eprintln!("hubba devices: link to {addr} ended: {e}");
    }
    // The link may end before it hears about it: a half file must not be left behind.
    if !shared.is_trusted(&link.peer) {
        link.not_paired();
    }
    let _ = shared.input.send(InputIn::Gone(peer_id.clone()));
    tls.close(Duration::from_secs(if why.is_ok() { 10 } else { 1 }));
    let _ = shared.events.send(Event::Down {
        conn: conn_id,
        peer: peer_id,
    });
}

/// TLS handshake, then both sides say hello. Returns the peer's id and name, and any
/// bytes that arrived after the hello.
fn handshake(shared: &Shared, tls: &mut Tls) -> Option<(String, wire::PeerHello, Vec<u8>)> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut inbuf = Vec::new();
    loop {
        tls.flush().ok()?;
        if !tls.conn.is_handshaking() {
            break;
        }
        if !tls.read_before(deadline, &mut inbuf)? {
            return None;
        }
    }
    let cert = tls.conn.peer_certificates()?.first()?.clone();
    let peer_id = fingerprint(cert.as_ref());
    if peer_id == shared.identity.fingerprint {
        return None; // We connected to ourselves.
    }
    let channel = tls
        .conn
        .export_keying_material([0u8; 32], b"EXPORTER-hubba-pairing", None)
        .ok()?;
    tls.send_msg(&shared.hello()).ok()?;
    loop {
        if let Some(frame) = wire::next_frame(&mut inbuf, wire::MAX_STRANGER_FRAME).ok()? {
            return match frame {
                Frame::Msg(Msg::Hello {
                    name,
                    proto,
                    app,
                    port,
                    docs,
                }) => {
                    let hello = wire::PeerHello {
                        name: wire::clean_name(&name),
                        proto,
                        app: wire::clean_name(&app),
                        port: port.filter(|p| *p != 0),
                        docs,
                        channel,
                    };
                    Some((peer_id, hello, inbuf))
                }
                _ => None,
            };
        }
        if !tls.read_before(deadline, &mut inbuf)? {
            return None;
        }
    }
}

struct OutFile {
    tid: u64,
    path: PathBuf,
    dest: Option<String>,
    name: String,
    size: u64,
    offered: bool,
    file: Option<File>,
    sent: u64,
    hasher: Option<aws_lc_rs::digest::Context>,
    done_sent: bool,
    last_progress: Instant,
}

struct InFile {
    name: String,
    size: u64,
    received: u64,
    file: File,
    part: PathBuf,
    hasher: aws_lc_rs::digest::Context,
    last_progress: Instant,
}

struct Link {
    shared: Arc<Shared>,
    peer: String,
    out: VecDeque<OutFile>,
    incoming: HashMap<u64, InFile>,
    last_sent: Instant,
    last_recv: Instant,
    /// Mouse and keyboard events to send (see [`LinkTx::send_input`]).
    input: Arc<Mutex<Vec<InputEv>>>,
    /// Who has whose mouse on this link.
    mouse: MouseState,
    /// Its place among the strangers' connections, until it proves to be paired.
    slot: Option<Slot>,
    intake: Intake,
    /// Synced data on its way there, and here.
    docs_out: docs::Outgoing,
    doc_in: Option<docs::Incoming>,
}

/// Takes messages out of what came in. A device that isn't paired can only send small
/// ones, and not many (T-150). A bigger one is thrown away as it comes in instead of
/// ending the link: it may be from a device that doesn't know it was unpaired, which would
/// only connect again at once.
#[derive(Default)]
struct Intake {
    /// Messages it sent without being paired.
    count: u32,
    /// Bytes still to come of a message being thrown away.
    skip: usize,
}

impl Intake {
    fn next(&mut self, inbuf: &mut Vec<u8>, trusted: bool) -> Result<Option<Frame>, String> {
        loop {
            let skipped = self.skip.min(inbuf.len());
            inbuf.drain(..skipped);
            self.skip -= skipped;
            let allowed = wire::MAX_STRANGER_FRAME;
            let too_big = wire::next_len(inbuf)
                .filter(|len| !trusted && *len > allowed && *len <= wire::MAX_FRAME);
            if let Some(len) = too_big {
                self.count()?;
                self.skip = len + 4;
                continue;
            }
            let frame = wire::next_frame(inbuf, wire::MAX_FRAME)?;
            if frame.is_some() && !trusted {
                self.count()?;
            }
            return Ok(frame);
        }
    }

    fn count(&mut self) -> Result<(), String> {
        self.count += 1;
        if self.count > MAX_STRANGER_MESSAGES {
            return Err("too many messages from a device that isn't paired".into());
        }
        Ok(())
    }
}

/// How long after the mouse came back from a device its clipboard may still follow.
const FOLLOW_GRACE: Duration = Duration::from_secs(5);

/// Who has whose mouse on one link: decides when a clipboard may follow the mouse.
/// The clipboard only goes along when the mouse really crossed (T-146): a device that
/// never had the mouse here can't fetch our clipboard by saying it gave it back, and
/// can't put things on our clipboard by claiming its mouse came along.
#[derive(Default, Debug)]
struct MouseState {
    /// The device's mouse is on this computer (it sent input and hasn't let go).
    controlling: bool,
    /// Our mouse is on the device (we sent input and haven't let go).
    ours_there: bool,
    /// When our mouse last came back from the device.
    ours_back: Option<Instant>,
    /// A clipboard the device sent along with its mouse before the mouse itself got
    /// here: used if the mouse follows within [`FOLLOW_GRACE`].
    held_clip: Option<(Msg, Instant)>,
}

/// What became of the device's mouse after events from it ([`MouseState::received`]).
#[derive(Debug, PartialEq, Eq)]
struct Received {
    /// It started (`Some(true)`) or stopped (`Some(false)`) controlling this computer.
    changed: Option<bool>,
    /// It had the mouse here and gave it back: our clipboard goes along.
    gave_back: bool,
}

impl MouseState {
    /// Events we are sending to the device.
    fn sending(&mut self, evs: &[InputEv]) {
        for e in evs {
            match e {
                InputEv::Leave => {
                    if self.ours_there {
                        self.ours_back = Some(Instant::now());
                    }
                    self.ours_there = false;
                }
                InputEv::Unknown => {}
                _ => self.ours_there = true,
            }
        }
    }

    /// Events from the device (one it lets control this computer).
    fn received(&mut self, evs: &[InputEv]) -> Received {
        let was = self.controlling;
        let mut gave_back = false;
        for e in evs {
            match e {
                InputEv::Leave => {
                    gave_back |= self.controlling;
                    self.controlling = false;
                }
                InputEv::Unknown => {}
                _ => self.controlling = true,
            }
        }
        Received {
            changed: (self.controlling != was).then_some(self.controlling),
            // Moving between the device's own monitors lets go and comes back at once:
            // the mouse is still here then.
            gave_back: gave_back && !self.controlling,
        }
    }

    /// A clipboard that came with the mouse may be used: the device's mouse is here,
    /// or ours is there or just came back from it.
    fn clipboard_may_follow(&self) -> bool {
        self.controlling
            || self.ours_there
            || self.ours_back.is_some_and(|t| t.elapsed() < FOLLOW_GRACE)
    }
}

impl Link {
    fn run(
        &mut self,
        tls: &mut Tls,
        rx: &Receiver<LinkCmd>,
        inbuf: &mut Vec<u8>,
    ) -> io::Result<()> {
        loop {
            if self.shared.is_stopping() {
                return self.last_docs(tls);
            }
            // 1. Requests from the service.
            loop {
                match rx.try_recv() {
                    Ok(LinkCmd::Send(m)) => self.send(tls, &m)?,
                    Ok(LinkCmd::SendDoc { doc, data, hash }) => self.docs_out.add(doc, data, hash),
                    Ok(LinkCmd::SendFile { tid, path, dest }) => self.queue_file(tid, path, dest),
                    Ok(LinkCmd::Cancel { tid, incoming }) => self.cancel(tls, tid, incoming)?,
                    Ok(LinkCmd::Unpaired) => self.not_paired(),
                    Ok(LinkCmd::Close) | Err(TryRecvError::Disconnected) => {
                        return self.last_docs(tls);
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            let evs = if tls.has_plenty() {
                Vec::new()
            } else {
                self.input
                    .lock()
                    .map_or_default(|mut q| std::mem::take(&mut *q))
            };
            if !evs.is_empty() && self.shared.is_paired(&self.peer) {
                self.mouse.sending(&evs);
                // The other side takes no more than this from one message.
                for ev in coalesce(evs).chunks(crate::input::MAX_EVENTS) {
                    self.send(tls, &Msg::Input { ev: ev.to_vec() })?;
                }
            }
            // 2. Synced data and files going out, a piece of each.
            if !self.shared.is_trusted(&self.peer) {
                self.not_paired();
            }
            let busy = self.pump_docs(tls)? | self.pump_out(tls)?;
            // 3. What came in. The last messages can arrive in the same read as the
            // other side's goodbye (e.g. an Unpair right before it closes): handle
            // them before ending the link, or they're lost.
            let open = tls.read_some(inbuf, (!busy).then(|| self.quiet_for()))?;
            while let Some(frame) = self.next_frame(inbuf).map_err(io::Error::other)? {
                self.last_recv = Instant::now();
                let handled = self.handle(tls, frame);
                // After the goodbye, an answer may not get out; keep handling the rest.
                if open {
                    handled?;
                }
            }
            if !open {
                return Ok(());
            }
            // 4. Keep the connection alive, and notice when it isn't.
            if self.last_recv.elapsed() >= DEAD_AFTER {
                return Err(io::Error::other("no answer for 45 s"));
            }
            if self.last_sent.elapsed() >= PING_AFTER {
                self.send(tls, &Msg::Ping)?;
            }
        }
    }

    /// Unpaired a moment ago, perhaps: not another word, and nothing more is taken in.
    fn not_paired(&mut self) {
        self.docs_out = docs::Outgoing::default();
        self.doc_in = None;
        let state = || TransferState::Failed(NOT_PAIRED.into());
        for f in std::mem::take(&mut self.out) {
            self.update(f.tid, false, &f.name, f.size, f.sent, state());
        }
        for (id, f) in std::mem::take(&mut self.incoming) {
            drop(f.file);
            let _ = fs::remove_file(&f.part);
            self.update(id, true, &f.name, f.size, f.received, state());
        }
    }

    /// Send the next piece of a plugin's data. Returns true if there is more to send now.
    fn pump_docs(&mut self, tls: &mut Tls) -> io::Result<bool> {
        if self.docs_out.is_empty() || tls.has_plenty() {
            return Ok(false);
        }
        let bytes = self.docs_out.next(|| self.shared.next_id())?;
        if !bytes.is_empty() {
            self.last_sent = Instant::now();
            tls.send(&bytes)?;
        }
        Ok(!self.docs_out.is_empty())
    }

    /// The link is about to close: a change made just before hubba was quit still goes out
    /// (`Tls::close` gives it some time to get there).
    fn last_docs(&mut self, tls: &mut Tls) -> io::Result<()> {
        while !self.docs_out.is_empty() && self.shared.is_trusted(&self.peer) {
            let bytes = self.docs_out.next(|| self.shared.next_id())?;
            tls.send(&bytes)?;
        }
        Ok(())
    }

    /// The document coming in is complete: hand it over and say so, or say that it can't
    /// be taken.
    fn doc_ended(&mut self, tls: &mut Tls, failed: Option<io::Error>) -> io::Result<()> {
        let Some(d) = self.doc_in.take() else {
            return Ok(());
        };
        let (doc, hash) = (d.name.clone(), d.hash);
        let result = failed.map_or_else(|| d.finish(), Err);
        let ok = result.is_ok();
        match result {
            Ok(data) => {
                let _ = self.shared.events.send(Event::Doc {
                    peer: self.peer.clone(),
                    doc: doc.clone(),
                    hash,
                    data,
                });
            }
            Err(e) => eprintln!("hubba devices: could not take in `{doc}`: {e}"),
        }
        self.send(tls, &Msg::DocAnswer { doc, hash, ok })
    }

    /// How long the link can sleep before it has to say or notice something. Anything
    /// that needs it sooner wakes it at once (see [`LinkTx`]).
    fn quiet_for(&self) -> Duration {
        let ping = PING_AFTER.saturating_sub(self.last_sent.elapsed());
        let dead = DEAD_AFTER.saturating_sub(self.last_recv.elapsed());
        ping.min(dead)
    }

    /// The next message that came in (see [`Intake`]).
    fn next_frame(&mut self, inbuf: &mut Vec<u8>) -> Result<Option<Frame>, String> {
        let trusted = self.shared.is_trusted(&self.peer);
        if trusted {
            self.slot = None;
        }
        self.intake.next(inbuf, trusted)
    }

    /// Do something with a file that may take minutes (a big one on a slow disk), and keep
    /// telling the other side we are here. Without that it would end the link after
    /// [`DEAD_AFTER`], and a big broken transfer could never go on: it started with the
    /// same long silence every time.
    fn stay_alive<R: Send>(
        &mut self,
        tls: &mut Tls,
        job: impl FnOnce() -> io::Result<R> + Send,
    ) -> io::Result<io::Result<R>> {
        let done = std::thread::scope(|s| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("hubba-devices-file".into())
                .spawn_scoped(s, move || {
                    let _ = tx.send(job());
                })?;
            loop {
                match rx.recv_timeout(PING_AFTER) {
                    Ok(r) => return Ok(r),
                    Err(RecvTimeoutError::Timeout) => self.send(tls, &Msg::Ping)?,
                    Err(RecvTimeoutError::Disconnected) => {
                        return Ok(Err(io::Error::other("could not read the file")));
                    }
                }
            }
        });
        // Nobody listened meanwhile, so the other side can't be called silent.
        self.last_recv = Instant::now();
        done
    }

    fn send(&mut self, tls: &mut Tls, msg: &Msg) -> io::Result<()> {
        self.last_sent = Instant::now();
        tls.send_msg(msg)
    }

    fn update(
        &self,
        tid: u64,
        incoming: bool,
        name: &str,
        size: u64,
        done: u64,
        state: TransferState,
    ) {
        if incoming {
            self.shared.file_moved_on(&self.peer, tid, state.finished());
        }
        let _ = self.shared.events.send(Event::Transfer(TransferUpdate {
            key: TransferKey {
                peer: self.peer.clone(),
                tid,
                incoming,
            },
            name: name.to_owned(),
            size,
            done,
            state,
        }));
    }

    fn queue_file(&mut self, tid: u64, path: PathBuf, dest: Option<String>) {
        if self.out.iter().any(|f| f.tid == tid) {
            return;
        }
        let name = path
            .file_name()
            .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
        self.out.push_back(OutFile {
            tid,
            path,
            dest,
            name,
            size: 0,
            offered: false,
            file: None,
            sent: 0,
            hasher: None,
            done_sent: false,
            last_progress: Instant::now(),
        });
    }

    /// Offer the next file, or send more of the current one. Returns `true` while
    /// bytes are being streamed (so the read step shouldn't wait).
    fn pump_out(&mut self, tls: &mut Tls) -> io::Result<bool> {
        let Some(f) = self.out.front_mut() else {
            return Ok(false);
        };
        if !f.offered {
            let meta = fs::metadata(&f.path);
            match meta {
                Ok(m) if m.is_file() => {
                    f.size = m.len();
                    f.offered = true;
                    let modified_ms = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_millis() as i64);
                    let offer = Msg::FileOffer {
                        id: f.tid,
                        name: f.name.clone(),
                        size: f.size,
                        modified_ms,
                        dest: f.dest.clone(),
                    };
                    let (tid, name, size) = (f.tid, f.name.clone(), f.size);
                    self.update(tid, false, &name, size, 0, TransferState::Waiting);
                    self.send(tls, &offer)?;
                }
                _ => {
                    let f = self.out.pop_front().expect("front exists");
                    self.update(
                        f.tid,
                        false,
                        &f.name,
                        0,
                        0,
                        TransferState::Failed("file not found".into()),
                    );
                }
            }
            return Ok(false);
        }
        if f.done_sent || f.file.is_none() || tls.has_plenty() {
            return Ok(false);
        }
        // One piece, then look at incoming messages again.
        let mut buf = vec![0u8; wire::CHUNK];
        let file = f.file.as_mut().expect("checked above");
        // Never more than was offered: the file may be growing (a log, a download).
        let want = (f.size - f.sent).min(wire::CHUNK as u64) as usize;
        let n = match file.read(&mut buf[..want]) {
            Ok(n) => n,
            Err(e) => {
                let (tid, name) = (f.tid, f.name.clone());
                self.out.pop_front();
                self.send(
                    tls,
                    &Msg::FileCancel {
                        id: tid,
                        reason: "could not read the file".into(),
                    },
                )?;
                self.update(
                    tid,
                    false,
                    &name,
                    0,
                    0,
                    TransferState::Failed(format!("could not read the file: {e}")),
                );
                return Ok(false);
            }
        };
        if n > 0 {
            if let Some(h) = f.hasher.as_mut() {
                h.update(&buf[..n]);
            }
            f.sent += n as u64;
            self.last_sent = Instant::now();
            tls.send(&wire::encode_chunk(f.tid, &buf[..n]))?;
        }
        if n == 0 || f.sent >= f.size {
            let sha = f.hasher.take().map_or_default(|h| hex(h.finish().as_ref()));
            f.done_sent = true;
            let done = Msg::FileDone {
                id: f.tid,
                sha256: sha,
            };
            self.send(tls, &done)?;
            return Ok(false);
        }
        let f = self.out.front_mut().expect("still there");
        if f.last_progress.elapsed() > PROGRESS_EVERY {
            f.last_progress = Instant::now();
            let (tid, name, size, sent) = (f.tid, f.name.clone(), f.size, f.sent);
            self.update(tid, false, &name, size, sent, TransferState::Running);
        }
        Ok(true)
    }

    fn cancel(&mut self, tls: &mut Tls, tid: u64, incoming: bool) -> io::Result<()> {
        let reason = "cancelled".to_string();
        if incoming {
            if let Some(f) = self.incoming.remove(&tid) {
                drop(f.file);
                let _ = fs::remove_file(&f.part);
                self.update(
                    tid,
                    true,
                    &f.name,
                    f.size,
                    f.received,
                    TransferState::Cancelled,
                );
            }
        } else if let Some(i) = self.out.iter().position(|f| f.tid == tid) {
            let f = self.out.remove(i).expect("index valid");
            self.update(
                tid,
                false,
                &f.name,
                f.size,
                f.sent,
                TransferState::Cancelled,
            );
        }
        self.send(tls, &Msg::FileCancel { id: tid, reason })
    }

    fn to_service(&self, msg: Msg) {
        let _ = self.shared.events.send(Event::Msg {
            peer: self.peer.clone(),
            msg,
        });
    }

    /// Mouse and keyboard events from the device: straight to the input thread (see
    /// `input`), not through the service, and only if we let it control us.
    fn on_input(&mut self, ev: Vec<InputEv>) {
        let peer = &self.peer;
        if !self.shared.is_paired(peer) || !self.shared.may_control(peer) {
            // Not (or no longer) allowed. The service already let go of whatever it
            // held down when that changed.
            self.mouse.controlling = false;
            return;
        }
        let r = self.mouse.received(&ev);
        let _ = self.shared.input.send(InputIn::Events(peer.clone(), ev));
        let events = &self.shared.events;
        if let Some(on) = r.changed {
            let peer = peer.clone();
            let _ = events.send(Event::Controlled { peer, on });
        }
        if r.changed == Some(true) {
            if let Some((clip, at)) = self.mouse.held_clip.take() {
                if at.elapsed() < FOLLOW_GRACE {
                    self.to_service(clip);
                }
            }
        }
        if r.gave_back {
            let _ = events.send(Event::MouseCrossed(self.peer.clone()));
        }
    }

    fn handle(&mut self, tls: &mut Tls, frame: Frame) -> io::Result<()> {
        let msg = match frame {
            Frame::Chunk { id, data } => {
                let Some(d) = self.doc_in.as_mut().filter(|d| d.id == id) else {
                    return self.on_chunk(tls, id, &data);
                };
                return match d.piece(&data) {
                    Ok(()) => Ok(()),
                    Err(e) => self.doc_ended(tls, Some(e)),
                };
            }
            Frame::Msg(m) => m,
        };
        match msg {
            Msg::Ping => self.send(tls, &Msg::Pong)?,
            Msg::Pong | Msg::Unknown => {}
            Msg::Input { mut ev } => {
                ev.truncate(crate::input::MAX_EVENTS);
                self.on_input(ev);
            }
            m @ Msg::Clipboard {
                follow: true,
                manual: false,
                ..
            } => {
                if self.mouse.clipboard_may_follow() {
                    self.to_service(m);
                } else if self.shared.may_control(&self.peer) {
                    // Its mouse may be right behind (see `MouseState::held_clip`).
                    self.mouse.held_clip = Some((m, Instant::now()));
                }
            }
            Msg::FileOffer {
                id,
                name,
                size,
                dest,
                ..
            } => self.on_offer(tls, id, &name, size, dest.as_deref())?,
            Msg::FileAccept { id, offset } => self.on_accept(tls, id, offset)?,
            Msg::FileDone { id, sha256 } => self.on_done(tls, id, &sha256)?,
            Msg::FileSaved { id } => {
                if let Some(i) = self.out.iter().position(|f| f.tid == id) {
                    let f = self.out.remove(i).expect("index valid");
                    self.update(
                        id,
                        false,
                        &f.name,
                        f.size,
                        f.size,
                        TransferState::Done(f.path),
                    );
                }
            }
            Msg::FileCancel { id, reason } => {
                if let Some(i) = self.out.iter().position(|f| f.tid == id) {
                    let f = self.out.remove(i).expect("index valid");
                    self.update(
                        id,
                        false,
                        &f.name,
                        f.size,
                        f.sent,
                        TransferState::Failed(reason),
                    );
                } else if let Some(f) = self.incoming.remove(&id) {
                    drop(f.file);
                    let _ = fs::remove_file(&f.part);
                    self.update(
                        id,
                        true,
                        &f.name,
                        f.size,
                        f.received,
                        TransferState::Failed(reason),
                    );
                }
            }
            m @ (Msg::PairRequest { .. }
            | Msg::PairNonce { .. }
            | Msg::PairAccept
            | Msg::PairReject { .. }) => self.to_service(m),
            Msg::DocStart {
                id,
                doc,
                size,
                hash,
            } if self.shared.is_trusted(&self.peer) => {
                self.doc_in = docs::Incoming::start(id, doc.clone(), size, hash);
                if self.doc_in.is_none() {
                    let ok = false;
                    self.send(tls, &Msg::DocAnswer { doc, hash, ok })?;
                }
            }
            Msg::DocDone { id } if self.shared.is_trusted(&self.peer) => {
                if self.doc_in.as_ref().is_some_and(|d| d.id == id) {
                    self.doc_ended(tls, None)?;
                }
            }
            other if self.shared.is_trusted(&self.peer) => self.to_service(other),
            // Nothing else from a stranger reaches the service. But this one is only sent
            // to a paired device, first thing: it missed that it was unpaired.
            Msg::Commands { .. } => {
                let _ = self.shared.events.send(Event::ThinksPaired {
                    peer: self.peer.clone(),
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn on_offer(
        &mut self,
        tls: &mut Tls,
        id: u64,
        name: &str,
        size: u64,
        dest: Option<&str>,
    ) -> io::Result<()> {
        let refuse = |reason: String| Msg::FileCancel { id, reason };
        if !self.shared.is_paired(&self.peer) {
            return self.send(tls, &refuse("not paired".into()));
        }
        let name = safe_file_name(name);
        let dir = match dest {
            // Asked for from here, into a folder chosen here (the Files page).
            None => self
                .shared
                .expected_folder(&self.peer, &name, id)
                .and_then(|f| self.shared.access().resolve(&f).ok())
                .filter(|d| d.is_dir())
                .unwrap_or_else(|| self.shared.download_dir()),
            // Into one of our folders: only for devices allowed to add files, only into
            // a folder they could browse, and never over a file that's there (see
            // `on_done`).
            Some(_) if !self.shared.may_add(&self.peer) => {
                let why = "adding files is turned off on that computer".to_owned();
                self.update(id, true, &name, size, 0, TransferState::Failed(why.clone()));
                return self.send(tls, &refuse(why));
            }
            Some(dest) => match self.shared.access().resolve(dest) {
                Ok(d) if d.is_dir() => d,
                Ok(_) => return self.send(tls, &refuse("that is not a folder".into())),
                Err(e) => return self.send(tls, &refuse(e)),
            },
        };
        let peer = self.peer.clone();
        let opened = self.stay_alive(tls, || {
            fs::create_dir_all(&dir)?;
            let part = part_path(&dir, &peer, &name, size);
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(&part)?;
            let mut have = file.metadata()?.len();
            if have > size {
                file.set_len(0)?;
                have = 0;
            }
            // Continue a broken transfer: hash what we already have.
            let hasher = hash_start(&mut file, have)?;
            file.seek(SeekFrom::End(0))?;
            Ok((file, part, have, hasher))
        })?;
        match opened {
            Ok((file, part, have, hasher)) => {
                let _ = self.shared.events.send(Event::ReceivingIn(dir));
                self.incoming.insert(
                    id,
                    InFile {
                        name: name.clone(),
                        size,
                        received: have,
                        file,
                        part,
                        hasher,
                        last_progress: Instant::now(),
                    },
                );
                self.update(id, true, &name, size, have, TransferState::Running);
                self.send(tls, &Msg::FileAccept { id, offset: have })
            }
            Err(e) => {
                let reason = format!("could not save in {}: {e}", dir.display());
                self.update(
                    id,
                    true,
                    &name,
                    size,
                    0,
                    TransferState::Failed(reason.clone()),
                );
                self.send(tls, &Msg::FileCancel { id, reason })
            }
        }
    }

    fn on_accept(&mut self, tls: &mut Tls, id: u64, offset: u64) -> io::Result<()> {
        let Some(f) = self.out.front_mut().filter(|f| f.tid == id && f.offered) else {
            return Ok(());
        };
        let (path, start) = (f.path.clone(), offset.min(f.size));
        let opened = self.stay_alive(tls, || {
            let mut file = File::open(path)?;
            let hasher = hash_start(&mut file, start)?;
            Ok((file, hasher))
        })?;
        let f = self.out.front_mut().expect("still there");
        match opened {
            Ok((file, hasher)) => {
                f.sent = start;
                f.file = Some(file);
                f.hasher = Some(hasher);
                Ok(())
            }
            Err(e) => {
                let (name, size) = (f.name.clone(), f.size);
                self.out.pop_front();
                self.update(
                    id,
                    false,
                    &name,
                    size,
                    0,
                    TransferState::Failed(format!("could not read the file: {e}")),
                );
                self.send(
                    tls,
                    &Msg::FileCancel {
                        id,
                        reason: "could not read the file".into(),
                    },
                )
            }
        }
    }

    fn on_chunk(&mut self, tls: &mut Tls, id: u64, data: &[u8]) -> io::Result<()> {
        let Some(f) = self.incoming.get_mut(&id) else {
            return Ok(());
        };
        let too_big = f.received + data.len() as u64 > f.size;
        let written = if too_big {
            Err(io::Error::other("more data than announced"))
        } else {
            f.file.write_all(data)
        };
        if let Err(e) = written {
            let f = self.incoming.remove(&id).expect("exists");
            drop(f.file);
            let _ = fs::remove_file(&f.part);
            self.update(
                id,
                true,
                &f.name,
                f.size,
                f.received,
                TransferState::Failed(e.to_string()),
            );
            return self.send(
                tls,
                &Msg::FileCancel {
                    id,
                    reason: e.to_string(),
                },
            );
        }
        f.hasher.update(data);
        f.received += data.len() as u64;
        if f.last_progress.elapsed() > PROGRESS_EVERY {
            f.last_progress = Instant::now();
            let (name, size, got) = (f.name.clone(), f.size, f.received);
            self.update(id, true, &name, size, got, TransferState::Running);
        }
        Ok(())
    }

    fn on_done(&mut self, tls: &mut Tls, id: u64, sha: &str) -> io::Result<()> {
        let Some(f) = self.incoming.remove(&id) else {
            return Ok(());
        };
        let InFile {
            name,
            size,
            received,
            file,
            part,
            hasher,
            ..
        } = f;
        let ok = received == size && hex(hasher.finish().as_ref()) == sha;
        let (shared, peer) = (self.shared.clone(), self.peer.clone());
        let saved = self.stay_alive(tls, || {
            file.sync_all()?;
            drop(file);
            if !ok {
                return Err(io::Error::other("the file was damaged on the way"));
            }
            let dir = part.parent().map_or_default(PathBuf::from);
            let mut saved = shared
                .saved
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            saved.keep((&peer, id, sha), &part, &dir, &name)
        })?;
        match saved {
            Ok(dest) => {
                self.update(id, true, &name, size, size, TransferState::Done(dest));
                self.send(tls, &Msg::FileSaved { id })
            }
            Err(e) => {
                let _ = fs::remove_file(&part);
                self.update(
                    id,
                    true,
                    &name,
                    size,
                    received,
                    TransferState::Failed(e.to_string()),
                );
                self.send(
                    tls,
                    &Msg::FileCancel {
                        id,
                        reason: e.to_string(),
                    },
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVE: InputEv = InputEv::Move { x: 5, y: 5 };

    /// The network stands still for some seconds while the mouse moves on: the release of a
    /// button among the moves was thrown away, and the other computer went on dragging.
    #[test]
    fn a_release_survives_a_queue_full_of_moves() {
        let input = Arc::new(Mutex::new(Vec::new()));
        let tx = LinkTx {
            tx: std::sync::mpsc::channel().0,
            wake: std::sync::mpsc::sync_channel(1).0,
            input: input.clone(),
        };
        let up = InputEv::Button { b: 1, down: false };
        tx.send_input([up]);
        for _ in 0..3 * MAX_WAITING {
            tx.send_input([MOVE]);
        }
        let waiting = coalesce(std::mem::take(&mut *input.lock().unwrap()));
        assert_eq!(waiting, [up, MOVE]);
    }

    #[test]
    fn a_device_that_never_had_the_mouse_cant_take_the_clipboard() {
        // T-146: "I give the mouse back" from a device that never had it sends nothing.
        let mut m = MouseState::default();
        let r = m.received(&[InputEv::Leave]);
        assert_eq!(
            r,
            Received {
                changed: None,
                gave_back: false
            }
        );
        // Nor can it put things on our clipboard by claiming its mouse came along.
        assert!(!m.clipboard_may_follow());
    }

    #[test]
    fn the_clipboard_follows_a_real_crossing_both_ways() {
        let mut m = MouseState::default();
        // Its mouse comes here: control starts, its clipboard may come along.
        let r = m.received(&[MOVE, MOVE]);
        assert_eq!(r.changed, Some(true));
        assert!(!r.gave_back && m.clipboard_may_follow());
        // Moving to another of its monitors lets go and takes it again at once: still
        // here, nothing changes and no clipboard goes.
        let r = m.received(&[InputEv::Leave, MOVE]);
        assert_eq!(
            r,
            Received {
                changed: None,
                gave_back: false
            }
        );
        // It gives the mouse back: control ends and our clipboard goes to it.
        let r = m.received(&[MOVE, InputEv::Leave]);
        assert_eq!(
            r,
            Received {
                changed: Some(false),
                gave_back: true
            }
        );
        assert!(!m.clipboard_may_follow());
        // In and straight out again in one message still counts as having had it.
        let r = m.received(&[MOVE, InputEv::Leave]);
        assert_eq!(
            r,
            Received {
                changed: None,
                gave_back: true
            }
        );

        // Our mouse goes there: its clipboard may come back to us while it's there and
        // just after it comes home, not any time later.
        let mut ours = MouseState::default();
        ours.sending(&[MOVE]);
        assert!(ours.clipboard_may_follow());
        ours.sending(&[InputEv::Leave]);
        assert!(ours.clipboard_may_follow());
        if let Some(then) = Instant::now().checked_sub(FOLLOW_GRACE) {
            ours.ours_back = Some(then);
            assert!(!ours.clipboard_may_follow());
        }
        // A Leave without having been there doesn't open the window either.
        let mut never = MouseState::default();
        never.sending(&[InputEv::Leave]);
        assert!(!never.clipboard_may_follow());
    }

    #[test]
    fn strangers_say_little() {
        let board = wire::encode_msg(&Msg::SyncDoc {
            doc: "tasks".into(),
            data: "x".repeat(wire::MAX_STRANGER_FRAME),
        });
        // A big message is dropped piece by piece, and what comes after it still works.
        let mut i = Intake::default();
        let mut buf = Vec::new();
        for piece in board.chunks(10_000) {
            buf.extend_from_slice(piece);
            assert_eq!(i.next(&mut buf, false), Ok(None));
            assert!(buf.len() < 10, "kept {} bytes", buf.len());
        }
        buf.extend(wire::encode_msg(&Msg::Ping));
        assert_eq!(i.next(&mut buf, false), Ok(Some(Frame::Msg(Msg::Ping))));
        // A paired device may send it.
        let mut buf = board;
        assert!(Intake::default().next(&mut buf, true).unwrap().is_some());

        // Chatting on without pairing ends the link; a paired device can go on.
        for trusted in [false, true] {
            let mut i = Intake::default();
            let ok = (0..=MAX_STRANGER_MESSAGES)
                .all(|_| i.next(&mut wire::encode_msg(&Msg::Ping), trusted).is_ok());
            assert_eq!(ok, trusted);
        }
    }

    #[test]
    fn coalesce_keeps_the_last_of_each_run_of_moves() {
        let m = |x| InputEv::Move { x, y: 0 };
        let click = InputEv::Button { b: 1, down: true };
        assert_eq!(
            coalesce(vec![m(1), m(2), m(3), click, m(4), m(5)]),
            vec![m(3), click, m(5)]
        );
        assert_eq!(coalesce(Vec::new()), [] as [wire::InputEv; 0]);
    }
}
