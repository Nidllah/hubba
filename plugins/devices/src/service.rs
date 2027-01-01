//! The network service: runs in the background while the window is open.
//!
//! Threads:
//! - **core** (this file, [`Core`]): owns all state and decisions (pairing, who is
//!   connected, clipboard, the transfer list). Everything else talks to it through one
//!   channel of [`Event`]s, so there are no locks around the interesting state.
//! - **discovery**: broadcasts "here I am" on UDP and listens for others.
//! - **listener**: accepts incoming TCP connections and starts a link thread for each.
//! - **links** (`link.rs`): one per connected device.
//! - **clipboard** (`clip.rs`): watches the local clipboard and sets it when another
//!   device copies.
//!
//! None of them runs without a reason (T-83): each sleeps until a socket, another thread
//! or its next real deadline wakes it, never to look whether there is something to do.
//!
//! The UI reads a [`Status`] snapshot (behind a mutex, held only briefly) and sends
//! [`Command`]s. When the plugin is switched off, the app drops the [`Service`] (see
//! `Plugin::switched_off`), which stops everything. As a backstop (e.g. the plugin
//! crashed), the core also shuts down when `refresh` hasn't been called for
//! [`HEARTBEAT_TIMEOUT`]; the window calls it at least once a minute.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use hubba_core::chat::{Ask, ChatHub, Post, ALL};
use hubba_core::sync::{hash64, SyncHub};
use hubba_core::time::now_unix;
use hubba_core::{egui, JsonStore, PluginContext};

use crate::battery::{self, Battery};
use crate::browse;
use crate::clip::{self, ClipReq};
use crate::commands::{self, Run};
use crate::crypto::{
    pair_commit, pair_nonce, pairing_code, unhex, Identity, IdentityFile, TlsConfigs,
};
use crate::desk::Desk;
use crate::guard::{AskGuard, Strangers, PAUSE};
use crate::input::layout::Rect;
use crate::input::{self, InputIn};
use crate::link::{self, LinkCmd, LinkTx};
use crate::links;
use crate::model::{
    now_ms, Access, Action, BrowseResult, BrowseResults, CommandResult, Outbox, PairedDevice,
    Script, Settings, Snapshot, SnapshotDevice, SnapshotNetwork, SnapshotTransfer, Unfinished,
    WaitingFile,
};
use crate::net::{Gate, Kind, KnownNetwork, Network, Use, Watch};
use crate::notify;
use crate::wait::{Waiter, Watched};
use crate::wire::{self, Announce, Msg, Screen, ScriptInfo};

// ---------------------------------------------------------------------------------------
// Shared between threads

pub struct Shared {
    stop: AtomicBool,
    pub identity: Identity,
    pub tls: TlsConfigs,
    pub events: Sender<Event>,
    /// The app called `refresh` since the core last looked (see [`Silence`]).
    heartbeat: AtomicBool,
    /// Discovery should announce now (see [`Shared::rescan`]).
    rescan: AtomicBool,
    /// What the listener and discovery sleep on.
    listener: Arc<Waiter>,
    discovery: Arc<Waiter>,
    /// Paired devices that may control the mouse and keyboard here.
    controllers: RwLock<HashSet<String>>,
    /// Mouse and keyboard events from other devices, straight to the input thread.
    pub input: Sender<InputIn>,
    paired: RwLock<HashSet<String>>,
    /// Devices being paired that our user already said yes to (see
    /// [`Shared::is_trusted`]).
    confirmed: RwLock<HashSet<String>>,
    /// Where paired devices were last reached: strangers can't keep these out.
    known_ips: RwLock<HashSet<IpAddr>>,
    /// Connections from devices that haven't proven they're paired.
    strangers: Arc<Strangers>,
    /// Which networks we may use at all (T-152).
    pub gate: Gate,
    /// The [`Gate::version`] the listener has caught up with.
    listening: AtomicU64,
    /// The network whose question the person has seen in the window.
    question_seen: Mutex<String>,
    /// Paired devices that may add files to this computer's folders.
    adders: RwLock<HashSet<String>>,
    /// Files we asked a device for, to put in a folder here.
    expected: Mutex<Expected>,
    /// Files that arrived lately.
    pub saved: Mutex<Saved>,
    /// Never shown to, or written by, other devices: hubba's own data (it holds this
    /// computer's private key) and the system's live views (see `browse`).
    blocked: Vec<PathBuf>,
    download_dir: RwLock<PathBuf>,
    name: RwLock<String>,
    counter: AtomicU64,
    port: AtomicU16,
    /// We take synced data of any size (see `docs`). Tests switch it off to be an older
    /// hubba.
    pub docs: AtomicBool,
}

/// Files that arrived lately, for when the other side never heard that (the connection
/// broke) and sends one again: (device, transfer, its SHA-256, where it is).
#[derive(Default)]
pub struct Saved(VecDeque<(String, u64, String, PathBuf)>);

impl Saved {
    /// Give the complete file `part` its place in `dir`, called `name` or "name (2)". One
    /// that is there already from the same transfer is not saved twice.
    pub fn keep(
        &mut self,
        (device, transfer, sha): (&str, u64, &str),
        part: &Path,
        dir: &Path,
        name: &str,
    ) -> std::io::Result<PathBuf> {
        let size = std::fs::metadata(part)?.len();
        let again = self.0.iter().find(|(d, t, hash, at)| {
            (d.as_str(), *t, hash.as_str()) == (device, transfer, sha)
                && at.parent() == Some(dir)
                && std::fs::metadata(at).is_ok_and(|m| m.len() == size)
        });
        if let Some((.., at)) = again {
            std::fs::remove_file(part)?;
            return Ok(at.clone());
        }
        let at = crate::model::unique_path(dir, name);
        std::fs::rename(part, &at)?;
        let file = (device.to_owned(), transfer, sha.to_owned(), at.clone());
        self.0.push_back(file);
        if self.0.len() > 100 {
            self.0.pop_front();
        }
        Ok(at)
    }
}

/// Files asked for into a folder here, until they have come. Devices send one file at a
/// time, so the last of many may start hours later.
#[derive(Default)]
struct Expected(Vec<ExpectedFile>);

struct ExpectedFile {
    device: String,
    name: String,
    folder: String,
    /// When its device last sent something (or when we asked).
    since: Instant,
    /// Known once it is offered. A broken transfer is offered again with the same number,
    /// and must go on in the same folder.
    transfer: Option<u64>,
}

impl Expected {
    fn ask(&mut self, device: &str, name: &str, folder: String, now: Instant) {
        self.forget_old(now);
        self.0.push(ExpectedFile {
            device: device.to_owned(),
            name: name.to_owned(),
            folder,
            since: now,
            transfer: None,
        });
        let extra = self.0.len().saturating_sub(1000);
        self.0.drain(..extra);
    }

    fn forget_old(&mut self, now: Instant) {
        self.0
            .retain(|x| x.transfer.is_some() || now.duration_since(x.since) < EXPECT_FOR);
    }

    fn offered(&mut self, device: &str, name: &str, id: u64, now: Instant) -> Option<String> {
        self.forget_old(now);
        let first = |fits: &dyn Fn(&ExpectedFile) -> bool| {
            let mut all = self.0.iter();
            all.position(|x| x.device == device && fits(x))
        };
        let i = first(&|x| x.transfer == Some(id))
            .or_else(|| first(&|x| x.transfer.is_none() && x.name == name))?;
        let file = &mut self.0[i];
        file.transfer = Some(id);
        let folder = file.folder.clone();
        self.moved_on(device, id, false, now);
        Some(folder)
    }

    fn moved_on(&mut self, device: &str, id: u64, ended: bool, now: Instant) {
        self.forget_old(now);
        if ended {
            self.0
                .retain(|x| x.device != device || x.transfer != Some(id));
        }
        for x in self.0.iter_mut().filter(|x| x.device == device) {
            x.since = now;
        }
    }
}

impl Shared {
    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// End every thread. They sleep until there is something to do, so wake them all.
    /// (The clipboard thread ends when the core does, and the links when it closes them.)
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.listener.wake();
        self.discovery.wake();
        let _ = self.input.send(InputIn::Stop);
        let _ = self.events.send(Event::Look);
    }

    /// Ask discovery to announce now.
    fn rescan(&self) {
        self.rescan.store(true, Ordering::Relaxed);
        self.discovery.wake();
    }

    pub fn is_paired(&self, id: &str) -> bool {
        self.paired.read().is_ok_and(|p| p.contains(id))
    }

    /// Paired, or our user said yes and the other side's yes may already be on its way
    /// (with everything a paired device sends right behind it).
    pub fn is_trusted(&self, id: &str) -> bool {
        self.is_paired(id) || self.confirmed.read().is_ok_and(|c| c.contains(id))
    }

    /// How we introduce ourselves on a link.
    pub fn hello(&self) -> Msg {
        let port = self.port.load(Ordering::Relaxed);
        Msg::Hello {
            name: self.my_name(),
            proto: wire::PROTOCOL,
            app: wire::app_version(),
            port: (port != 0).then_some(port),
            docs: self.docs.load(Ordering::Relaxed),
        }
    }

    pub fn download_dir(&self) -> PathBuf {
        self.download_dir.read().map_or_default(|d| d.clone())
    }

    /// A paired device may control the mouse and keyboard here.
    pub fn may_control(&self, id: &str) -> bool {
        self.controllers.read().is_ok_and(|c| c.contains(id))
    }

    /// A paired device may add files to this computer's folders.
    pub fn may_add(&self, id: &str) -> bool {
        self.adders.read().is_ok_and(|a| a.contains(id))
    }

    /// We asked device `id` for a file called `name`, to put it in `folder` here.
    pub fn expect_file(&self, id: &str, name: &str, folder: String) {
        if let Ok(mut e) = self.expected.lock() {
            e.ask(id, name, folder, Instant::now());
        }
    }

    /// Where a file called `name` that device `id` offers as `transfer` goes, if we asked
    /// for it into a folder (see [`Shared::expect_file`]).
    pub fn expected_folder(&self, id: &str, name: &str, transfer: u64) -> Option<String> {
        let mut e = self.expected.lock().ok()?;
        e.offered(id, name, transfer, Instant::now())
    }

    /// Something happened to a file coming from device `id`: `ended` if that was the last
    /// of it. The others we asked for are waiting for their turn.
    pub fn file_moved_on(&self, id: &str, transfer: u64, ended: bool) {
        if let Ok(mut e) = self.expected.lock() {
            e.moved_on(id, transfer, ended, Instant::now());
        }
    }

    /// What other devices may reach on this computer.
    pub fn access(&self) -> browse::Access {
        browse::Access::new(browse::shared_roots(), &self.blocked)
    }

    pub fn my_name(&self) -> String {
        self.name.read().map_or_default(|n| n.clone())
    }

    pub fn next_id(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::Relaxed)
    }

    fn announce(&self) -> Announce {
        Announce {
            hubba: 1,
            id: self.identity.fingerprint.clone(),
            name: self.my_name(),
            port: self.port.load(Ordering::Relaxed),
        }
    }
}

// ---------------------------------------------------------------------------------------
// Messages to the core

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TransferKey {
    pub peer: String,
    pub tid: u64,
    /// `true` for files coming to this computer.
    pub incoming: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TransferState {
    /// Waiting for the other device (to connect, or to answer).
    Waiting,
    Running,
    Done(PathBuf),
    Failed(String),
    Cancelled,
}

impl TransferState {
    pub fn finished(&self) -> bool {
        matches!(
            self,
            TransferState::Done(_) | TransferState::Failed(_) | TransferState::Cancelled
        )
    }
}

pub struct TransferUpdate {
    pub key: TransferKey,
    pub name: String,
    pub size: u64,
    pub done: u64,
    pub state: TransferState,
}

/// A plugin's data (`doc`, as in [`SyncHub`]) that a paired device doesn't get.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct NotSynced {
    /// The device's id.
    peer: String,
    doc: String,
    why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    /// Its hubba is older, and only takes small documents.
    OldHubba,
    /// Over [`wire::MAX_DOC`].
    TooBig,
    /// It said it can't take it.
    Refused,
}

/// The two ends of a connection.
#[derive(Clone, Copy, Debug)]
pub struct Ends {
    /// The other side's address.
    pub addr: SocketAddr,
    /// Our own.
    pub local: Option<IpAddr>,
}

pub enum Event {
    /// Files may have changed (an agent's request), or it is time to stop.
    Look,
    Up {
        conn: u64,
        peer: String,
        hello: wire::PeerHello,
        ends: Ends,
        /// We made the connection (rather than accepted it).
        outgoing: bool,
        tx: LinkTx,
    },
    Down {
        conn: u64,
        peer: String,
    },
    ConnectFailed {
        addr: SocketAddr,
        expect: Option<String>,
    },
    Msg {
        peer: String,
        msg: Msg,
    },
    /// A plugin's synced data arrived from a paired device (see `docs`).
    Doc {
        peer: String,
        doc: String,
        hash: u64,
        data: String,
    },
    Transfer(TransferUpdate),
    /// A file is being received into this folder.
    ReceivingIn(PathBuf),
    Seen(Announce, IpAddr),
    Clipboard(String),
    /// The local clipboard, read because the user asked to send it to one device.
    ClipboardFor(String, String),
    /// The mouse went over to this device, or came back from it: send it our
    /// clipboard (read by the clipboard thread, then [`Event::ClipboardFollows`]).
    /// Only sent by this computer's own mouse watcher, and by a link when the device
    /// that really had the mouse here gave it back (see `link`).
    MouseCrossed(String),
    /// A paired device started (`true`) or stopped controlling this computer's mouse
    /// and keyboard.
    Controlled {
        peer: String,
        on: bool,
    },
    /// "Stop" was pressed on the bar: the device controlling this computer may not
    /// anymore.
    StopControl,
    /// The local clipboard, read because the mouse crossed to or from this device.
    ClipboardFollows(String, String),
    Problem(String),
    Cmd(Command),
    /// A plugin published new data to sync ([`hubba_core::sync::SyncHub::on_publish`]).
    SyncChanged,
    /// A chat with the assistant has something for another device ([`ChatHub::carry`]).
    Chat(Post),
    /// This computer's network addresses changed (wifi back on, another network): links
    /// may be dead without knowing it, and devices that were out of reach may be back.
    NetworkChanged {
        /// The addresses that went away (none if only new ones came).
        lost: Vec<Ipv4Addr>,
    },
    /// A device that isn't paired (anymore) talks to us as if it is.
    ThinksPaired {
        peer: String,
    },
    /// The networks this computer is on now (T-152).
    Networks(Vec<Network>),
    /// The listener opened or closed its port.
    Listening,
    /// A folder on this computer, listed for the Files page ([`Command::BrowseHere`]).
    /// `asked`: the path that was asked for (typed, perhaps).
    HereListed {
        asked: String,
        listing: Listing,
    },
    /// A command another device asked for has finished here.
    RanCommand {
        peer: String,
        id: u64,
        result: Result<String, String>,
    },
}

/// What the UI (or an agent, via the outbox) can ask for.
#[derive(Clone, Debug)]
pub enum Command {
    Pair(String),
    AcceptPair(String),
    RejectPair(String),
    Unpair(String),
    /// The device is lost or stolen: unpair it here, tell all other paired devices to
    /// forget it too, and keep it out until it is paired again with the code.
    ForgetLost(String),
    SendFiles(String, Vec<PathBuf>),
    SendText(String, String),
    /// Send what's on this computer's clipboard now to one device.
    SendClipboard(String),
    Cancel(TransferKey),
    SetClipboardSync(bool),
    /// Show a notification when a file or a sent clipboard arrives.
    SetNotifyOnReceive(bool),
    /// Turn task sync with one paired device on or off.
    SetSyncTasks(String, bool),
    SetName(String),
    SetDownloadDir(String),
    /// Connect to an address typed by the user ("192.168.1.20" or "host:port").
    ConnectTo(String),
    ClearFinished,
    Rescan,
    /// The person's answer: this network (its id) is theirs, or hubba stays hidden
    /// there. Only the person can say yes, never an agent.
    TrustNetwork(String, bool),
    /// Run a command on a paired device.
    RunOn(String, Run),
    /// Replace this computer's own scripts.
    SetScripts(Vec<Script>),
    /// Open a web link in a paired device's browser.
    OpenLink(String, String),
    /// Let one paired device do something on this computer (or not). Only the person
    /// can change this, never an agent.
    SetAccess(String, Access, bool),
    /// Put a device's screen at (x, y) next to this computer's monitors.
    PlaceScreen(String, i32, i32),
    /// Put a device (this computer too) with its desktop's top-left corner here, in
    /// desk pixels (see `desk`).
    PlaceOnDesk(String, i32, i32),
    /// Let a paired device browse this computer's shared folders (or not).
    SetBrowseFiles(String, bool),
    /// Let a paired device add files to this computer's folders (or not).
    SetAddFiles(String, bool),
    /// Remember how much of the Files page this computer's side takes for a device
    /// (None: half and half).
    SetFilesSplit(String, Option<f32>),
    /// Send files into a folder on a paired device (a path as in `Browse`).
    SendFilesTo(String, Vec<PathBuf>, String),
    /// List a folder on a paired device. `request`: an agent's request number, to
    /// write the answer to `browse.json`.
    Browse {
        device: String,
        path: String,
        request: Option<u64>,
    },
    /// Ask a paired device to send one of its shared files here.
    Fetch(String, String),
    /// Ask a paired device for one of its files, to put it in a folder here (a path
    /// as in `Browse`, on this computer).
    FetchInto(String, String, String),
    /// List a folder on this computer for the Files page (a path as in `Browse`, or as
    /// typed: "/home/me", "C:\Users", "~").
    BrowseHere(String),
    /// Copy files from this computer (paths as in `Browse`, on this computer) into a
    /// folder on a paired device ("": its download folder).
    SendHereTo(String, Vec<String>, String),
    /// An agent asked for something that can't be done (e.g. an unknown command).
    Nothing,
}

// ---------------------------------------------------------------------------------------
// What the UI shows

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Pairing {
    #[default]
    None,
    /// We asked. `code` is empty until both sides' random numbers are in; then both
    /// users compare it and confirm. `confirmed`: our user already did.
    Outgoing { code: String, confirmed: bool },
    /// They asked; our user must compare the code and confirm or cancel.
    Incoming { code: String, confirmed: bool },
}

#[derive(Clone, Debug, Default)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub address: String,
    pub last_seen: i64,
    pub pairing: Pairing,
    /// The person said it is lost or stolen (when), here or on another paired device.
    pub forgotten_at: Option<i64>,
    /// It lets us run commands on it (None: it hasn't said, e.g. an older version).
    pub commands_allowed: Option<bool>,
    /// Its own scripts we can run there.
    pub scripts: Vec<ScriptInfo>,
    /// It opens links we send (None: it hasn't said, e.g. an older version).
    pub links_allowed: Option<bool>,
    /// Its screen, if it lets us control its mouse and keyboard.
    pub screen: Option<Screen>,
    /// Its battery (None: it has none, isn't connected, or is an older version).
    pub battery: Option<Battery>,
    /// It lets us browse its shared folders (None: it hasn't said, e.g. an older
    /// version).
    pub files_browsable: Option<bool>,
    /// It lets us add files to its folders.
    pub files_addable: bool,
    /// We let it control our mouse and keyboard / run commands / open links / use the
    /// assistant here.
    pub controls_mine: bool,
    pub runs_mine: bool,
    pub opens_mine: bool,
    pub chats_mine: bool,
    /// It can send its mouse to other devices (None: it hasn't said, e.g. an older
    /// version). `Some(false)`: a Steam Deck or Wayland, receive only.
    pub sends_input: Option<bool>,
    /// We let it browse our files / add files here.
    pub browses_mine: bool,
    pub adds_mine: bool,
    /// This computer's share of the Files page with this device (0.5 = half).
    pub files_split: f32,
    /// Tasks are kept the same with this device (paired devices only).
    pub sync_tasks: bool,
    /// Its hubba version, e.g. "0.2.6" (empty while not connected).
    pub app: String,
    /// How its version compares to ours.
    pub compat: Compat,
}

/// How another device's hubba version compares to ours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compat {
    /// Same version, or we don't know (not connected).
    #[default]
    Same,
    /// Older, but it speaks our protocol: what both have works, new things may not.
    Older,
    /// Newer, same protocol.
    Newer,
    /// It speaks an older protocol: update hubba there.
    TooOld,
    /// It speaks a newer protocol: update hubba here.
    TooNew,
}

impl Compat {
    pub fn of(proto: u32, app: &str) -> Compat {
        use std::cmp::Ordering::{Equal, Greater, Less};
        match proto.cmp(&wire::PROTOCOL) {
            Less => return Compat::TooOld,
            Greater => return Compat::TooNew,
            Equal => {}
        }
        // Versions from before 0.2 had no release number in the hello ("0.1.0").
        let theirs = wire::build_of(app).unwrap_or(0);
        match wire::build_of(&wire::app_version()) {
            Some(mine) if mine > 0 && theirs < mine => Compat::Older,
            Some(mine) if mine > 0 && theirs > mine => Compat::Newer,
            _ => Compat::Same,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Compat::Same => "same",
            Compat::Older => "older",
            Compat::Newer => "newer",
            Compat::TooOld => "too_old",
            Compat::TooNew => "too_new",
        }
    }
}

#[derive(Clone, Debug)]
pub struct TransferView {
    pub key: TransferKey,
    pub name: String,
    pub peer_name: String,
    pub size: u64,
    pub done: u64,
    pub state: TransferState,
    pub finished_at: i64,
    /// The file being sent (None: it comes to us).
    #[cfg(feature = "phone")]
    pub path: Option<PathBuf>,
    started: Instant,
    start_done: u64,
}

impl TransferView {
    /// Bytes per second since the transfer (re)started.
    pub fn speed(&self) -> f64 {
        let secs = self.started.elapsed().as_secs_f64();
        if secs < 0.5 {
            0.0
        } else {
            (self.done.saturating_sub(self.start_done)) as f64 / secs
        }
    }
}

/// A network for the page (see [`crate::net`]).
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkView {
    pub id: String,
    pub label: String,
    /// The system gave it a name (otherwise `label` describes it).
    pub named: bool,
    pub kind: Option<Kind>,
    pub router: Option<Ipv4Addr>,
    /// This computer is on it now.
    pub here: bool,
    /// The person should say whether it is theirs.
    pub ask: bool,
    pub trusted: Option<bool>,
    /// When they said so.
    pub since: i64,
    pub last_seen: i64,
}

/// Where this computer is now, in one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    /// A network the person hasn't answered about.
    New,
    /// Only networks they don't trust: hubba is hiding.
    NotTrusted,
    Trusted,
}

impl NetworkView {
    /// To use in a sentence: `“Cafe Guest”` or `the network with router 10.0.0.1`.
    pub fn in_words(&self) -> String {
        match (self.named, self.router) {
            (true, _) => format!("“{}”", self.label),
            (false, Some(r)) => format!("the network with router {r}"),
            (false, None) => "this network without a router".into(),
        }
    }
}

impl Status {
    /// Where this computer is, and the network that says so. None: on no network (or
    /// it isn't known yet).
    pub fn whereabouts(&self) -> Option<(Whereabouts, &NetworkView)> {
        let here = || self.networks.iter().filter(|n| n.here);
        if let Some(n) = here().find(|n| n.ask) {
            return Some((Whereabouts::New, n));
        }
        if let Some(n) = here().find(|n| n.trusted == Some(true)) {
            return Some((Whereabouts::Trusted, n));
        }
        here()
            .find(|n| n.trusted == Some(false))
            .map(|n| (Whereabouts::NotTrusted, n))
    }
}

/// A short message for the user ("Desktop declined pairing").
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Unix time.
    pub at: i64,
    pub text: String,
    /// The id of the paired device it is about, if it is about one.
    pub about: Option<String>,
}

/// The last link that couldn't be opened on another device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FailedLink {
    /// How many there have been: a new number is a new failure.
    pub count: u64,
    pub device: String,
    /// As it was typed.
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub running: bool,
    pub my_name: String,
    pub my_id: String,
    pub port: u16,
    pub clipboard_sync: bool,
    pub notify_on_receive: bool,
    pub download_dir: PathBuf,
    pub devices: Vec<DeviceView>,
    pub transfers: Vec<TransferView>,
    /// Problems worth showing (port taken, clipboard not available…), newest last.
    pub problems: Vec<String>,
    /// The first of them say what isn't synced with a paired device: this many.
    pub not_synced: usize,
    /// Short messages for the user ("Desktop declined pairing"), newest last.
    pub notices: Vec<Notice>,
    pub failed_link: FailedLink,
    /// Last clipboard text that came from another device: that notice, for the page.
    pub last_clipboard_from: Option<Notice>,
    /// The paired device controlling this computer's mouse and keyboard right now
    /// (its id and name).
    pub controlled_by: Option<(String, String)>,
    /// The networks this computer is on, then others it has been on.
    pub networks: Vec<NetworkView>,
    /// Where all the devices' screens sit (the same on every paired device).
    pub desk: Desk,
    pub scripts: Vec<Script>,
    /// This computer has an assistant that other devices may be let use.
    pub assistant: bool,
    /// This computer's battery (None: it has none).
    pub battery: Option<Battery>,
    /// The folder listing shown on the Files page, per device.
    pub listings: HashMap<String, Listing>,
    /// The folder on this computer shown on the Files page.
    pub here: Listing,
}

/// An agent's request (from `outbox.json`) as a command.
fn action_command(a: Action) -> Command {
    match a {
        Action::SendClipboard { device_id } => Command::SendClipboard(device_id),
        Action::Pair { device_id } => Command::Pair(device_id),
        Action::RejectPair { device_id } => Command::RejectPair(device_id),
        Action::Unpair { device_id } => Command::Unpair(device_id),
        Action::ForgetLost { device_id } => Command::ForgetLost(device_id),
        Action::SetName { name } => Command::SetName(name),
        Action::SetDownloadDir { dir } => Command::SetDownloadDir(dir),
        Action::SetClipboardSync { on } => Command::SetClipboardSync(on),
        Action::SetNotifyOnReceive { on } => Command::SetNotifyOnReceive(on),
        Action::SetSyncTasks { device_id, on } => Command::SetSyncTasks(device_id, on),
        Action::ConnectTo { address } => Command::ConnectTo(address),
        Action::Rescan => Command::Rescan,
        Action::Cancel {
            device_id,
            tid,
            incoming,
        } => Command::Cancel(TransferKey {
            peer: device_id,
            tid,
            incoming,
        }),
        Action::ClearFinished => Command::ClearFinished,
        Action::HideNetwork { network } => Command::TrustNetwork(network, false),
        Action::RunCommand { device_id, command } => match Run::parse(&command) {
            Some(r) => Command::RunOn(device_id, r),
            None => Command::Nothing,
        },
        Action::OpenLink { device_id, url } => Command::OpenLink(device_id, url),
        Action::PlaceScreen { device_id, x, y } => Command::PlaceScreen(device_id, x, y),
        Action::SetScripts { scripts } => Command::SetScripts(scripts),
        Action::StopFileBrowsing { device_id } => Command::SetBrowseFiles(device_id, false),
        Action::Browse {
            device_id,
            path,
            request,
        } => Command::Browse {
            device: device_id,
            path,
            request: Some(request),
        },
        Action::Fetch { device_id, path } => Command::Fetch(device_id, path),
        Action::SendFileTo {
            device_id,
            file,
            folder,
        } => Command::SendFilesTo(device_id, vec![file.into()], folder),
    }
}

fn snapshot_device(d: &DeviceView) -> SnapshotDevice {
    let (pairing, code) = match &d.pairing {
        Pairing::None => ("", String::new()),
        Pairing::Outgoing { code, .. } => ("outgoing", code.clone()),
        Pairing::Incoming { code, .. } => ("incoming", code.clone()),
    };
    SnapshotDevice {
        id: d.id.clone(),
        name: d.name.clone(),
        paired: d.paired,
        connected: d.connected,
        address: d.address.clone(),
        pairing: pairing.into(),
        pairing_code: code,
        commands_allowed: d.commands_allowed,
        scripts: d.scripts.clone(),
        links_allowed: d.links_allowed,
        screen: d.screen,
        battery: d.battery,
        files_browsable: d.files_browsable,
        files_addable: d.files_addable,
        app_version: d.app.clone(),
        version_compat: if d.connected {
            d.compat.as_str().into()
        } else {
            String::new()
        },
    }
}

fn snapshot_network(n: &NetworkView) -> SnapshotNetwork {
    SnapshotNetwork {
        id: n.id.clone(),
        name: n.label.clone(),
        router: n.router.map(|r| r.to_string()),
        connected: n.here,
        state: match n.trusted {
            Some(true) => "trusted",
            Some(false) => "not_trusted",
            None => "new",
        }
        .into(),
    }
}

fn snapshot_transfer(t: &TransferView) -> SnapshotTransfer {
    let (state, detail) = match &t.state {
        TransferState::Waiting => ("waiting", String::new()),
        TransferState::Running => ("running", String::new()),
        TransferState::Done(p) => ("done", p.to_string_lossy().into_owned()),
        TransferState::Failed(e) => ("failed", e.clone()),
        TransferState::Cancelled => ("cancelled", String::new()),
    };
    SnapshotTransfer {
        device_id: t.key.peer.clone(),
        device: t.peer_name.clone(),
        tid: t.key.tid,
        incoming: t.key.incoming,
        name: t.name.clone(),
        size: t.size,
        // Progress changes constantly; round it so status.json isn't rewritten per chunk.
        done: if t.state == TransferState::Running {
            t.done / (1 << 20) * (1 << 20)
        } else {
            t.done
        },
        state: state.into(),
        detail,
    }
}

// ---------------------------------------------------------------------------------------
// Starting and stopping

pub struct Service {
    shared: Arc<Shared>,
    status: Arc<Mutex<Status>>,
    repaint: Arc<Mutex<Option<egui::Context>>>,
}

impl Service {
    pub fn start(ctx: &PluginContext) -> Result<Self, String> {
        let mut id_store: JsonStore<IdentityFile> = ctx.store(crate::ID, "identity.json").private();
        // Certain about what is there first: with a new identity, every other device would
        // have to be paired again.
        let _turn = id_store
            .hold()
            .map_err(|e| format!("Can't read who this computer is: {e}"))?;
        let identity = match Identity::from_file(id_store.get()) {
            Some(id) => id,
            None => {
                let id = Identity::generate()?;
                id_store.update(|f| *f = id.to_file());
                id
            }
        };
        let tls = TlsConfigs::new(&identity)?;
        let settings: JsonStore<Settings> = ctx.store(crate::ID, "devices.json");
        let (events, rx) = mpsc::channel();
        let (input, input_rx) = mpsc::channel();
        let hub = ctx.sync_hub();
        hub.set_device_name(&settings.get().display_name());
        let wake = events.clone();
        hub.on_publish(move || {
            let _ = wake.send(Event::SyncChanged);
        });
        let chats = ctx.chats();
        let post = events.clone();
        chats.carry(move |p| {
            let _ = post.send(Event::Chat(p));
        });
        let waiter = || Waiter::new().map_err(|e| format!("Can't wait for the network: {e}"));
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            identity,
            tls,
            events,
            heartbeat: AtomicBool::new(true),
            rescan: AtomicBool::new(false),
            listener: waiter()?,
            discovery: waiter()?,
            controllers: RwLock::new(allowed(settings.get(), Access::Control)),
            input,
            paired: RwLock::new(settings.get().paired.iter().map(|d| d.id.clone()).collect()),
            confirmed: RwLock::default(),
            known_ips: RwLock::new(known_ips(settings.get())),
            strangers: Arc::default(),
            // Tests only talk to this computer itself.
            gate: if cfg!(test) {
                Gate::everything()
            } else {
                Gate::default()
            },
            listening: AtomicU64::new(u64::MAX),
            question_seen: Mutex::default(),
            adders: RwLock::new(adders(settings.get())),
            expected: Mutex::default(),
            saved: Mutex::default(),
            blocked: {
                let mut b = browse::system_blocked();
                b.push(ctx.data_dir().to_path_buf());
                b
            },
            download_dir: RwLock::new(settings.get().download_dir()),
            name: RwLock::new(settings.get().display_name()),
            counter: AtomicU64::new(initial_counter()),
            port: AtomicU16::new(0),
            docs: AtomicBool::new(true),
        });
        let (listener, discover) = (shared.listener.clone(), shared.discovery.clone());
        shared.gate.on_change(move || {
            listener.wake();
            discover.wake();
        });
        let status = Arc::new(Mutex::new(Status::default()));
        let repaint = Arc::new(Mutex::new(None));

        let s = shared.clone();
        spawn("hubba-listen", move || listen(s));
        let s = shared.clone();
        spawn("hubba-discover", move || discovery(s));
        let (clip_tx, clip_rx) = mpsc::channel();
        let s = shared.clone();
        spawn("hubba-clipboard", move || clip::run(&s, &clip_rx));
        let s = shared.clone();
        spawn("hubba-input", move || {
            input::run(input_rx, |p| {
                let _ = s.events.send(Event::Problem(p));
            });
        });

        let core = Core {
            shared: shared.clone(),
            status: status.clone(),
            repaint: repaint.clone(),
            window: ctx.clone(),
            settings,
            outbox: ctx.store(crate::ID, "outbox.json").without_history(),
            // (Which files someone sends is nobody else's business.)
            unfinished: ctx.store(crate::ID, "transfers.json").private(),
            to_send_changed: false,
            last_part_check: None,
            snapshot: ctx.store(crate::ID, "status.json").without_history(),
            browse_results: ctx.store(crate::ID, "browse.json").without_history(),
            links: HashMap::new(),
            discovered: HashMap::new(),
            pairing: HashMap::new(),
            pair_when_up: HashSet::new(),
            connecting: HashMap::new(),
            backoff: HashMap::new(),
            trying: HashMap::new(),
            asks: AskGuard::default(),
            transfers: Vec::new(),
            queued: HashMap::new(),
            clip_tx,
            last_clip: String::new(),
            problems: Vec::new(),
            not_synced: Vec::new(),
            notices: Vec::new(),
            last_clipboard_from: None,
            hub,
            chats,
            sync_sent: HashMap::new(),
            sync_recv: HashMap::new(),
            remote_commands: HashMap::new(),
            remote_links: HashMap::new(),
            remote_sends_input: HashMap::new(),
            controlled_by: None,
            bar: None,
            bar_shows: None,
            remote_screens: HashMap::new(),
            desk_peers: HashSet::new(),
            screen: None,
            last_screen_check: None,
            battery: None,
            last_battery_check: None,
            remote_batteries: HashMap::new(),
            monitors: Vec::new(),
            routes: Arc::default(),
            capture: None,
            sent_commands: HashMap::new(),
            sent_links: HashMap::new(),
            failed_link: FailedLink::default(),
            command_results: Vec::new(),
            remote_files: HashMap::new(),
            listings: HashMap::new(),
            here: Listing::default(),
            networks: Vec::new(),
            question: None,
            sent_into: HashMap::new(),
            browsing: HashMap::new(),
            serving: Arc::new(AtomicUsize::new(0)),
            look: true,
        };
        spawn("hubba-devices", move || core.run(rx));
        Ok(Self {
            shared,
            status,
            repaint,
        })
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.shared.events.send(Event::Cmd(cmd));
    }

    /// A copy of the current state for drawing.
    pub fn status(&self) -> Status {
        self.status.lock().map_or_default(|s| s.clone())
    }

    /// Where this computer is (see [`Status::whereabouts`]; cheap: no full copy).
    pub fn whereabouts(&self) -> Option<(Whereabouts, NetworkView)> {
        let st = self.status.lock().ok()?;
        st.whereabouts().map(|(w, n)| (w, n.clone()))
    }

    /// The person has the question about this network in front of them.
    pub fn sees_question(&self, network: &str) {
        if let Ok(mut s) = self.shared.question_seen.lock() {
            if *s != network {
                network.clone_into(&mut s);
            }
        }
    }

    /// Whether something needs the person (a device asks to be paired, or no longer gets
    /// the tasks), and how many paired ones are connected
    /// (cheap: no full copy of the status).
    pub fn at_a_glance(&self) -> (bool, usize) {
        self.status.lock().map_or_default(|s| {
            let asks = |d: &DeviceView| matches!(d.pairing, Pairing::Incoming { .. });
            let here = |d: &&DeviceView| d.paired && d.connected;
            (
                s.not_synced > 0 || s.devices.iter().any(asks),
                s.devices.iter().filter(here).count(),
            )
        })
    }

    /// The name of the device controlling this computer right now (cheap: no full copy
    /// of the status).
    pub fn controlled_by(&self) -> Option<String> {
        self.status
            .lock()
            .ok()?
            .controlled_by
            .as_ref()
            .map(|(_, name)| name.clone())
    }

    #[cfg(test)]
    pub fn pretend_older(&self, on: bool) {
        self.shared.docs.store(!on, Ordering::Relaxed);
    }

    /// "Tasks aren't syncing to Laptop", if so (cheap: no full copy of the status).
    pub fn not_synced(&self) -> Option<String> {
        let s = self.status.lock().ok()?;
        let first = s.problems.first().filter(|_| s.not_synced > 0)?;
        Some(first.split(". ").next()?.to_owned())
    }

    /// The window is alive, and something may have changed (it calls this when a file
    /// did, for one): look for requests from agents.
    pub fn heartbeat(&self) {
        self.shared.heartbeat.store(true, Ordering::Relaxed);
        let _ = self.shared.events.send(Event::Look);
    }

    pub fn set_repaint(&self, ctx: &egui::Context) {
        if let Ok(mut r) = self.repaint.lock() {
            if r.is_none() {
                *r = Some(ctx.clone());
            }
        }
    }

    /// As if one of the background threads had noticed `ev`.
    #[cfg(test)]
    pub fn inject(&self, ev: Event) {
        let _ = self.shared.events.send(ev);
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.is_stopping()
    }

    /// The phone is on another network (see `phone::set_networks`).
    #[cfg(feature = "phone")]
    pub fn look_around(&self) {
        self.shared.discovery.wake();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(f);
}

/// Transfer ids must not repeat across restarts (the receiver keys resumable files by
/// them), so start from a random point.
fn initial_counter() -> u64 {
    let mut b = [0u8; 8];
    let _ = crate::crypto::fill_random(&mut b);
    u64::from_be_bytes(b) >> 12
}

// ---------------------------------------------------------------------------------------
// Listener and discovery threads

/// One new connection from the same address per this long.
const FLOOD: Duration = Duration::from_millis(300);

/// Our open ports, one per address on a network we may use.
type Ports = Vec<(Ipv4Addr, Watched<TcpListener>)>;

/// Open a port on each of `wanted` and on nothing else: the same one everywhere, and
/// the one we had (`port`) if possible. Returns the port.
fn open_ports(
    waiter: &Arc<Waiter>,
    open: &mut Ports,
    wanted: &[Ipv4Addr],
    port: u16,
) -> Result<u16, String> {
    open.retain(|(ip, _)| wanted.contains(ip));
    if wanted.is_empty() {
        return Ok(port);
    }
    let first = (port != 0).then_some(port);
    // Tests run more devices at once than there are ports for.
    let others = if cfg!(test) {
        0..1
    } else {
        wire::LINK_PORT..wire::LINK_PORT + wire::LINK_PORT_TRIES
    };
    for p in first.into_iter().chain(others) {
        if Some(p) != first {
            open.clear();
        }
        let new: std::io::Result<Ports> = wanted
            .iter()
            .filter(|ip| !open.iter().any(|(o, _)| o == *ip))
            .map(|ip| {
                let l = TcpListener::bind((*ip, p))?;
                l.set_nonblocking(true)?;
                Ok((*ip, waiter.watch(l)?))
            })
            .collect();
        if let Ok(new) = new {
            open.extend(new);
            let now = open.first().and_then(|(_, l)| l.local_addr().ok());
            return Ok(now.map_or(p, |a| a.port()));
        }
    }
    open.clear();
    Err(format!(
        "Could not open a network port ({}–{}). Another program may be using them.",
        wire::LINK_PORT,
        wire::LINK_PORT + wire::LINK_PORT_TRIES - 1
    ))
}

fn listen(shared: Arc<Shared>) {
    let mut open: Ports = Vec::new();
    let mut last_from: HashMap<IpAddr, Instant> = HashMap::new();
    // An address may take a moment before it can be used, so a failure is tried again.
    let mut again: Option<Instant> = None;
    while !shared.is_stopping() {
        let version = shared.gate.version();
        if shared.listening.load(Ordering::Acquire) != version
            || again.is_some_and(|t| Instant::now() >= t)
        {
            let port = shared.port.load(Ordering::Relaxed);
            let first_try = again.is_none();
            again = None;
            match open_ports(&shared.listener, &mut open, &shared.gate.listen_on(), port) {
                Ok(p) => shared.port.store(p, Ordering::Relaxed),
                Err(e) => {
                    again = Some(Instant::now() + Duration::from_secs(5));
                    if !first_try {
                        let _ = shared.events.send(Event::Problem(e));
                    }
                }
            }
            shared.listening.store(version, Ordering::Release);
            // Now the announcement carries the right port.
            shared.rescan();
            let _ = shared.events.send(Event::Listening);
        }
        // One connection from each, then look again whether we may still listen there.
        for (_, l) in &open {
            match l.accept() {
                Ok((stream, addr)) => accept(&shared, stream, addr, &mut last_from),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
        // Until someone connects or the networks change.
        let again = again.map(|t| t.saturating_duration_since(Instant::now()));
        shared.listener.wait(open.iter().map(|(_, l)| l), again);
    }
}

/// Someone connected to us.
fn accept(
    shared: &Arc<Shared>,
    stream: TcpStream,
    addr: SocketAddr,
    last_from: &mut HashMap<IpAddr, Instant>,
) {
    // The network may have been closed a moment ago.
    if !stream
        .local_addr()
        .is_ok_and(|a| shared.gate.is_open(a.ip()))
    {
        return;
    }
    // Ignore floods from one address.
    let now = Instant::now();
    if last_from
        .get(&addr.ip())
        .is_some_and(|t| now.duration_since(*t) < FLOOD)
    {
        return;
    }
    last_from.insert(addr.ip(), now);
    if last_from.len() > 256 {
        last_from.retain(|_, t| now.duration_since(*t) < FLOOD);
    }
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    // Nor may strangers hold more than a few connections open (T-150).
    let Some(slot) = shared
        .known_ips
        .read()
        .ok()
        .and_then(|known| shared.strangers.enter(addr.ip(), &known))
    else {
        return;
    };
    let s = shared.clone();
    spawn("hubba-link", move || {
        link::run_incoming(s, stream, addr, slot);
    });
}

fn discovery_socket() -> Option<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    let _ = sock.set_reuse_address(true);
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    let _ = sock.set_reuse_port(true);
    sock.set_broadcast(true).ok()?;
    let addr: SocketAddr = (Ipv4Addr::UNSPECIFIED, wire::DISCOVERY_PORT).into();
    sock.bind(&addr.into()).ok()?;
    let udp: UdpSocket = sock.into();
    udp.set_nonblocking(true).ok()?;
    Some(udp)
}

/// How long the window has to ask about a new network before a notification does.
const NOTIFY_AFTER: Duration = Duration::from_secs(5);

/// Most "here I am" messages looked at per second.
const MAX_HEARD: u32 = 100;
/// Most nearby devices remembered at once.
const MAX_DISCOVERED: usize = 64;

/// How often [`discovery`] looks for a change in this computer's addresses.
const ADDRS_EVERY: Duration = Duration::from_secs(2);
/// How often it looks whether the router is still the same one, when the addresses are.
/// On macOS that takes starting two small programs.
/// On a phone the app has the answer ready.
const LOOK_EVERY: Duration = Duration::from_secs(if cfg!(feature = "phone") {
    0
} else if cfg!(target_os = "macos") {
    30
} else {
    10
});
/// The longest [`discovery`] sleeps, so waking up somewhere else is noticed at once.
/// A phone sleeps between any two moments, and its system says when the network changes.
const ROUND: Duration = Duration::from_secs(if cfg!(feature = "phone") { 5 } else { 1 });
/// The clock jumped this much between two rounds of [`discovery`] (at most [`ROUND`]
/// apart): this computer slept, and may have been carried somewhere else.
const SLEPT: Duration = Duration::from_secs(15);

/// This computer's IPv4 addresses (not loopback), sorted. IPv6 is left out: its
/// temporary addresses change by themselves now and then, and links use IPv4.
/// None if the system couldn't say: that isn't the same as having none.
fn local_addrs() -> Option<Vec<Ipv4Addr>> {
    let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() => Some(a.ip),
            _ => None,
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    Some(v)
}

/// A link from our own address `local` is dead now that the addresses `lost` are gone.
fn cut_off(local: Option<IpAddr>, lost: &[Ipv4Addr]) -> bool {
    match local.map(|ip| ip.to_canonical()) {
        Some(IpAddr::V4(ip)) => lost.contains(&ip),
        // Only IPv4 addresses are followed: it may have gone with them.
        _ => !lost.is_empty(),
    }
}

/// Keeps an eye on which networks this computer is on (T-152).
struct Surroundings {
    watch: Watch,
    networks: Vec<Network>,
    looked: Option<Instant>,
    /// Slept, and the service hasn't heard since where this computer is.
    unsure: bool,
    addrs: Vec<Ipv4Addr>,
    addrs_checked: Instant,
    clock: SystemTime,
}

impl Surroundings {
    fn new() -> Self {
        Self {
            watch: Watch::default(),
            networks: Vec::new(),
            looked: None,
            unsure: false,
            addrs: local_addrs().unwrap_or_default(),
            addrs_checked: Instant::now(),
            clock: SystemTime::now(),
        }
    }

    /// Tell the service what changed. Cheap; call it every [`ROUND`].
    fn check(&mut self, shared: &Shared) {
        let now = SystemTime::now();
        let slept =
            !cfg!(feature = "phone") && now.duration_since(self.clock).is_ok_and(|d| d > SLEPT);
        self.clock = now;
        if slept {
            // Quiet until we know where we are.
            shared.gate.close();
            self.watch.forget();
            self.looked = None;
            self.unsure = true;
        }
        let mut lost = None;
        if slept || self.addrs_checked.elapsed() >= ADDRS_EVERY {
            self.addrs_checked = Instant::now();
            if let Some(now) = local_addrs().filter(|now| *now != self.addrs) {
                self.addrs.retain(|a| !now.contains(a));
                lost = Some(std::mem::take(&mut self.addrs));
                self.addrs = now;
                self.looked = None;
            }
        }
        // Tests only talk to this computer itself.
        if !cfg!(test) {
            let every = if self.networks.iter().any(|n| n.id.is_empty()) {
                ADDRS_EVERY
            } else {
                LOOK_EVERY
            };
            if self.looked.is_none_or(|t| t.elapsed() >= every) {
                let found = self.watch.look();
                self.looked = Some(Instant::now());
                if let Some(found) = found.filter(|f| self.unsure || *f != self.networks) {
                    self.unsure = false;
                    self.networks.clone_from(&found);
                    let _ = shared.events.send(Event::Networks(found));
                }
            }
        }
        // Wifi off/on or another network: paired devices reconnect in a moment instead
        // of after their back-off (X7).
        if let Some(lost) = lost {
            let _ = shared.events.send(Event::NetworkChanged { lost });
        }
    }
}

/// No sockets to wait for.
const NOTHING: Option<&Watched<UdpSocket>> = None;

fn discovery(shared: Arc<Shared>) {
    // (Listening on the well-known port, if we could; sending). Only while there is a
    // network we may use.
    let mut sockets: Option<(Option<Watched<UdpSocket>>, UdpSocket)> = None;
    // Announce quickly after start (wifi may still be connecting), then every 30 s.
    let schedule = [0u64, 2, 5, 10, 20];
    let mut started = Instant::now();
    let mut step = 0;
    // Not `Instant::now() - 1 h`: on Windows an Instant counts from boot, so that
    // panicked (and stopped finding devices) during the first hour after a restart.
    let mut last_announce: Option<Instant> = None;
    let mut answered: HashMap<String, Instant> = HashMap::new();
    let mut buf = [0u8; 2048];
    let mut around = Surroundings::new();
    let mut version = shared.gate.version();
    let mut heard = (Instant::now(), 0u32);
    while !shared.is_stopping() {
        around.check(&shared);
        if shared.gate.is_closed() {
            sockets = None;
            shared.discovery.wait(NOTHING, Some(ROUND));
            continue;
        }
        if version != shared.gate.version() {
            version = shared.gate.version();
            step = 0;
            started = Instant::now();
            answered.clear();
        }
        if sockets.is_none() {
            let listening = discovery_socket().and_then(|s| shared.discovery.watch(s).ok());
            if listening.is_none() {
                let _ = shared.events.send(Event::Problem(format!(
                    "Can't listen for other devices on UDP port {}. They can still find this computer.",
                    wire::DISCOVERY_PORT
                )));
            }
            let sender = match &listening {
                Some(s) => s.try_clone().ok(),
                None => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
                    .ok()
                    .inspect(|s| {
                        let _ = s.set_broadcast(true);
                    }),
            };
            sockets = sender.map(|s| (listening, s));
        }
        let Some((listening, sender)) = &sockets else {
            shared.discovery.wait(NOTHING, Some(Duration::from_secs(5)));
            continue;
        };
        let due = if step < schedule.len() {
            started.elapsed() >= Duration::from_secs(schedule[step])
        } else {
            last_announce.is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
        };
        // Not before the listener has a port to announce.
        let ready = shared.listening.load(Ordering::Acquire) == version;
        if ready && (shared.rescan.swap(false, Ordering::Relaxed) || due) {
            step += 1;
            last_announce = Some(Instant::now());
            let bytes = shared.announce().to_bytes();
            let to = shared.gate.broadcasts();
            for t in &to {
                let _ = sender.send_to(&bytes, t);
            }
            #[cfg(feature = "phone")]
            if !to.is_empty() {
                crate::phone::searched(|s| s.asked += 1);
            }
        }
        let heard_one = listening.as_ref().map(|s| s.recv_from(&mut buf));
        let Some(Ok((n, from))) = heard_one else {
            // Nothing (more) to read: until something comes, or the next round.
            shared.discovery.wait(listening, Some(ROUND));
            continue;
        };
        // Someone flooding the network shouldn't keep this computer busy.
        if heard.0.elapsed() >= Duration::from_secs(1) {
            heard = (Instant::now(), 0);
        }
        heard.1 += 1;
        // Nothing from (or to) a network we hide on.
        let quiet = shared.gate.may_overhear(from.ip());
        if heard.1 > MAX_HEARD || !(quiet || shared.gate.may_hear(from.ip())) {
            #[cfg(feature = "phone")]
            crate::phone::searched(|s| s.ignored += 1);
            continue;
        }
        let Some(a) = Announce::parse(&buf[..n]) else {
            continue;
        };
        if a.id == shared.identity.fingerprint {
            continue;
        }
        if quiet {
            // No answer to anyone, but we may knock there.
            if shared.is_paired(&a.id) {
                let _ = shared.events.send(Event::Seen(a, from.ip()));
            }
            continue;
        }
        #[cfg(feature = "phone")]
        crate::phone::searched(|s| s.answers += 1);
        // Answer a new device directly so it finds us without waiting for our next
        // broadcast (at most every 10 s per device, so two devices can't ping-pong).
        let fresh = answered
            .get(&a.id)
            .is_none_or(|t| t.elapsed() > Duration::from_secs(10));
        if fresh {
            if answered.len() >= MAX_DISCOVERED {
                answered.retain(|_, t| t.elapsed() <= Duration::from_secs(10));
            }
            if answered.len() < MAX_DISCOVERED {
                answered.insert(a.id.clone(), Instant::now());
                let _ = sender.send_to(&shared.announce().to_bytes(), from);
            }
        }
        let _ = shared.events.send(Event::Seen(a, from.ip()));
    }
}

// ---------------------------------------------------------------------------------------
// The core

struct LinkInfo {
    conn: u64,
    outgoing: bool,
    tx: LinkTx,
    addr: SocketAddr,
    /// Our own address on it.
    local: Option<IpAddr>,
    /// Where it can be reached again, as proven by this connection.
    reach: SocketAddr,
    name: String,
    /// Protocol and hubba version the other side said it runs.
    proto: u32,
    app: String,
    since: Instant,
    /// It takes synced data of any size (see `docs`).
    docs: bool,
    /// From TLS, the same on both ends of this connection (see `PeerHello`).
    channel: [u8; 32],
}

/// One pairing in progress (see `Msg::PairRequest`).
struct PairRun {
    /// They asked (our user didn't click Pair here).
    incoming: bool,
    /// We sent the request with our commitment; they send their number first.
    initiator: bool,
    started: Instant,
    /// Our random number.
    mine: [u8; crate::crypto::PAIR_NONCE],
    /// Their commitment, when they asked: their number must match it.
    commit: Option<String>,
    /// Their random number, once it came.
    theirs: Option<Vec<u8>>,
    /// The code both screens show, once both numbers are in.
    code: Option<String>,
    /// Our user said the codes match.
    confirmed: bool,
    /// Their user did.
    they_confirmed: bool,
}

impl PairRun {
    fn new(incoming: bool, initiator: bool, commit: Option<String>) -> Option<Self> {
        Some(Self {
            incoming,
            initiator,
            started: Instant::now(),
            mine: pair_nonce().ok()?,
            commit,
            theirs: None,
            code: None,
            confirmed: false,
            they_confirmed: false,
        })
    }
}

/// A device that said "here I am". Nothing in it is proven: it is used to show devices to
/// pair with and as one more address to try, never saved (T-151).
struct Discovered {
    name: String,
    addr: SocketAddr,
    seen: Instant,
}

struct Core {
    shared: Arc<Shared>,
    status: Arc<Mutex<Status>>,
    repaint: Arc<Mutex<Option<egui::Context>>>,
    /// Wakes the window when something changed, even when this page isn't shown
    /// (task sync, badges).
    window: PluginContext,
    settings: JsonStore<Settings>,
    outbox: JsonStore<Outbox>,
    snapshot: JsonStore<Snapshot>,
    links: HashMap<String, LinkInfo>,
    discovered: HashMap<String, Discovered>,
    /// Pairing in progress, by peer id.
    pairing: HashMap<String, PairRun>,
    /// The user clicked "Pair" before the link was up.
    pair_when_up: HashSet<String>,
    /// Connection attempts in flight, by address.
    connecting: HashMap<SocketAddr, Instant>,
    /// When to try a paired device again, and the current wait.
    backoff: HashMap<String, (Instant, Duration)>,
    /// Paired devices being tried right now: since when, and the address to try after
    /// the current one.
    trying: HashMap<String, (Instant, Option<SocketAddr>)>,
    /// Who asked to pair lately, and who may ask now.
    asks: AskGuard,
    transfers: Vec<TransferView>,
    /// Files waiting to be sent, per device, until the device confirms they're saved.
    queued: HashMap<String, Vec<(u64, PathBuf, Option<String>)>>,
    /// The same on the disk, for the next start.
    unfinished: JsonStore<Unfinished>,
    /// `queued` is shorter than on the disk: saved within a second, not once per file.
    to_send_changed: bool,
    /// When half files that never became whole were last looked for.
    last_part_check: Option<Instant>,
    clip_tx: Sender<ClipReq>,
    /// The text we last saw on (or put on) the local clipboard.
    last_clip: String,
    problems: Vec<String>,
    /// Kept after its device disconnects: until it takes the data, nothing has changed.
    not_synced: Vec<NotSynced>,
    notices: Vec<Notice>,
    last_clipboard_from: Option<Notice>,
    /// Plugins' data to keep the same on all paired devices.
    hub: Arc<SyncHub>,
    chats: Arc<ChatHub>,
    /// Per device: hash of each document we last sent / received on the current link.
    sync_sent: HashMap<String, HashMap<String, u64>>,
    sync_recv: HashMap<String, HashMap<String, u64>>,
    /// What each connected device lets us run there: (allowed, its scripts).
    remote_commands: HashMap<String, (bool, Vec<ScriptInfo>)>,
    /// Connected devices that said whether they open links we send.
    remote_links: HashMap<String, bool>,
    /// Connected devices that said whether they can send their mouse to others.
    remote_sends_input: HashMap<String, bool>,
    /// The device controlling this computer's mouse and keyboard right now.
    controlled_by: Option<String>,
    /// "… is controlling this computer [Stop]" (started the first time it's needed).
    bar: Option<crate::bar::Bar>,
    /// The device name the bar shows (None: hidden).
    bar_shows: Option<String>,
    /// Connected devices whose mouse and keyboard we may control: their screen.
    remote_screens: HashMap<String, Screen>,
    /// Connected devices that sent us their desk on this link (newer versions, which
    /// say their own monitors there).
    desk_peers: HashSet<String>,
    /// Our own screen as we last told paired devices (`None`: not controllable).
    screen: Option<Screen>,
    last_screen_check: Option<Instant>,
    /// This computer's battery as we last told paired devices.
    battery: Option<Battery>,
    last_battery_check: Option<Instant>,
    /// Connected paired devices that told us their battery.
    remote_batteries: HashMap<String, Battery>,
    /// This computer's monitors (for the mouse going over to other devices).
    monitors: Vec<Rect>,
    /// What the mouse watcher needs; see [`input::Routes`].
    routes: Arc<RwLock<input::Routes>>,
    /// Watches the mouse while some device can be controlled.
    capture: Option<input::Capture>,
    /// Commands we sent and wait to hear back about: id -> (device id, name, what).
    sent_commands: HashMap<u64, (String, String, String)>,
    /// The links among them: the device, and the link as it was typed.
    sent_links: HashMap<u64, (String, String)>,
    failed_link: FailedLink,
    command_results: Vec<CommandResult>,
    /// Answers to agents' folder listings (`browse.json`).
    browse_results: JsonStore<BrowseResults>,
    /// Connected paired devices that said whether we may browse their files.
    remote_files: HashMap<String, (bool, bool)>,
    /// The folder listing shown on the Files page, per device.
    listings: HashMap<String, Listing>,
    /// The folder on this computer shown on the Files page.
    here: Listing,
    /// The networks this computer is on now.
    networks: Vec<Network>,
    /// The network to ask about: its id, since when, and whether a notification said so.
    question: Option<(String, Instant, bool)>,
    /// Files we send into a folder on another device: (device, transfer) -> folder, to
    /// show that folder again once they're there.
    sent_into: HashMap<(String, u64), String>,
    /// Folder listings we asked for and wait for.
    browsing: HashMap<u64, Browsing>,
    /// Listings and file requests from other devices being worked on right now.
    serving: Arc<AtomicUsize>,
    /// Something happened: don't wait [`IDLE_TICK`] for the next [`Core::tick`].
    look: bool,
}

/// A folder listing we asked another device for.
struct Browsing {
    peer: String,
    path: String,
    /// An agent's request number (its answer goes to `browse.json`).
    request: Option<u64>,
    sent: Instant,
}

/// A folder on another device as the Files page shows it.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    /// Where the folder is ("Home/Videos").
    pub path: String,
    /// What was asked for: `path`, or the path as typed ("/home/me/Videos").
    pub asked: String,
    /// (Shared, as every page drawn takes a copy of the status and folders can be big.)
    pub entries: Arc<[browse::Entry]>,
    /// Why it can't be shown (empty: it can).
    pub error: String,
    /// The folder has more than fits in one listing.
    pub truncated: bool,
    /// Asked for, no answer yet.
    pub loading: bool,
    /// `path` as written on that computer ("/home/deck/Videos"), for the address bar.
    pub location: String,
}

/// Paired devices that may do `what` here.
fn allowed(s: &Settings, what: Access) -> HashSet<String> {
    s.paired
        .iter()
        .filter(|d| d.may(what))
        .map(|d| d.id.clone())
        .collect()
}

/// Where paired devices were last reached.
fn known_ips(s: &Settings) -> HashSet<IpAddr> {
    s.paired
        .iter()
        .filter_map(|d| d.last_addr.parse::<SocketAddr>().ok())
        .map(|a| a.ip())
        .collect()
}

/// Paired devices that may add files here.
fn adders(s: &Settings) -> HashSet<String> {
    s.paired
        .iter()
        .filter(|d| d.may_add_files())
        .map(|d| d.id.clone())
        .collect()
}

/// How long we wait for a folder listing.
const BROWSE_TIMEOUT: Duration = Duration::from_secs(30);
/// At most this many listings or file requests from other devices at once (each reads
/// the disk on its own thread, so a slow disk never holds up the rest).
const MAX_SERVING: usize = 4;
/// Most folders remembered as received into, and how often they are looked through.
const MAX_FOLDERS: usize = 50;
const PART_CHECK: Duration = Duration::from_hours(24);
/// A request from an agent that waited longer than this isn't carried out.
const OLD_REQUEST: Duration = Duration::from_mins(2);
/// The smallest share of the Files page either side can have.
pub const MIN_SPLIT: f32 = 0.2;
/// How long a file asked for into a folder ([`Shared::expect_file`]) may take to start,
/// counted from when its device last sent us any of a file.
const EXPECT_FOR: Duration = Duration::from_secs(600);

/// See the module docs. Well above the window's one-minute safety-net redraw.
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(180);

/// Two links to the same device that come up this close together were made at the same
/// moment by both sides (see [`Core::on_up`]).
const SIMULTANEOUS: Duration = Duration::from_secs(10);
/// Long enough to walk to the other computer and compare the code.
const PAIR_TIMEOUT: Duration = Duration::from_secs(120);
/// Most lost devices remembered (and accepted in one message).
const MAX_FORGOTTEN: usize = 100;

fn too_old_to_pair(name: &str) -> String {
    format!("{name} has an older hubba. Update hubba there, then pair again.")
}

/// The first release that pairs with the safer code. Older ones are told to update.
const SAFE_PAIRING_BUILD: u64 = 25;
/// How long a stranger may stay connected without pairing. Longer when our user made the
/// connection ("Connect by address") and may be about to click Pair.
const STRANGER_TIME: Duration = Duration::from_secs(30);
const STRANGER_TIME_ASKED: Duration = Duration::from_secs(120);
/// Shortest time between two tries to reach a paired device.
const RETRY: Duration = Duration::from_secs(3);
const DISCOVERED_TTL: Duration = Duration::from_secs(100);
/// How often [`Core::tick`] runs while something is going on, and otherwise. What happens
/// comes as events; the tick is for what runs out or is due again.
const TICK: Duration = Duration::from_secs(1);
const IDLE_TICK: Duration = Duration::from_secs(5);
/// How often this computer's battery is read. A percent moves about once a minute on a
/// busy laptop, and plugging in shows up within this time.
pub const BATTERY_CHECK: Duration = Duration::from_secs(30);

/// How long the app hasn't called `refresh`: the plugin was switched off, or the window
/// closed. Counted in rounds of the core, not by the clock: after a night's sleep the
/// clock says hours, and stopping then left devices disconnected for up to a minute.
#[derive(Default)]
struct Silence(Duration);

impl Silence {
    /// Called every round, `passed` after the last one. True: shut down.
    fn too_long(&mut self, heard: bool, passed: Duration) -> bool {
        self.0 = if heard {
            Duration::ZERO
        } else {
            self.0 + passed.min(IDLE_TICK)
        };
        self.0 > HEARTBEAT_TIMEOUT
    }
}

impl Core {
    fn run(mut self, rx: Receiver<Event>) {
        self.screen = input::screen();
        self.monitors = input::monitors();
        self.last_screen_check = Some(Instant::now());
        self.start_desk();
        self.battery = battery::read();
        self.last_battery_check = Some(Instant::now());
        self.queue_from_last_time();
        self.publish();
        let mut last_tick = Instant::now();
        let mut silence = Silence::default();
        loop {
            if self.shared.is_stopping() {
                break;
            }
            let every = if self.look || self.expects_something() {
                TICK
            } else {
                IDLE_TICK
            };
            match rx.recv_timeout(every.saturating_sub(last_tick.elapsed())) {
                Ok(ev) => {
                    let mut redraw = self.handle_one(ev);
                    // Handle a burst of events before redrawing.
                    while let Ok(ev) = rx.try_recv() {
                        redraw |= self.handle_one(ev);
                    }
                    if redraw {
                        self.publish();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if last_tick.elapsed() >= if self.look { TICK } else { every } {
                // On a phone the app starts and stops us itself.
                let beat =
                    self.shared.heartbeat.swap(false, Ordering::Relaxed) || cfg!(feature = "phone");
                if silence.too_long(beat, last_tick.elapsed()) {
                    break;
                }
                last_tick = Instant::now();
                self.look = false;
                self.tick();
            }
        }
        self.shared.stop();
        self.save_queue();
        let links = std::mem::take(&mut self.links);
        let here: Vec<&str> = links.keys().map(String::as_str).collect();
        self.seen_until_now(&here);
        for (id, l) in &links {
            self.chats.gone(id);
            let _ = l.tx.send(LinkCmd::Close);
        }
        self.snapshot.update(|s| {
            s.running = false;
            for d in &mut s.devices {
                d.connected = false;
            }
        });
        if let Ok(mut st) = self.status.lock() {
            st.running = false;
        }
    }

    /// Something is going on that [`Core::tick`] keeps the time for.
    fn expects_something(&self) -> bool {
        !self.pairing.is_empty()
            || !self.browsing.is_empty()
            || !self.connecting.is_empty()
            || !self.trying.is_empty()
            || matches!(self.question, Some((_, _, false)))
            // The next try to reach a paired device.
            || (!self.shared.gate.is_closed()
                && self.backoff.iter().any(|(id, (next, _))| {
                    *next < Instant::now() + IDLE_TICK
                        && !self.links.contains_key(id)
                        && self.shared.is_paired(id)
                }))
    }

    fn tick(&mut self) {
        let mut changed = false;
        // Settings changed by an agent (scripts, allow commands): tell paired devices.
        if self.settings.reload_if_changed() {
            self.update_adders();
            self.broadcast_commands();
            self.broadcast_files();
            self.update_routes();
            self.apply_networks();
            changed = true;
        }
        if self.to_send_changed {
            self.save_queue();
        }
        self.remove_old_parts();
        // Agent requests.
        self.outbox.reload_if_changed();
        changed |= self.drop_old_requests();
        if !self.outbox.get().requests.is_empty() {
            let reqs = self.outbox.update(|o| std::mem::take(&mut o.requests));
            changed = true;
            for r in reqs {
                if let Some(f) = r.file {
                    self.command(Command::SendFiles(r.device_id.clone(), vec![f.into()]));
                }
                if let Some(t) = r.text {
                    self.command(Command::SendText(r.device_id.clone(), t));
                }
            }
        }
        if !self.outbox.get().actions.is_empty() {
            let actions = self.outbox.update(|o| std::mem::take(&mut o.actions));
            for a in actions {
                self.command(action_command(a));
            }
            changed = true;
        }
        // Folder listings that never came.
        let late: Vec<u64> = self
            .browsing
            .iter()
            .filter(|(_, b)| b.sent.elapsed() > BROWSE_TIMEOUT)
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            if let Some(b) = self.browsing.remove(&id) {
                self.browse_failed(b, "the device did not answer".into());
            }
        }
        // Pairing requests that nobody answered.
        let expired: Vec<String> = self
            .pairing
            .iter()
            .filter(|(_, r)| r.started.elapsed() > PAIR_TIMEOUT)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.pairing.remove(&id);
            self.send_to(&id, Msg::PairReject { later: false });
            self.notice(format!("Pairing with {} timed out.", self.name_of(&id)));
            changed = true;
        }
        self.update_confirmed();
        // Forget devices we haven't heard from.
        let before = self.discovered.len();
        self.discovered
            .retain(|_, d| d.seen.elapsed() < DISCOVERED_TTL);
        changed |= before != self.discovered.len();
        // Close connections from strangers that didn't pair.
        let idle: Vec<String> = self
            .links
            .iter()
            .filter(|(id, l)| {
                let time = if l.outgoing {
                    STRANGER_TIME_ASKED
                } else {
                    STRANGER_TIME
                };
                !self.shared.is_paired(id)
                    && !self.pairing.contains_key(*id)
                    && l.since.elapsed() > time
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in idle {
            self.cut_link(&id);
        }
        self.connecting
            .retain(|_, t| t.elapsed() < Duration::from_secs(15));
        self.trying
            .retain(|_, (t, _)| t.elapsed() < Duration::from_secs(20));
        self.auto_connect();
        self.push_sync();
        self.notify_question();
        // Monitors plugged in or out: tell paired devices our new screen size.
        if self
            .last_screen_check
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
        {
            self.last_screen_check = Some(Instant::now());
            let screen = input::screen();
            if screen != self.screen {
                self.screen = screen;
                self.broadcast_commands();
            }
            let monitors = input::monitors();
            if monitors != self.monitors {
                self.monitors = monitors;
                self.desk_info();
                self.update_routes();
            }
        }
        if self
            .last_battery_check
            .is_none_or(|t| t.elapsed() >= BATTERY_CHECK)
        {
            self.last_battery_check = Some(Instant::now());
            let now = battery::read();
            if now != self.battery {
                self.battery = now;
                self.broadcast(&Msg::Battery { battery: now });
                changed = true;
            }
        }
        if changed {
            self.publish();
        }
    }

    /// Send each synced document to every connected paired device that doesn't have
    /// this exact version yet.
    fn push_sync(&mut self) {
        let docs = self.hub.shared_docs();
        // What still isn't synced, and what it was before.
        let mut not_synced = self.not_synced.clone();
        not_synced.retain(|n| self.syncs_with(&n.peer) && docs.iter().any(|d| d.doc == n.doc));
        for (peer, link) in &self.links {
            if !self.syncs_with(peer) {
                continue;
            }
            let recv = self.sync_recv.get(peer);
            let sent = self.sync_sent.entry(peer.clone()).or_default();
            for d in &docs {
                let theirs = recv.and_then(|r| r.get(&d.doc)) == Some(&d.hash);
                if !theirs && sent.get(&d.doc) == Some(&d.hash) {
                    continue;
                }
                let is_it = |n: &NotSynced| n.peer == *peer && n.doc == d.doc;
                let why = if theirs {
                    None
                } else if link.docs {
                    (d.data.len() > wire::MAX_DOC).then_some(Why::TooBig)
                } else {
                    (!wire::fits_sync_doc(&d.doc, &d.data)).then_some(Why::OldHubba)
                };
                if let Some(why) = why {
                    not_synced.retain(|n| !is_it(n));
                    not_synced.push(NotSynced {
                        peer: peer.clone(),
                        doc: d.doc.clone(),
                        why,
                    });
                    continue;
                }
                // One that takes pieces says itself when it has it.
                if theirs || !link.docs {
                    not_synced.retain(|n| !is_it(n));
                }
                if theirs {
                    continue;
                }
                let cmd = if link.docs {
                    LinkCmd::SendDoc {
                        doc: d.doc.clone(),
                        data: d.data.clone(),
                        hash: d.hash,
                    }
                } else {
                    LinkCmd::Send(Msg::SyncDoc {
                        doc: d.doc.clone(),
                        data: d.data.to_string(),
                    })
                };
                if link.tx.send(cmd).is_ok() {
                    sent.insert(d.doc.clone(), d.hash);
                }
            }
        }
        self.set_not_synced(not_synced);
    }

    /// Show what isn't synced, if that changed.
    fn set_not_synced(&mut self, mut now: Vec<NotSynced>) {
        now.sort();
        if now != self.not_synced {
            self.not_synced = now;
            self.publish();
        }
    }

    /// A paired device sent its copy of a plugin's data.
    fn on_doc(&mut self, peer: &str, doc: String, hash: u64, data: String) {
        if !self.syncs_with(peer) {
            return;
        }
        self.sync_recv
            .entry(peer.to_owned())
            .or_default()
            .insert(doc.clone(), hash);
        self.hub.deliver(&doc, &self.name_of(peer), data);
        #[cfg(feature = "phone")]
        crate::phone::changed();
    }

    /// The other side has our copy of a plugin's data, or can't take it.
    fn on_doc_answer(&mut self, peer: String, doc: String, hash: u64, ok: bool) {
        // Only what we sent, not anything a device makes up.
        let sent = self.sync_sent.get(&peer).and_then(|s| s.get(&doc));
        if sent != Some(&hash) {
            return;
        }
        let mut now = self.not_synced.clone();
        now.retain(|n| (&n.peer, &n.doc) != (&peer, &doc));
        if !ok {
            let why = Why::Refused;
            now.push(NotSynced { peer, doc, why });
        }
        self.set_not_synced(now);
    }

    /// The same, for people and agents.
    fn not_synced_texts(&self) -> Vec<String> {
        self.not_synced
            .iter()
            .map(|n| {
                let name = self.name_of(&n.peer);
                // "tasks" or "tasks.image.1f…": the plugin's name comes first.
                let what = n.doc.split('.').next().unwrap_or_default();
                let mut what = what.to_owned();
                if let Some(first) = what.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                let why = match n.why {
                    Why::OldHubba => format!(
                        "They have grown too big for the older hubba on {name}. Update hubba there and it catches up"
                    ),
                    Why::TooBig => "They are too big to send".to_owned(),
                    Why::Refused => format!("{name} couldn't take them in"),
                };
                format!("{what} aren't syncing to {name}. {why}. Nothing is lost.")
            })
            .collect()
    }

    /// Keep trying to reach paired devices that aren't connected: where one says it is
    /// now ("here I am"), and if it doesn't prove to be there, where it last was. A false
    /// "here I am" from someone else on the network then only costs a moment (T-151).
    fn auto_connect(&mut self) {
        if self.shared.gate.is_closed() {
            return;
        }
        let now = Instant::now();
        let targets: Vec<(String, SocketAddr, Option<SocketAddr>)> = self
            .settings
            .get()
            .paired
            .iter()
            .filter(|d| {
                !self.links.contains_key(&d.id)
                    && !self.trying.contains_key(&d.id)
                    && self.backoff.get(&d.id).is_none_or(|(next, _)| now >= *next)
            })
            .filter_map(|d| {
                let last = d.last_addr.parse().ok();
                match self.discovered.get(&d.id).map(|x| x.addr) {
                    Some(said) => Some((d.id.clone(), said, last.filter(|l| *l != said))),
                    None => Some((d.id.clone(), last?, None)),
                }
            })
            .collect();
        for (id, addr, then) in targets {
            let wait = self
                .backoff
                .get(&id)
                .map_or(RETRY, |(_, w)| (*w * 2).min(Duration::from_secs(60)));
            self.backoff.insert(id.clone(), (now + wait, wait));
            self.trying.insert(id.clone(), (now, then));
            self.connect(addr, Some(id));
        }
    }

    /// A device says it is at this address. Returns true if the page looks different.
    fn on_seen(&mut self, a: Announce, ip: IpAddr) -> bool {
        let addr = SocketAddr::new(ip, a.port);
        let paired = self.shared.is_paired(&a.id);
        let old = self.discovered.get(&a.id);
        if old.is_none() && !paired && self.discovered.len() >= MAX_DISCOVERED {
            return false;
        }
        let changed = old.is_none_or(|d| d.name != a.name || d.addr != addr);
        let id = a.id.clone();
        self.discovered.insert(
            a.id,
            Discovered {
                name: a.name,
                addr,
                seen: Instant::now(),
            },
        );
        if paired && !self.links.contains_key(&id) {
            // It's on the network right now: try at once (if we didn't just now).
            if self
                .backoff
                .get(&id)
                .is_some_and(|(next, wait)| Instant::now() + *wait >= *next + RETRY)
            {
                self.backoff.remove(&id);
            }
            self.auto_connect();
        }
        changed
    }

    /// Remember the networks this computer is on, for the list.
    fn save_networks(&mut self) {
        let mut known = self.settings.get().networks.clone();
        let now = now_unix();
        let mut new = false;
        for n in &self.networks {
            if self.worth_asking(n) || known.get(&n.id).is_some() {
                new |= known.seen(n, now);
            }
        }
        if new {
            self.settings.update(|s| s.networks = known);
        }
    }

    /// Ask the person about this network. Not about one without a router, which is
    /// nearly always inside this computer (containers, virtual machines), unless a
    /// paired device was there (a cable between two computers, some VPNs).
    fn worth_asking(&self, n: &Network) -> bool {
        n.is_shared()
            || !n.id.is_empty()
                && n.router.is_none()
                && self.settings.get().paired.iter().any(|d| {
                    d.last_addr
                        .parse::<SocketAddr>()
                        .is_ok_and(|a| n.contains(a.ip()))
                })
    }

    /// A new network, and the window isn't in front of the person: tell them with a
    /// notification, once.
    fn notify_question(&mut self) {
        let known = &self.settings.get().networks;
        let new = self
            .networks
            .iter()
            .find(|n| known.get(&n.id).is_none_or(|k| k.trusted.is_none()) && self.worth_asking(n));
        let Some(n) = new else {
            self.question = None;
            return;
        };
        let (id, name) = (n.id.clone(), n.label());
        match &mut self.question {
            Some((asked, since, told)) if *asked == id => {
                if *told || since.elapsed() < NOTIFY_AFTER {
                    return;
                }
                *told = true;
                let seen = self.shared.question_seen.lock().is_ok_and(|s| *s == id);
                if !seen && !cfg!(test) {
                    notify::new_network(&name);
                }
            }
            _ => self.question = Some((id, Instant::now(), false)),
        }
    }

    fn trust_network(&mut self, id: &str, yes: bool) {
        let now = now_unix();
        let here = self.networks.iter().find(|n| n.id == id).cloned();
        self.settings.update(|s| {
            if let Some(n) = here {
                s.networks.seen(&n, now);
            }
            s.networks.answer(id, yes, now);
        });
        self.apply_networks();
    }

    /// Show ourselves, listen and connect on the networks the person trusts, and
    /// nowhere else (T-152).
    fn apply_networks(&mut self) {
        let known = &self.settings.get().networks;
        let marked: Vec<(Network, Use)> = self
            .networks
            .iter()
            .map(|n| {
                let answered = known.get(&n.id).is_some_and(|k| k.trusted.is_some());
                let what = if cfg!(feature = "phone") && !answered && n.is_shared() {
                    Use::Quiet
                } else {
                    known.trusts(&n.id).into()
                };
                (n.clone(), what)
            })
            .collect();
        // (Tests start with everything open and nothing known.)
        if (cfg!(test) && marked.is_empty()) || !self.shared.gate.set(&marked) {
            return;
        }
        let gate = &self.shared.gate;
        let closed: Vec<String> = self
            .links
            .iter()
            .filter(|(id, l)| !self.may_stay(id, l.local, l.outgoing))
            .map(|(id, _)| id.clone())
            .collect();
        self.discovered
            .retain(|id, d| self.links.contains_key(id) || gate.may_hear(d.addr.ip()));
        for id in closed {
            self.cut_link(&id);
            self.discovered.remove(&id);
        }
        self.update_clipboard_active();
        self.backoff.clear();
        self.trying.clear();
        self.auto_connect();
    }

    /// A link with our address `local` is on a network we may use: one that is ours, or a
    /// quiet one where we knocked on a paired device.
    fn may_stay(&self, peer: &str, local: Option<IpAddr>, outgoing: bool) -> bool {
        let gate = &self.shared.gate;
        local.is_some_and(|ip| {
            gate.is_open(ip) || (outgoing && gate.is_quiet(ip) && self.shared.is_paired(peer))
        })
    }

    /// The networks for the page: the ones this computer is on first, then the others
    /// it knows, last used first.
    fn network_views(&self) -> Vec<NetworkView> {
        let known = &self.settings.get().networks;
        let here = self.networks.iter().filter(|n| !n.id.is_empty()).map(|n| {
            let k = known.get(&n.id);
            NetworkView {
                id: n.id.clone(),
                // Its name may be missing for a moment.
                named: !n.name.is_empty() || k.is_some_and(|k| !k.name.is_empty()),
                label: k
                    .filter(|_| n.name.is_empty())
                    .map_or_else(|| n.label(), KnownNetwork::label),
                kind: n.kind.or(k.and_then(|k| k.kind)),
                router: n.router,
                here: true,
                ask: k.is_none_or(|k| k.trusted.is_none()) && self.worth_asking(n),
                trusted: k.and_then(|k| k.trusted),
                since: k.map_or(0, |k| k.since),
                last_seen: now_unix(),
            }
        });
        let mut out: Vec<NetworkView> = Vec::new();
        for v in here {
            // Wifi and cable to the same router.
            if !out.iter().any(|o| o.id == v.id) {
                out.push(v);
            }
        }
        let mut rest: Vec<NetworkView> = known
            .iter()
            .filter(|k| !out.iter().any(|o| o.id == k.id))
            .map(|k| NetworkView {
                id: k.id.clone(),
                label: k.label(),
                named: !k.name.is_empty(),
                kind: k.kind,
                router: k.router,
                here: false,
                ask: false,
                trusted: k.trusted,
                since: k.since,
                last_seen: k.last_seen,
            })
            .collect();
        rest.sort_by_key(|v| std::cmp::Reverse(v.last_seen));
        out.extend(rest);
        out
    }

    fn connect(&mut self, addr: SocketAddr, expect: Option<String>) {
        if self.connecting.contains_key(&addr) {
            return;
        }
        self.connecting.insert(addr, Instant::now());
        let s = self.shared.clone();
        spawn("hubba-link", move || link::run_outgoing(s, addr, expect));
    }

    /// These were connected until now: "last seen" counts from here, not from when they
    /// connected.
    fn seen_until_now(&mut self, peers: &[&str]) {
        let now = now_unix();
        self.settings.update_if(|s| {
            let mut any = false;
            for d in &mut s.paired {
                if peers.contains(&d.id.as_str()) {
                    d.last_seen = now;
                    any = true;
                }
            }
            (any, ())
        });
    }

    /// A link is gone (closed, failed, or dropped by us): forget what it knew.
    fn forget_link(&mut self, peer: &str) {
        if self.links.remove(peer).is_some() {
            self.seen_until_now(&[peer]);
        }
        self.forget_told(peer, "lost the connection to the device");
        for t in &mut self.transfers {
            if t.key.peer == peer && !t.state.finished() {
                t.state = TransferState::Waiting;
            }
        }
        if self.pairing.remove(peer).is_some() {
            self.notice(format!(
                "Lost the connection to {} while pairing.",
                self.name_of(peer)
            ));
        }
    }

    /// Forget all a device told us, and stop what is going on with it: it's gone, or not
    /// paired any more (`why`).
    fn forget_told(&mut self, peer: &str, why: &str) {
        let mut unanswered: Vec<u64> = (self.sent_links.iter())
            .filter(|(_, (to, _))| to == peer)
            .map(|(id, _)| *id)
            .collect();
        unanswered.sort_unstable();
        for id in unanswered {
            self.link_answered(id, false);
            if let Some((_, device, what)) = self.sent_commands.remove(&id) {
                self.record_result(peer, device, what, false, why.to_owned());
            }
        }
        self.chats.gone(peer);
        self.remote_commands.remove(peer);
        self.remote_links.remove(peer);
        self.remote_sends_input.remove(peer);
        if self.controlled_by.as_deref() == Some(peer) {
            self.controlled_by = None;
        }
        self.remote_batteries.remove(peer);
        self.remote_files.remove(peer);
        let lost: Vec<u64> = self
            .browsing
            .iter()
            .filter(|(_, b)| b.peer == peer)
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            if let Some(b) = self.browsing.remove(&id) {
                self.browse_failed(b, why.into());
            }
        }
        self.desk_peers.remove(peer);
        if self.remote_screens.remove(peer).is_some() {
            self.update_routes();
        }
        self.sync_sent.remove(peer);
        self.sync_recv.remove(peer);
    }

    /// Returns false for events that change nothing on the Devices page, so they don't
    /// redraw the window.
    fn handle_one(&mut self, ev: Event) -> bool {
        match ev {
            // A plugin published new data (e.g. a task edit): send it now (X7).
            Event::SyncChanged => {
                self.push_sync();
                false
            }
            Event::Chat(post) => {
                self.on_chat(post);
                false
            }
            Event::Seen(a, ip) => self.on_seen(a, ip),
            Event::Look => {
                self.look = true;
                false
            }
            ev => {
                self.look = true;
                self.handle(ev);
                true
            }
        }
    }

    fn handle(&mut self, ev: Event) {
        match ev {
            Event::Up {
                conn,
                peer,
                hello,
                ends,
                outgoing,
                tx,
            } => self.on_up(conn, peer, hello, ends, outgoing, tx),
            Event::Networks(n) => {
                self.networks = n;
                self.save_networks();
                self.apply_networks();
            }
            Event::Listening | Event::Look => {}
            Event::ThinksPaired { peer } => {
                // Unpaired here while it was off: tell it, or it would connect and ask
                // for our things forever (T-175).
                if !self.shared.is_trusted(&peer) && !self.pairing.contains_key(&peer) {
                    self.send_to(&peer, Msg::Unpair);
                }
            }
            Event::Down { conn, peer } => {
                if self.links.get(&peer).is_some_and(|l| l.conn == conn) {
                    self.forget_link(&peer);
                }
                self.update_clipboard_active();
            }
            Event::SyncChanged => self.push_sync(),
            Event::Chat(post) => self.on_chat(post),
            Event::NetworkChanged { lost } => {
                // An address we had is gone: a link over it is dead even if it doesn't
                // know yet (it would wait up to 45 s, then TCP's own retry timer). The
                // others stay: a VPN that closes doesn't stop a file sent over wifi.
                let dead: Vec<String> = self
                    .links
                    .iter()
                    .filter(|(_, l)| cut_off(l.local, &lost))
                    .map(|(peer, _)| peer.clone())
                    .collect();
                if !dead.is_empty() {
                    for peer in dead {
                        self.cut_link(&peer);
                    }
                    self.update_clipboard_active();
                }
                self.backoff.clear();
                self.trying.clear();
                self.auto_connect();
            }
            Event::ConnectFailed { addr, expect } => {
                self.connecting.remove(&addr);
                if let Some(id) = expect {
                    if self.shared.is_paired(&id) && !self.links.contains_key(&id) {
                        if let Some((_, Some(next))) = self.trying.remove(&id) {
                            self.trying.insert(id.clone(), (Instant::now(), None));
                            self.connect(next, Some(id.clone()));
                        }
                    }
                    if self.pair_when_up.remove(&id) {
                        self.notice(format!("Could not reach {}.", self.name_of(&id)));
                    }
                }
            }
            Event::Msg { peer, msg } => self.on_msg(peer, msg),
            Event::Doc {
                peer,
                doc,
                hash,
                data,
            } => self.on_doc(&peer, doc, hash, data),
            Event::Transfer(u) => self.on_transfer(u),
            Event::ReceivingIn(folder) => self.remember_folder(&folder),
            Event::Seen(a, ip) => {
                self.on_seen(a, ip);
            }
            Event::Clipboard(text) => self.on_local_clipboard(text),
            Event::HereListed { asked, listing } => {
                // Unless the page has moved on to another folder meanwhile.
                if self.here.asked == asked {
                    self.here = listing;
                }
            }
            // (Reading the clipboard takes a moment: it may have been unpaired since.)
            Event::ClipboardFor(peer, _) | Event::ClipboardFollows(peer, _)
                if !self.shared.is_paired(&peer) => {}
            Event::ClipboardFor(peer, text) => {
                if text.is_empty() {
                    self.notice_about(&peer, "The clipboard has no text to send.".into());
                } else if text.len() > wire::MAX_CLIPBOARD {
                    self.notice_about(
                        &peer,
                        "The clipboard text is too long to send (max 1 MB).".into(),
                    );
                } else {
                    let name = self.name_of(&peer);
                    self.send_to(
                        &peer,
                        Msg::Clipboard {
                            text,
                            at_ms: now_ms(),
                            manual: true,
                            follow: false,
                        },
                    );
                    self.notice_about(&peer, format!("Sent the clipboard to {name}."));
                }
            }
            Event::Controlled { peer, on } => {
                let was = self.controlled_by.clone();
                if on && self.shared.may_control(&peer) {
                    self.controlled_by = Some(peer);
                } else if !on && was.as_deref() == Some(peer.as_str()) {
                    self.controlled_by = None;
                }
                if self.controlled_by != was {
                    self.publish();
                }
            }
            Event::StopControl => {
                if let Some(id) = self.controlled_by.clone() {
                    self.set_access(&id, Access::Control, false);
                    self.notice_about(&id, format!(
                        "Stopped {} from controlling this computer. To allow it again, turn it on again on its page under Devices.",
                        self.name_of(&id)
                    ));
                    self.publish();
                }
            }
            Event::MouseCrossed(peer) => {
                if self.shared.is_paired(&peer) {
                    let _ = self.clip_tx.send(ClipReq::Follow(peer));
                }
            }
            Event::ClipboardFollows(peer, text) => {
                if !text.is_empty() && text.len() <= wire::MAX_CLIPBOARD {
                    self.last_clip.clone_from(&text);
                    self.send_to(
                        &peer,
                        Msg::Clipboard {
                            text,
                            at_ms: now_ms(),
                            manual: false,
                            follow: true,
                        },
                    );
                }
            }
            Event::Problem(p) => {
                if !self.problems.contains(&p) {
                    self.problems.push(p);
                }
            }
            Event::Cmd(c) => self.command(c),
            Event::RanCommand { peer, id, result } => {
                let (ok, message) = match result {
                    Ok(m) => (true, m),
                    Err(m) => (false, m),
                };
                self.send_to(&peer, Msg::CommandResult { id, ok, message });
            }
        }
    }

    fn on_up(
        &mut self,
        conn: u64,
        peer: String,
        hello: wire::PeerHello,
        Ends { addr, local }: Ends,
        outgoing: bool,
        tx: LinkTx,
    ) {
        // The network was closed while this connection was being made.
        if !self.may_stay(&peer, local, outgoing) {
            let _ = tx.send(LinkCmd::Close);
            self.connecting.remove(&addr);
            return;
        }
        let wire::PeerHello {
            name,
            proto,
            app,
            port,
            docs,
            channel,
        } = hello;
        self.connecting.remove(&addr);
        self.trying.remove(&peer);
        // Both devices may connect to each other at the same moment. Keep one link, and
        // make both sides pick the same one: the link started by the device with the
        // lower id. Otherwise (e.g. a reconnect after a drop) the newest link wins.
        let me = &self.shared.identity.fingerprint;
        let preferred = |out: bool| (out && *me < peer) || (!out && peer < *me);
        if let Some(old) = self.links.get(&peer) {
            // Only a link that just came up counts as "the same moment". An older one may
            // be dead without knowing it (the other device's wifi went off and on, X7):
            // refusing the new link would leave both waiting for it to time out.
            let racing = old.since.elapsed() < SIMULTANEOUS;
            if racing && preferred(old.outgoing) && !preferred(outgoing) {
                let _ = tx.send(LinkCmd::Close);
                return;
            }
            let _ = old.tx.send(LinkCmd::Close);
        }
        // The pairing code belongs to one connection: on a new one, start over.
        let repair = self
            .pairing
            .remove(&peer)
            .is_some_and(|r| r.initiator && self.links.contains_key(&peer));
        self.backoff.remove(&peer);
        let paired = self.shared.is_paired(&peer);
        // Where to reach it again, from this connection only (T-151). When it connected
        // to us, its own end of the connection isn't where it takes new ones: it says
        // where (older versions don't, and nearly always use the first port).
        let reach = if outgoing {
            addr
        } else {
            SocketAddr::new(addr.ip(), port.unwrap_or(wire::LINK_PORT))
        };
        if paired {
            let name2 = name.clone();
            let id2 = peer.clone();
            self.settings.update(|s| {
                if let Some(d) = s.paired_mut(&id2) {
                    d.name = name2;
                    d.last_seen = now_unix();
                    d.last_addr = reach.to_string();
                }
            });
            self.update_known_ips();
            // Our name, in case it changed after this connection's own hello was made.
            let _ = tx.send(LinkCmd::Send(self.shared.hello()));
            // The desk first: then a device's Commands (with its screen) come after its
            // own monitors, and an older version is told apart by sending none.
            let _ = tx.send(LinkCmd::Send(self.desk_msg()));
            let _ = tx.send(LinkCmd::Send(self.commands_msg(&peer)));
            let _ = tx.send(LinkCmd::Send(self.files_msg(&peer)));
            if let Some(m) = self.forgotten_msg() {
                let _ = tx.send(LinkCmd::Send(m));
            }
            if self.battery.is_some() {
                let _ = tx.send(LinkCmd::Send(Msg::Battery {
                    battery: self.battery,
                }));
            }
            // Send the files that were waiting for this device.
            for (tid, path, dest) in self.queued.get(&peer).cloned().unwrap_or_default() {
                let _ = tx.send(LinkCmd::SendFile { tid, path, dest });
            }
        }
        if !self.discovered.contains_key(&peer) && self.discovered.len() < MAX_DISCOVERED {
            self.discovered.insert(
                peer.clone(),
                Discovered {
                    name: name.clone(),
                    addr: reach,
                    seen: Instant::now(),
                },
            );
        }
        let pair_now = (self.pair_when_up.remove(&peer) || repair) && !paired;
        let peer2 = peer.clone();
        // A new link starts from scratch: send everything again.
        self.chats.gone(&peer);
        self.sync_sent.remove(&peer);
        self.sync_recv.remove(&peer);
        self.links.insert(
            peer,
            LinkInfo {
                conn,
                outgoing,
                tx,
                addr,
                local,
                reach,
                name,
                proto,
                app,
                since: Instant::now(),
                docs,
                channel,
            },
        );
        if pair_now {
            self.start_pairing(&peer2);
        }
        self.update_clipboard_active();
        self.push_sync();
    }

    fn on_msg(&mut self, peer: String, msg: Msg) {
        let paired = self.shared.is_paired(&peer);
        match msg {
            Msg::PairRequest { commit: None } => {
                if paired {
                    // An older version with the same key as before: it lost our pairing
                    // (unpaired while offline). Its identity is proven, so accept again.
                    self.send_to(&peer, Msg::PairAccept);
                    // They ignored what we allow here while unpaired: say it again.
                    self.send_to(&peer, self.desk_msg());
                    self.send_to(&peer, self.commands_msg(&peer));
                    self.send_to(&peer, self.files_msg(&peer));
                    self.send_battery(&peer);
                } else {
                    // Without the safer code anyone in between could pair as it.
                    self.send_to(&peer, Msg::PairReject { later: false });
                    self.pairing.remove(&peer);
                    if self.may_ask(&peer) {
                        self.notice(too_old_to_pair(&self.name_of(&peer)));
                    }
                }
            }
            Msg::PairRequest { commit: Some(c) } => self.on_pair_request(&peer, c),
            Msg::PairNonce { nonce } => self.on_pair_nonce(&peer, &nonce),
            Msg::PairAccept => {
                let Some(run) = self.pairing.get_mut(&peer) else {
                    return;
                };
                if run.code.is_some() {
                    run.they_confirmed = true;
                    self.finish_pairing(&peer);
                } else {
                    // An older version said yes without the safer code: undo its side.
                    self.pairing.remove(&peer);
                    self.send_to(&peer, Msg::Unpair);
                    self.notice(too_old_to_pair(&self.name_of(&peer)));
                }
            }
            Msg::PairReject { later } => {
                if self.pairing.remove(&peer).is_some() {
                    let name = self.name_of(&peer);
                    self.notice(if later {
                        format!("{name} isn't taking pairing requests right now. Click Pair on {name} instead, or try again in 10 minutes.")
                    } else {
                        format!("{name} did not accept the pairing.")
                    });
                }
            }
            // It has a new name.
            Msg::Hello { name, .. } if paired => {
                let name = wire::clean_name(&name);
                if let Some(l) = self.links.get_mut(&peer) {
                    l.name.clone_from(&name);
                }
                self.settings.update(|s| {
                    if let Some(d) = s.paired_mut(&peer) {
                        d.name = name;
                    }
                });
            }
            Msg::Forgotten { devices } if paired => self.on_forgotten(&peer, devices),
            Msg::Unpair => {
                if paired {
                    self.remove_paired(&peer);
                    self.notice(format!("{} removed the pairing.", self.name_of(&peer)));
                }
            }
            Msg::Clipboard {
                text,
                manual,
                follow,
                ..
            } if paired
                && (manual || follow || self.settings.get().clipboard_sync)
                && text.len() <= wire::MAX_CLIPBOARD
                && text != self.last_clip =>
            {
                self.last_clip.clone_from(&text);
                let _ = self.clip_tx.send(ClipReq::Set(text));
                let from = self.name_of(&peer);
                // Only a clipboard someone sent on purpose; automatic sharing stays quiet.
                if manual && self.settings.get().notify_on_receive {
                    crate::notify::clipboard_received(&from);
                }
                self.last_clipboard_from = Some(Notice {
                    at: now_unix(),
                    text: format!("Clipboard from {from}"),
                    about: Some(peer),
                });
            }
            Msg::RunCommand { id, action } if paired => self.run_for(peer, id, &action),
            Msg::AssistantAsk { chat, ask } if self.may_chat(&peer) => {
                self.chats.asked(&peer, chat, ask);
            }
            Msg::AssistantAsk { chat, .. } => {
                self.send_to(&peer, Msg::AssistantSay { chat, event: None });
            }
            Msg::AssistantSay { chat, event } if paired => self.chats.said(&peer, chat, event),
            Msg::OpenLink { id, url } if paired => self.open_for(peer, id, &url),
            Msg::CommandResult { id, ok, message } => {
                if self.sent_commands.get(&id).is_some_and(|c| c.0 == peer) {
                    self.link_answered(id, ok);
                    if let Some((_, device, what)) = self.sent_commands.remove(&id) {
                        self.record_result(&peer, device, what, ok, message);
                    }
                }
            }
            Msg::Commands {
                allowed,
                scripts,
                links,
                screen,
                sends_input,
                assistant,
            } if paired => {
                if assistant == Some(true) {
                    self.chats.set_host(&peer, Some(&self.name_of(&peer)));
                } else {
                    self.chats.set_host(&peer, None);
                }
                match sends_input {
                    Some(on) => self.remote_sends_input.insert(peer.clone(), on),
                    None => self.remote_sends_input.remove(&peer),
                };
                if sends_input == Some(false) && self.settings.get().may(&peer, Access::Control) {
                    // It can never send its mouse here (a Steam Deck): nothing to allow.
                    self.set_access(&peer, Access::Control, false);
                }
                match links {
                    Some(on) => self.remote_links.insert(peer.clone(), on),
                    None => self.remote_links.remove(&peer),
                };
                let screen =
                    screen.filter(|s| s.w > 0 && s.h > 0 && s.w <= 100_000 && s.h <= 100_000);
                let old = match screen {
                    Some(s) => self.remote_screens.insert(peer.clone(), s),
                    None => self.remote_screens.remove(&peer),
                };
                if let Some(s) = screen.filter(|_| !self.desk_peers.contains(&peer)) {
                    // An older version: its screen is all we learn of it, so that is
                    // what goes on the desk until it says more itself.
                    let name = self.name_of(&peer);
                    self.change_desk(|d| d.guess_info(&peer, &name, s.w as i32, s.h as i32));
                }
                if old != screen {
                    self.update_routes();
                }
                let scripts = scripts
                    .into_iter()
                    .take(50)
                    .map(|s| ScriptInfo {
                        name: wire::clean_name(&s.name),
                        id: s.id,
                    })
                    .collect();
                self.remote_commands.insert(peer, (allowed, scripts));
            }
            Msg::Desk { desk } if paired => {
                self.desk_peers.insert(peer.clone());
                self.change_desk(|d| d.merge(&desk));
            }
            Msg::Battery { battery } if paired => {
                match battery.and_then(Battery::checked) {
                    Some(b) => self.remote_batteries.insert(peer, b),
                    None => self.remote_batteries.remove(&peer),
                };
            }
            Msg::Files { browse, add } if paired => {
                self.remote_files.insert(peer, (browse, browse && add));
            }
            Msg::Browse { id, path } if paired => self.serve_files(peer, id, path, false),
            Msg::Fetch { id, path } if paired => self.serve_files(peer, id, path, true),
            Msg::Listing {
                id,
                path,
                entries,
                error,
                truncated,
                location,
            } => {
                if self.browsing.get(&id).is_some_and(|b| b.peer == peer) {
                    if let Some(b) = self.browsing.remove(&id) {
                        // Where a typed path turned out to be; else what was asked.
                        let path = if error.is_empty() && browse::is_relative(&path) {
                            path.trim_matches('/').to_owned()
                        } else {
                            b.path.clone()
                        };
                        let result = BrowseResult {
                            request: 0,
                            device_id: peer,
                            entries: browse::clean_listing(&path, entries),
                            path,
                            error: error.chars().take(300).collect(),
                            truncated,
                            location: location
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(browse::MAX_PATH)
                                .collect(),
                        };
                        self.browse_answer(b.request, &b.path, result);
                    }
                }
            }
            Msg::SyncRequest if self.syncs_with(&peer) => {
                self.sync_sent.remove(&peer);
                self.sync_recv.remove(&peer);
                self.push_sync();
            }
            Msg::SyncDoc { doc, data }
                if self.syncs_with(&peer) && data.len() <= wire::MAX_SYNC_DOC =>
            {
                let hash = hash64(data.as_bytes());
                self.on_doc(&peer, doc, hash, data);
            }
            Msg::DocAnswer { doc, hash, ok } => self.on_doc_answer(peer, doc, hash, ok),
            _ => {}
        }
    }

    fn on_local_clipboard(&mut self, text: String) {
        if text == self.last_clip || text.is_empty() || text.len() > wire::MAX_CLIPBOARD {
            return;
        }
        self.last_clip.clone_from(&text);
        if !self.settings.get().clipboard_sync {
            return;
        }
        let msg = Msg::Clipboard {
            text,
            at_ms: now_ms(),
            manual: false,
            follow: false,
        };
        for (id, l) in &self.links {
            if self.shared.is_paired(id) {
                let _ = l.tx.send(LinkCmd::Send(msg.clone()));
            }
        }
    }

    fn on_transfer(&mut self, u: TransferUpdate) {
        // Sent just before the link heard that the device was unpaired: the file has
        // stopped, and would look like it's on its way (or waiting) forever.
        if !u.state.finished() && !self.shared.is_paired(&u.key.peer) {
            return;
        }
        let peer_name = self.name_of(&u.key.peer);
        if u.state.finished() && !u.key.incoming {
            self.unqueue(&u.key);
        }
        let i = match self.transfers.iter().position(|t| t.key == u.key) {
            Some(i) => i,
            None => {
                self.transfers.push(TransferView {
                    key: u.key.clone(),
                    name: u.name.clone(),
                    peer_name,
                    size: u.size,
                    done: u.done,
                    state: TransferState::Waiting,
                    finished_at: 0,
                    #[cfg(feature = "phone")]
                    path: None,
                    started: Instant::now(),
                    start_done: u.done,
                });
                self.transfers.len() - 1
            }
        };
        let t = &mut self.transfers[i];
        if t.state != TransferState::Running && u.state == TransferState::Running {
            t.started = Instant::now();
            t.start_done = u.done;
        }
        t.name = u.name;
        if u.size > 0 {
            t.size = u.size;
        }
        t.done = u.done;
        if u.state.finished() {
            t.finished_at = now_unix();
        }
        let mut reshow = None;
        if u.state.finished() && !u.key.incoming {
            if let Some(dest) = self.sent_into.remove(&(u.key.peer.clone(), u.key.tid)) {
                let shown = self.listings.get(&u.key.peer).map(|l| l.path.as_str());
                if shown == Some(dest.as_str()) {
                    reshow = Some((u.key.peer.clone(), dest));
                }
            }
        }
        let mut reshow_here = false;
        if let TransferState::Done(path) = &u.state {
            let first = !matches!(t.state, TransferState::Done(_));
            if first && u.key.incoming && !self.here.path.is_empty() {
                let here = self.shared.access().resolve(&self.here.path);
                reshow_here = here.is_ok_and(|h| path.parent() == Some(h.as_path()));
            }
            if first && u.key.incoming && self.settings.get().notify_on_receive {
                crate::notify::file_received(&t.peer_name, &t.name, path.clone());
            }
        }
        t.state = u.state;
        // Keep the list short: drop the oldest finished ones.
        while self.transfers.len() > 40 {
            match self.transfers.iter().position(|t| t.state.finished()) {
                Some(i) => {
                    self.transfers.remove(i);
                }
                None => break,
            }
        } // A file we put in the folder shown on the Files page: show it there.
        if let Some((peer, dest)) = reshow {
            self.browse(peer, dest, None);
        }
        if reshow_here {
            self.browse_here(self.here.path.clone());
        }
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::Pair(id) => {
                if self.shared.is_paired(&id) {
                    return;
                }
                let ip = self.links.get(&id).map(|l| l.addr.ip());
                self.asks.forgive(&id, ip);
                if self.links.contains_key(&id) {
                    self.start_pairing(&id);
                } else if let Some(addr) = self.discovered.get(&id).map(|d| d.addr) {
                    self.pair_when_up.insert(id.clone());
                    self.connect(addr, Some(id));
                }
            }
            Command::AcceptPair(id) => {
                let Some(run) = self.pairing.get_mut(&id) else {
                    return;
                };
                if run.code.is_some() && !run.confirmed {
                    run.confirmed = true;
                    // Before it hears our yes: it may answer with a full board at once.
                    if let Ok(mut c) = self.shared.confirmed.write() {
                        c.insert(id.clone());
                    }
                    self.send_to(&id, Msg::PairAccept);
                    self.finish_pairing(&id);
                }
            }
            Command::RejectPair(id) => {
                if let Some(run) = self.pairing.remove(&id) {
                    self.send_to(&id, Msg::PairReject { later: false });
                    if run.incoming {
                        self.asks.refused(&id, Instant::now());
                        self.notice(format!(
                            "Said no to {}. It can't ask again for {} minutes.",
                            self.name_of(&id),
                            PAUSE.as_secs() / 60
                        ));
                    }
                }
                self.pair_when_up.remove(&id);
            }
            Command::Unpair(id) => {
                self.send_to(&id, Msg::Unpair);
                self.remove_paired(&id);
            }
            Command::ForgetLost(id) => self.forget_lost(&id),
            Command::SendFiles(id, paths) => self.send_files(id, paths, None),
            Command::SendFilesTo(id, paths, dest) => {
                if self.remote_files.get(&id).is_some_and(|f| f.1) {
                    self.send_files(id, paths, Some(dest));
                } else {
                    let device = self.name_of(&id);
                    self.notice_about(
                        &id,
                        format!("{device} doesn't let this computer add files there."),
                    );
                }
            }
            Command::SendText(id, text) => {
                if self.shared.is_paired(&id) && text.len() <= wire::MAX_CLIPBOARD {
                    self.send_to(
                        &id,
                        Msg::Clipboard {
                            text,
                            at_ms: now_ms(),
                            manual: true,
                            follow: false,
                        },
                    );
                }
            }
            Command::SendClipboard(id) => {
                if self.shared.is_paired(&id) && self.links.contains_key(&id) {
                    let _ = self.clip_tx.send(ClipReq::SendTo(id));
                }
            }
            Command::Cancel(key) => {
                if !key.incoming {
                    self.unqueue(&key);
                }
                if let Some(l) = self.links.get(&key.peer) {
                    let _ = l.tx.send(LinkCmd::Cancel {
                        tid: key.tid,
                        incoming: key.incoming,
                    });
                }
                if let Some(t) = self.transfers.iter_mut().find(|t| t.key == key) {
                    if !t.state.finished() {
                        t.state = TransferState::Cancelled;
                        t.finished_at = now_unix();
                    }
                }
            }
            Command::SetSyncTasks(id, on) => {
                self.settings.update(|s| {
                    if let Some(d) = s.paired_mut(&id) {
                        d.sync_tasks = on;
                    }
                });
                // Turned back on: swap copies again (theirs was ignored while off).
                if on {
                    self.sync_sent.remove(&id);
                    self.sync_recv.remove(&id);
                    self.send_to(&id, Msg::SyncRequest);
                }
                self.push_sync();
            }
            Command::SetClipboardSync(on) => {
                self.settings.update(|s| s.clipboard_sync = on);
                self.update_clipboard_active();
            }
            Command::SetNotifyOnReceive(on) => {
                self.settings.update(|s| s.notify_on_receive = on);
            }
            Command::SetName(name) => {
                let name = wire::clean_name(&name);
                self.settings.update(|s| s.name = name);
                if let Ok(mut n) = self.shared.name.write() {
                    *n = self.settings.get().display_name();
                }
                self.hub
                    .set_device_name(&self.settings.get().display_name());
                self.shared.rescan();
                self.broadcast(&self.shared.hello());
                self.desk_info();
            }
            Command::SetDownloadDir(dir) => {
                self.settings.update(|s| s.download_dir = dir);
                if let Ok(mut d) = self.shared.download_dir.write() {
                    *d = self.settings.get().download_dir();
                }
            }
            Command::ConnectTo(_) if self.shared.gate.is_hiding() => self.say_hiding(),
            Command::Rescan if self.shared.gate.is_closed() => self.say_hiding(),
            Command::TrustNetwork(id, yes) => self.trust_network(&id, yes),
            Command::ConnectTo(text) => match parse_address(&text) {
                Some(addr) => {
                    self.connecting.remove(&addr);
                    self.connect(addr, None);
                }
                None => self.notice(format!("\"{text}\" is not an address like 192.168.1.20.")),
            },
            Command::ClearFinished => self.transfers.retain(|t| !t.state.finished()),
            Command::Rescan => {
                self.shared.rescan();
                self.backoff.clear();
                self.auto_connect();
            }
            Command::RunOn(id, action) => {
                let device = self.name_of(&id);
                let what = self.remote_label(&id, &action);
                if !self.shared.is_paired(&id) {
                    return;
                }
                if !self.links.contains_key(&id) {
                    self.record_result(&id, device.clone(), what, false, "not connected".into());
                    self.notice_about(&id, format!("{device} is not connected."));
                    return;
                }
                let cid = self.remember_sent(&id, &device, &what);
                self.send_to(
                    &id,
                    Msg::RunCommand {
                        id: cid,
                        action: action.to_wire(),
                    },
                );
                self.notice_about(&id, format!("Sent \"{what}\" to {device}…"));
            }
            Command::SetScripts(scripts) => {
                self.settings.update(|s| s.scripts = scripts);
                self.broadcast_commands();
            }
            Command::OpenLink(id, url) => self.send_link(id, url),
            Command::SetAccess(id, what, on) => self.set_access(&id, what, on),
            Command::PlaceScreen(id, x, y) => {
                let me = self.shared.identity.fingerprint.clone();
                let Some(at) = self
                    .settings
                    .get()
                    .desk
                    .local_to_desk(&me, &self.monitors, (x, y))
                else {
                    return;
                };
                self.change_desk(|d| d.place(&id, at, crate::model::now_ms(), &me));
            }
            Command::PlaceOnDesk(id, x, y) => {
                let me = self.shared.identity.fingerprint.clone();
                self.change_desk(|d| d.place(&id, (x, y), crate::model::now_ms(), &me));
            }
            Command::SetBrowseFiles(id, on) => self.set_file_access(&id, |d| {
                d.browse_files = on;
                // Turned off: adding goes too (it's switched on again on purpose).
                d.add_files &= on;
            }),
            Command::SetAddFiles(id, on) => self.set_file_access(&id, |d| d.add_files = on),
            Command::SetFilesSplit(id, split) => {
                let split = split
                    .filter(|f| f.is_finite())
                    .map(|f| f.clamp(MIN_SPLIT, 1.0 - MIN_SPLIT));
                self.settings.update(|s| {
                    if let Some(d) = s.paired_mut(&id) {
                        d.files_split = split;
                    }
                });
            }
            Command::Browse {
                device,
                path,
                request,
            } => self.browse(device, path, request),
            Command::Fetch(id, path) => self.fetch(id, path, None),
            Command::FetchInto(id, path, folder) => self.fetch(id, path, Some(folder)),
            Command::BrowseHere(path) => self.browse_here(path),
            Command::SendHereTo(id, files, folder) => {
                let access = self.shared.access();
                let paths: Vec<PathBuf> =
                    files.iter().filter_map(|f| access.file(f).ok()).collect();
                if paths.len() < files.len() {
                    self.notice_about(&id, "Some of those files are not there anymore.".into());
                }
                if !paths.is_empty() {
                    self.command(if folder.is_empty() {
                        Command::SendFiles(id, paths)
                    } else {
                        Command::SendFilesTo(id, paths, folder)
                    });
                }
            }
            Command::Nothing => {}
        }
    }

    /// Change what a paired device may do with our files, and tell it.
    fn set_file_access(&mut self, id: &str, change: impl FnOnce(&mut PairedDevice)) {
        if self.settings.get().paired(id).is_none() {
            return;
        }
        self.settings.update(|s| {
            if let Some(d) = s.paired_mut(id) {
                change(d);
            }
        });
        self.update_adders();
        self.send_to(id, self.files_msg(id));
    }

    /// Hand the list of devices that may add files to the link threads.
    fn update_adders(&self) {
        if let Ok(mut a) = self.shared.adders.write() {
            *a = adders(self.settings.get());
        }
    }

    /// Queue files for a paired device: into its download folder, or into `dest` (a
    /// folder there, when it lets us add files).
    fn send_files(&mut self, id: String, paths: Vec<PathBuf>, dest: Option<String>) {
        if !self.shared.is_paired(&id) {
            return;
        }
        for path in paths {
            let tid = self.shared.next_id();
            self.queue(&id, tid, path.clone(), dest.clone());
            if let Some(l) = self.links.get(&id) {
                let _ = l.tx.send(LinkCmd::SendFile {
                    tid,
                    path,
                    dest: dest.clone(),
                });
            }
        }
        self.save_queue();
    }

    /// Requests are taken within a second. Older ones were left when hubba crashed or the
    /// computer slept: nobody expects a "lock" or a pasted text from yesterday now.
    fn drop_old_requests(&mut self) -> bool {
        let is_empty = |o: &Outbox| o.requests.is_empty() && o.actions.is_empty();
        if is_empty(self.outbox.get()) {
            return false;
        }
        // So nobody adds one between looking at the time and throwing them away.
        let _held = self.outbox.hold();
        let age = std::fs::metadata(self.outbox.path())
            .and_then(|m| m.modified())
            .map(|t| t.elapsed().unwrap_or_default());
        if !age.is_ok_and(|a| a > OLD_REQUEST) {
            return false;
        }
        let old = self.outbox.update(std::mem::take);
        self.notice(match old.requests.len() + old.actions.len() {
            0 => return false,
            1 => "Skipped 1 old request from an AI, from before hubba stopped.".into(),
            n => format!("Skipped {n} old requests from an AI, from before hubba stopped."),
        });
        true
    }

    /// Show a file as waiting, and send it when the device is there.
    fn queue(&mut self, id: &str, tid: u64, path: PathBuf, dest: Option<String>) {
        let name = path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        if let Some(d) = &dest {
            self.sent_into.insert((id.to_owned(), tid), d.clone());
        }
        self.transfers.push(TransferView {
            key: TransferKey {
                peer: id.to_owned(),
                tid,
                incoming: false,
            },
            name,
            peer_name: self.name_of(id),
            size: std::fs::metadata(&path).map_or(0, |m| m.len()),
            done: 0,
            state: TransferState::Waiting,
            finished_at: 0,
            #[cfg(feature = "phone")]
            path: Some(path.clone()),
            started: Instant::now(),
            start_done: 0,
        });
        let queue = self.queued.entry(id.to_owned()).or_default();
        queue.push((tid, path, dest));
    }

    /// This file isn't waiting any more.
    fn unqueue(&mut self, key: &TransferKey) {
        if let Some(q) = self.queued.get_mut(&key.peer) {
            q.retain(|(tid, ..)| *tid != key.tid);
            self.to_send_changed = true;
        }
    }

    /// Files that were waiting when hubba was closed.
    fn queue_from_last_time(&mut self) {
        for f in self.unfinished.get().to_send.clone() {
            // Unpaired since: not sent to it any more.
            if self.shared.is_paired(&f.device_id) {
                self.queue(&f.device_id, f.tid, f.path.into(), f.folder);
            }
        }
    }

    fn save_queue(&mut self) {
        self.to_send_changed = false;
        let mut to_send = Vec::new();
        for (device_id, files) in &self.queued {
            // (A name that isn't text can't be saved. It waits until hubba is closed.)
            to_send.extend(files.iter().filter_map(|(tid, path, folder)| {
                Some(WaitingFile {
                    device_id: device_id.clone(),
                    tid: *tid,
                    path: path.to_str()?.to_owned(),
                    folder: folder.clone(),
                })
            }));
        }
        // Each device's own files stay in order.
        to_send.sort_by(|a, b| a.device_id.cmp(&b.device_id));
        self.unfinished.update_if(|u| {
            let changed = u.to_send != to_send;
            u.to_send = to_send;
            (changed, ())
        });
    }

    fn remember_folder(&mut self, folder: &Path) {
        let Some(folder) = folder.to_str().map(str::to_owned) else {
            return;
        };
        self.unfinished.update_if(|u| {
            if u.received_in.contains(&folder) {
                return (false, ());
            }
            u.received_in.push(folder);
            let too_many = u.received_in.len().saturating_sub(MAX_FOLDERS);
            u.received_in.drain(..too_many);
            (true, ())
        });
    }

    /// Now and then, remove halves of files that never came whole.
    fn remove_old_parts(&mut self) {
        if self
            .last_part_check
            .is_some_and(|t| t.elapsed() < PART_CHECK)
        {
            return;
        }
        self.last_part_check = Some(Instant::now());
        let received_in = &self.unfinished.get().received_in;
        let mut folders: Vec<PathBuf> = received_in.iter().map(PathBuf::from).collect();
        folders.push(self.shared.download_dir());
        // On its own thread: a network folder may take long to say that it is gone.
        spawn("hubba-parts", move || {
            for folder in folders {
                let removed = crate::model::remove_old_parts(&folder);
                if removed > 0 {
                    eprintln!(
                        "hubba: removed {removed} half-received file(s) in {}",
                        folder.display()
                    );
                }
            }
        });
    }

    /// Whether a paired device may browse our shared folders.
    fn browse_allowed(&self, id: &str) -> bool {
        self.settings
            .get()
            .paired(id)
            .is_some_and(|d| d.browse_files)
    }

    /// What we tell one paired device about browsing our files.
    fn files_msg(&self, id: &str) -> Msg {
        let d = self.settings.get().paired(id);
        Msg::Files {
            browse: d.is_some_and(|d| d.browse_files),
            add: d.is_some_and(PairedDevice::may_add_files),
        }
    }

    /// Tell every connected paired device whether it may browse our files (settings
    /// changed outside the window).
    fn broadcast_files(&self) {
        for (id, l) in &self.links {
            if self.shared.is_paired(id) {
                let _ = l.tx.send(LinkCmd::Send(self.files_msg(id)));
            }
        }
    }

    /// Why we can't ask `id` for its files right now, if we can't.
    fn files_unreachable(&self, id: &str) -> Option<String> {
        if !self.shared.is_paired(id) {
            Some("not paired".into())
        } else if !self.links.contains_key(id) {
            Some("not connected".into())
        } else {
            match self.remote_files.get(id).map(|f| f.0) {
                Some(true) => None,
                Some(false) => Some(format!(
                    "{} doesn't let this computer browse its files (turn it on there)",
                    self.name_of(id)
                )),
                None => Some("update hubba on that computer to browse its files".into()),
            }
        }
    }

    /// Ask a paired device what's in one of its folders.
    fn browse(&mut self, id: String, path: String, request: Option<u64>) {
        let b = Browsing {
            peer: id.clone(),
            path: path.clone(),
            request,
            sent: Instant::now(),
        };
        if let Some(why) = self.files_unreachable(&id) {
            self.browse_failed(b, why);
            return;
        }
        if path.len() > browse::MAX_PATH {
            self.browse_failed(b, "that path is too long".into());
            return;
        }
        if request.is_none() {
            // The Files page shows this folder now; older answers no longer count.
            self.browsing
                .retain(|_, b| b.request.is_some() || b.peer != id);
            let l = self.listings.entry(id.clone()).or_default();
            l.path.clone_from(&path);
            l.asked.clone_from(&path);
            l.loading = true;
        }
        let bid = self.shared.next_id();
        self.browsing.insert(bid, b);
        self.send_to(&id, Msg::Browse { id: bid, path });
    }

    fn browse_failed(&mut self, b: Browsing, error: String) {
        let result = BrowseResult {
            request: 0,
            device_id: b.peer,
            path: b.path.clone(),
            entries: Vec::new(),
            error,
            truncated: false,
            location: String::new(),
        };
        self.browse_answer(b.request, &b.path, result);
    }

    /// A listing (or why there is none) arrived. Agents' answers go to `browse.json`.
    /// `asked`: the path in the request (typed, perhaps), `result.path` where it is.
    fn browse_answer(&mut self, request: Option<u64>, asked: &str, result: BrowseResult) {
        if let Some(request) = request {
            self.browse_results.update(|r| {
                r.results.push(BrowseResult { request, ..result });
                let extra = r.results.len().saturating_sub(10);
                r.results.drain(..extra);
            });
        } else {
            // For the Files page, unless it has moved on to another folder meanwhile.
            let current = self.listings.get(&result.device_id);
            if current.is_none_or(|l| l.path == asked) {
                self.listings.insert(
                    result.device_id.clone(),
                    Listing {
                        path: result.path,
                        asked: asked.to_owned(),
                        entries: result.entries.into(),
                        error: result.error,
                        truncated: result.truncated,
                        loading: false,
                        location: result.location,
                    },
                );
            }
        }
    }

    /// List a folder on this computer for the Files page, off this thread.
    fn browse_here(&mut self, path: String) {
        self.here.path.clone_from(&path);
        self.here.asked.clone_from(&path);
        self.here.loading = true;
        let shared = self.shared.clone();
        spawn("hubba-files", move || {
            let access = shared.access();
            let listing = match access.locate(&path) {
                Ok(rel) => {
                    let (entries, truncated, error) = match access.list(&rel) {
                        Ok((e, t)) => (e, t, String::new()),
                        Err(e) => (Vec::new(), false, e),
                    };
                    Listing {
                        location: access.shown(&rel),
                        asked: path.clone(),
                        path: rel,
                        entries: entries.into(),
                        error,
                        truncated,
                        loading: false,
                    }
                }
                Err(error) => Listing {
                    path: path.clone(),
                    asked: path.clone(),
                    error,
                    ..Listing::default()
                },
            };
            let _ = shared.events.send(Event::HereListed {
                asked: path,
                listing,
            });
        });
    }

    /// Ask a paired device to send us one of its shared files; `into`: a folder here
    /// to put it in (else the download folder).
    fn fetch(&mut self, id: String, path: String, into: Option<String>) {
        let device = self.name_of(&id);
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let what = format!("Get {}", if name.is_empty() { "file" } else { name });
        if let Some(why) = self.files_unreachable(&id) {
            if self.shared.is_paired(&id) {
                self.record_result(&id, device, what, false, why);
            }
            return;
        }
        if let Some(folder) = into {
            self.shared
                .expect_file(&id, &crate::model::safe_file_name(name), folder);
        }
        let cid = self.remember_sent(&id, &device, &what);
        self.send_to(&id, Msg::Fetch { id: cid, path });
    }

    /// A paired device wants a folder listing (`fetch` false) or a file (`fetch` true)
    /// from our shared folders. The disk is read on its own thread; the answer goes
    /// straight to the link, and a file is sent like any other.
    fn serve_files(&mut self, peer: String, id: u64, path: String, fetch: bool) {
        let Some(tx) = self.links.get(&peer).map(|l| l.tx.clone()) else {
            return;
        };
        let answer =
            move |path: String, location: String, r: Result<(Vec<browse::Entry>, bool), String>| {
                let (entries, truncated, error) = match r {
                    Ok((e, t)) => (e, t, String::new()),
                    Err(e) => (Vec::new(), false, e),
                };
                Msg::Listing {
                    id,
                    path,
                    entries,
                    error,
                    truncated,
                    location,
                }
            };
        let refuse = |why: String| {
            if fetch {
                Msg::CommandResult {
                    id,
                    ok: false,
                    message: why,
                }
            } else {
                answer(path.clone(), String::new(), Err(why))
            }
        };
        if !self.browse_allowed(&peer) {
            let why = format!(
                "browsing files on {} is turned off for this device",
                self.shared.my_name()
            );
            let _ = tx.send(LinkCmd::Send(refuse(why)));
            return;
        }
        if self.serving.load(Ordering::Relaxed) >= MAX_SERVING {
            let _ = tx.send(LinkCmd::Send(refuse("busy, try again in a moment".into())));
            return;
        }
        self.serving.fetch_add(1, Ordering::Relaxed);
        let serving = self.serving.clone();
        // Never give out hubba's own data (it holds this computer's private key).
        let shared = self.shared.clone();
        spawn("hubba-files", move || {
            let access = shared.access();
            let events = &shared.events;
            let reply = if fetch {
                let (ok, message) = match access.locate(&path).and_then(|p| access.file(&p)) {
                    Ok(real) => {
                        let name = real
                            .file_name()
                            .map_or_default(|n| n.to_string_lossy().into_owned());
                        let _ = events.send(Event::Cmd(Command::SendFiles(peer, vec![real])));
                        (true, format!("sending {name}"))
                    }
                    Err(e) => (false, e),
                };
                Msg::CommandResult { id, ok, message }
            } else {
                // A typed path ("/home/me/Videos") is answered with where it is.
                match access.locate(&path) {
                    Ok(rel) => {
                        let listed = access.list(&rel);
                        let location = access.shown(&rel);
                        answer(rel, location, listed)
                    }
                    Err(e) => answer(path, String::new(), Err(e)),
                }
            };
            let _ = tx.send(LinkCmd::Send(reply));
            serving.fetch_sub(1, Ordering::Relaxed);
        });
    }

    /// Put this computer on the desk: from older versions' layout the first time, then
    /// with its name and monitors.
    fn start_desk(&mut self) {
        let me = self.shared.identity.fingerprint.clone();
        let fresh = self.settings.get().desk.devices.is_empty();
        if fresh && !self.monitors.is_empty() {
            let old = self.settings.get().screen_layout.clone();
            let desk = Desk::from_old_layout(&me, &self.monitors, &old);
            self.settings.update(|s| {
                s.desk = desk;
                s.screen_layout.clear();
            });
        }
        self.desk_info();
    }

    /// Tell the desk this computer's name and monitors, if they changed.
    fn desk_info(&mut self) {
        let me = self.shared.identity.fingerprint.clone();
        let name = self.shared.my_name();
        let monitors = self.monitors.clone();
        self.change_desk(|d| d.set_info(&me, &name, &monitors, crate::model::now_ms()));
    }

    /// Change the desk. If that changed it: save it, pass it on to paired devices and
    /// work out again where the mouse can go.
    fn change_desk(&mut self, f: impl FnOnce(&mut Desk) -> bool) {
        let me = self.shared.identity.fingerprint.clone();
        let mut desk = self.settings.get().desk.clone();
        let changed = f(&mut desk) | desk.place_new(&me);
        if !changed {
            return;
        }
        self.settings.update(|s| s.desk = desk);
        self.broadcast(&self.desk_msg());
        self.update_routes();
        self.publish();
    }

    fn desk_msg(&self) -> Msg {
        Msg::Desk {
            desk: self.settings.get().desk.clone(),
        }
    }

    /// What we tell a paired device it may do here. Our screen only goes to devices
    /// that may control it, and our scripts' names only to devices that may run them.
    fn commands_msg(&self, peer: &str) -> Msg {
        let s = self.settings.get();
        let allowed = s.may(peer, Access::Commands);
        Msg::Commands {
            links: Some(s.may(peer, Access::Links)),
            screen: self.screen.filter(|_| s.may(peer, Access::Control)),
            allowed,
            scripts: s
                .scripts
                .iter()
                .filter(|_| allowed)
                .map(|x| ScriptInfo {
                    id: x.id.clone(),
                    name: x.name.clone(),
                })
                .collect(),
            sends_input: Some(input::send_blocked().is_none()),
            assistant: (self.chats.hosting()).then(|| s.may(peer, Access::Assistant)),
        }
    }

    /// May this device chat with the assistant here?
    fn may_chat(&self, peer: &str) -> bool {
        self.chats.hosting() && self.settings.get().may(peer, Access::Assistant)
    }

    /// The assistant here, or a chat open here, has something for another device.
    fn on_chat(&mut self, post: Post) {
        match post {
            Post::Hosting => {
                self.broadcast_commands();
                self.publish();
            }
            Post::Ask { device, chat, ask } => {
                self.send_to(&device, Msg::AssistantAsk { chat, ask });
            }
            Post::Say {
                device,
                chat,
                event,
            } => {
                // One that may not anymore only hears that it is over.
                if event.is_none() || self.may_chat(&device) {
                    self.send_to(&device, Msg::AssistantSay { chat, event });
                }
            }
        }
    }

    /// Tell the mouse watcher where other devices' screens are now, and start or stop
    /// it.
    fn update_routes(&mut self) {
        let mut reachable: Vec<String> = self
            .remote_screens
            .keys()
            .filter(|id| self.shared.is_paired(id) && self.links.contains_key(*id))
            .cloned()
            .collect();
        reachable.sort();
        let me = &self.shared.identity.fingerprint;
        let targets = self
            .settings
            .get()
            .desk
            .targets(me, &self.monitors, &reachable);
        let links = targets
            .iter()
            .filter_map(|t| self.links.get(&t.id).map(|l| l.tx.clone()))
            .collect::<Vec<_>>();
        let any = !targets.is_empty();
        if let Ok(mut r) = self.routes.write() {
            *r = input::Routes {
                monitors: self.monitors.clone(),
                targets,
                links,
            };
        }
        if any && self.capture.is_none() {
            let events = self.shared.events.clone();
            self.capture = input::Capture::start(
                self.routes.clone(),
                Box::new(move |id: &str| {
                    let _ = events.send(Event::MouseCrossed(id.to_owned()));
                }),
            );
        } else if !any {
            self.capture = None;
        }
    }

    /// Tell each connected paired device what it may do here (after a change).
    fn broadcast_commands(&mut self) {
        self.update_controllers();
        for (id, l) in &self.links {
            if self.shared.is_paired(id) {
                let _ = l.tx.send(LinkCmd::Send(self.commands_msg(id)));
            }
        }
    }

    /// Hand the list of devices that may control this computer to the link threads.
    /// One that may not anymore lets go of whatever it held down, at once.
    fn update_controllers(&mut self) {
        let now = allowed(self.settings.get(), Access::Control);
        if let Ok(mut c) = self.shared.controllers.write() {
            for gone in c.difference(&now) {
                let _ = self.shared.input.send(InputIn::Gone(gone.clone()));
            }
            *c = now;
        }
        if let Some(id) = self.controlled_by.clone() {
            if !self.shared.may_control(&id) {
                self.controlled_by = None;
                self.publish();
            }
        }
    }

    /// Let a paired device do something here (or not), and tell it.
    fn set_access(&mut self, id: &str, what: Access, on: bool) {
        if self.settings.get().may(id, what) == on || self.settings.get().paired(id).is_none() {
            return;
        }
        self.settings.update(|s| {
            if let Some(d) = s.paired_mut(id) {
                d.set(what, on);
            }
        });
        if what == Access::Assistant && !on {
            self.chats.asked(id, ALL, Ask::Close);
        }
        self.broadcast_commands();
        self.publish();
    }

    /// Send a message to every connected paired device.
    fn broadcast(&self, msg: &Msg) {
        for (id, l) in &self.links {
            if self.shared.is_paired(id) {
                let _ = l.tx.send(LinkCmd::Send(msg.clone()));
            }
        }
    }

    /// Tell a device our battery, if we have one (without one there's nothing to say:
    /// it starts out not knowing any).
    fn send_battery(&self, id: &str) {
        if self.battery.is_some() {
            self.send_to(
                id,
                Msg::Battery {
                    battery: self.battery,
                },
            );
        }
    }

    /// Note a command sent to a device, to show its answer. Answers that never come (the
    /// device went away) are forgotten after a while: ids only grow, so the smallest is
    /// the oldest.
    fn remember_sent(&mut self, id: &str, device: &str, what: &str) -> u64 {
        let cid = self.shared.next_id();
        self.sent_commands
            .insert(cid, (id.to_owned(), device.to_owned(), what.to_owned()));
        while self.sent_commands.len() > 50 {
            let Some(&oldest) = self.sent_commands.keys().min() else {
                break;
            };
            self.sent_commands.remove(&oldest);
            self.sent_links.remove(&oldest);
        }
        cid
    }

    /// "Lock", "Shut down", or a script's name.
    fn remote_label(&self, peer: &str, action: &Run) -> String {
        match action {
            Run::Script(sid) => self
                .remote_commands
                .get(peer)
                .and_then(|(_, list)| list.iter().find(|s| &s.id == sid))
                .map_or_else(|| "script".into(), |s| s.name.clone()),
            a => a.label().into(),
        }
    }

    fn record_result(
        &mut self,
        id: &str,
        device: String,
        command: String,
        ok: bool,
        message: String,
    ) {
        let text = if ok {
            format!("{device}: {command} ✔")
        } else {
            format!("{device}: {command} failed ({message})")
        };
        self.notice_about(id, text);
        self.command_results.push(CommandResult {
            at: now_unix(),
            device,
            command,
            ok,
            message,
        });
        if self.command_results.len() > 10 {
            self.command_results.remove(0);
        }
    }

    /// A paired device asked us to run something.
    fn run_for(&mut self, peer: String, id: u64, action: &str) {
        let reply = |ok: bool, message: String| Msg::CommandResult { id, ok, message };
        let settings = self.settings.get();
        if !settings.may(&peer, Access::Commands) {
            let msg = reply(
                false,
                "that computer doesn't let this one run commands".into(),
            );
            self.send_to(&peer, msg);
            return;
        }
        let Some(action) = Run::parse(action) else {
            self.send_to(&peer, reply(false, "unknown command".into()));
            return;
        };
        let scripts = settings.scripts.clone();
        let what = match &action {
            Run::Script(sid) => scripts
                .iter()
                .find(|s| &s.id == sid)
                .map_or_else(|| "script".into(), |s| s.name.clone()),
            a => a.label().into(),
        };
        self.notice_about(
            &peer,
            format!("{} ran \"{what}\" here.", self.name_of(&peer)),
        );
        // Answer first for actions that may end this program before it can reply.
        let early = matches!(action, Run::Restart | Run::Shutdown | Run::Sleep);
        if early {
            self.send_to(&peer, reply(true, format!("{what} started.")));
        }
        let events = self.shared.events.clone();
        spawn("hubba-command", move || {
            // Give the answer a moment to leave before the computer goes away.
            if early {
                std::thread::sleep(Duration::from_millis(500));
            }
            let result = commands::run(&action, &scripts);
            if !early || result.is_err() {
                let _ = events.send(Event::RanCommand { peer, id, result });
            }
        });
    }

    /// Ask a paired device to open a web link.
    fn send_link(&mut self, id: String, url: String) {
        if !self.shared.is_paired(&id) {
            return;
        }
        let device = self.name_of(&id);
        let typed = url;
        let url = match links::normalize(&typed) {
            Ok(u) => u,
            Err(e) => {
                self.link_failed(&id, typed);
                self.notice_about(&id, format!("Can't send that link: {e}."));
                return;
            }
        };
        let what = format!("Open {}", links::short(&url));
        if !self.links.contains_key(&id) {
            self.link_failed(&id, typed);
            self.record_result(&id, device.clone(), what, false, "not connected".into());
            self.notice_about(&id, format!("{device} is not connected."));
            return;
        }
        if !self.remote_links.contains_key(&id) {
            self.link_failed(&id, typed);
            let msg = "update hubba on that computer to open links there".to_string();
            self.record_result(&id, device, what, false, msg);
            return;
        }
        let cid = self.remember_sent(&id, &device, &what);
        self.sent_links.insert(cid, (id.clone(), typed));
        self.send_to(&id, Msg::OpenLink { id: cid, url });
        self.notice_about(&id, format!("Sent \"{what}\" to {device}…"));
    }

    /// The device said whether it opened a link we sent, if `id` is one.
    fn link_answered(&mut self, id: u64, ok: bool) {
        if let Some((peer, url)) = self.sent_links.remove(&id).filter(|_| !ok) {
            self.link_failed(&peer, url);
        }
    }

    /// Tell the page, so the person doesn't have to find the link again.
    fn link_failed(&mut self, device: &str, url: String) {
        self.failed_link = FailedLink {
            count: self.failed_link.count + 1,
            device: device.to_owned(),
            url,
        };
    }

    /// A paired device asked us to open a link.
    fn open_for(&mut self, peer: String, id: u64, url: &str) {
        let reply = |ok: bool, message: String| Msg::CommandResult { id, ok, message };
        if !self.settings.get().may(&peer, Access::Links) {
            let msg = reply(
                false,
                "that computer doesn't let this one open links".into(),
            );
            self.send_to(&peer, msg);
            return;
        }
        let result = links::normalize(url).and_then(|u| links::open(&u).map(|()| u));
        let msg = match result {
            Ok(u) => {
                self.notice_about(
                    &peer,
                    format!("{} opened {} here.", self.name_of(&peer), links::short(&u)),
                );
                reply(true, "opened in the browser".into())
            }
            Err(e) => reply(false, e),
        };
        self.send_to(&peer, msg);
    }

    /// Paired, and task sync with it isn't switched off. (A phone has no switch for it. Its
    /// first version had no tasks either, and noted `false` for whoever it was paired with.)
    fn syncs_with(&self, id: &str) -> bool {
        let paired = self.settings.get().paired(id);
        paired.is_some_and(|d| d.sync_tasks || cfg!(feature = "phone"))
    }

    fn add_paired(&mut self, id: &str) {
        self.pairing.remove(id);
        let id3 = id.to_owned();
        self.settings
            .update(|s| s.forgotten.retain(|f| f.id != id3));
        let name = self.name_of(id);
        let link = self.links.get(id);
        let ip = link.map(|l| l.addr.ip());
        let addr = link.map_or_default(|l| l.reach.to_string());
        self.asks.forgive(id, ip);
        let id2 = id.to_owned();
        self.settings.update(|s| {
            if s.paired(&id2).is_none() {
                s.paired.push(PairedDevice {
                    id: id2.clone(),
                    name: name.clone(),
                    last_addr: addr,
                    paired_at: now_unix(),
                    last_seen: now_unix(),
                    sync_tasks: true,
                    browse_files: false,
                    add_files: false,
                    files_split: None,
                    control: false,
                    run_commands: false,
                    open_links: false,
                    use_assistant: false,
                });
            }
        });
        if let Ok(mut p) = self.shared.paired.write() {
            p.insert(id.to_owned());
        }
        self.update_known_ips();
        self.notice_about(id, format!("Paired with {name}."));
        // What we allow here (commands, links, mouse and keyboard) is only sent to paired
        // devices: the link came up before the pairing, so send it now. Otherwise the
        // other side only learns it at the next reconnect. The same goes for a new name.
        self.send_to(id, self.shared.hello());
        self.send_to(id, self.desk_msg());
        self.send_to(id, self.commands_msg(id));
        self.send_to(id, self.files_msg(id));
        self.send_battery(id);
        self.update_clipboard_active();
        self.push_sync();
    }

    /// Hand the addresses of paired devices to the listener.
    fn update_known_ips(&self) {
        if let Ok(mut k) = self.shared.known_ips.write() {
            *k = known_ips(self.settings.get());
        }
    }

    /// A stranger wants to pair: may it bother our user with that now?
    fn may_ask(&mut self, peer: &str) -> bool {
        let Some(ip) = self.links.get(peer).map(|l| l.addr.ip()) else {
            return false;
        };
        self.asks.ask(peer, ip, Instant::now())
    }

    /// Our user's yes only counts while that pairing is going on.
    fn update_confirmed(&self) {
        if let Ok(mut c) = self.shared.confirmed.write() {
            c.retain(|id| self.pairing.get(id).is_some_and(|r| r.confirmed));
        }
    }

    fn remove_paired(&mut self, id: &str) {
        let id2 = id.to_owned();
        self.settings.update(|s| s.paired.retain(|d| d.id != id2));
        if let Ok(mut p) = self.shared.paired.write() {
            p.remove(id);
        }
        // The connection may stay (to pair again), but nothing it said counts any more.
        self.forget_told(id, link::NOT_PAIRED);
        if let Some(l) = self.links.get(id) {
            let _ = l.tx.send(LinkCmd::Unpaired);
        }
        for t in &mut self.transfers {
            if t.key.peer == id && !t.state.finished() {
                t.state = TransferState::Failed(link::NOT_PAIRED.into());
                t.finished_at = now_unix();
            }
        }
        self.update_known_ips();
        self.queued.remove(id);
        self.save_queue();
        self.pairing.remove(id);
        // Right now, not at the next tick: until then it would still be trusted, and not
        // be told that it's unpaired if it came back within that second.
        self.update_confirmed();
        self.listings.remove(id);
        self.update_adders();
        self.update_controllers();
        self.update_clipboard_active();
    }

    /// Ask a connected device to pair: send our commitment (see `Msg::PairRequest`).
    fn start_pairing(&mut self, id: &str) {
        if self.shared.is_paired(id) || self.pairing.contains_key(id) {
            return;
        }
        // One at a time (T-149).
        if let Some(other) = self.pairing.keys().next() {
            self.notice(format!(
                "Finish the pairing with {} first.",
                self.name_of(other)
            ));
            return;
        }
        let Some(link) = self.links.get(id) else {
            return;
        };
        if wire::build_of(&link.app).is_some_and(|b| b < SAFE_PAIRING_BUILD) {
            self.notice(too_old_to_pair(&self.name_of(id)));
            return;
        }
        let Some(run) = PairRun::new(false, true, None) else {
            return;
        };
        self.send_to(
            id,
            Msg::PairRequest {
                commit: Some(pair_commit(&run.mine)),
            },
        );
        self.pairing.insert(id.to_owned(), run);
    }

    /// They asked to pair: answer with our random number. Their own comes after it.
    fn on_pair_request(&mut self, peer: &str, commit: String) {
        if commit.len() != 64 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let ours = match self.pairing.get(peer) {
            // We both clicked Pair at the same moment: the device with the lower id
            // leads, the other answers it.
            Some(r) if r.initiator && r.theirs.is_none() => {
                if self.shared.identity.fingerprint.as_str() < peer {
                    return;
                }
                true
            }
            Some(_) => return,
            None => false,
        };
        // One at a time, and not over and over (T-149).
        if !ours && (!self.pairing.is_empty() || !self.may_ask(peer)) {
            self.send_to(peer, Msg::PairReject { later: true });
            return;
        }
        let Some(run) = PairRun::new(!ours, false, Some(commit.to_ascii_lowercase())) else {
            return;
        };
        self.send_to(
            peer,
            Msg::PairNonce {
                nonce: crate::crypto::hex(&run.mine),
            },
        );
        self.pairing.insert(peer.to_owned(), run);
    }

    /// Their random number came: now both screens can show the code.
    fn on_pair_nonce(&mut self, peer: &str, nonce: &str) {
        let Some(channel) = self.links.get(peer).map(|l| l.channel) else {
            return;
        };
        let me = self.shared.identity.fingerprint.clone();
        let Some(run) = self.pairing.get_mut(peer) else {
            return;
        };
        if run.theirs.is_some() {
            return;
        }
        let theirs = unhex(nonce).filter(|n| n.len() == crate::crypto::PAIR_NONCE);
        let ok = theirs.as_ref().is_some_and(|n| {
            run.initiator || run.commit.as_deref() == Some(pair_commit(n).as_str())
        });
        let Some(theirs) = theirs.filter(|_| ok) else {
            // Not the number they committed to: someone in between, or a broken
            // version. Never show a code for it.
            self.pairing.remove(peer);
            self.send_to(peer, Msg::PairReject { later: false });
            self.notice(format!(
                "Pairing with {} stopped: its code check didn't add up. Try again.",
                self.name_of(peer)
            ));
            return;
        };
        run.code = Some(pairing_code(&channel, (&me, &run.mine), (peer, &theirs)));
        run.theirs = Some(theirs);
        if run.initiator {
            let nonce = crate::crypto::hex(&run.mine);
            self.send_to(peer, Msg::PairNonce { nonce });
        }
    }

    /// Paired once both users said the code matches.
    fn finish_pairing(&mut self, peer: &str) {
        if self
            .pairing
            .get(peer)
            .is_some_and(|r| r.confirmed && r.they_confirmed)
        {
            self.add_paired(peer);
        }
    }

    /// The person says this device is lost or stolen.
    fn forget_lost(&mut self, id: &str) {
        if id == self.shared.identity.fingerprint || id.len() != 64 {
            return;
        }
        let name = self.name_of(id);
        self.drop_device(id);
        let entry = wire::ForgottenDevice {
            id: id.to_owned(),
            name: name.clone(),
            at: now_unix(),
        };
        self.settings.update(|s| s.remember_forgotten(entry));
        self.notice(format!(
            "Forgot {name}. Your other devices forget it too as soon as they're connected."
        ));
        self.send_forgotten(None);
    }

    /// Unpair a device and cut its connection now.
    fn drop_device(&mut self, id: &str) {
        self.send_to(id, Msg::Unpair);
        self.remove_paired(id);
        self.cut_link(id);
        self.pair_when_up.remove(id);
    }

    /// Close the connection to a device now.
    fn cut_link(&mut self, id: &str) {
        if let Some(l) = self.links.get(id) {
            let _ = l.tx.send(LinkCmd::Close);
            self.forget_link(id);
        }
    }

    /// A paired device passed on its list of lost devices.
    fn on_forgotten(&mut self, peer: &str, devices: Vec<wire::ForgottenDevice>) {
        let me = self.shared.identity.fingerprint.clone();
        let from = self.name_of(peer);
        let mut grew = false;
        for f in devices.into_iter().take(MAX_FORGOTTEN) {
            let id_ok = f.id.len() == 64 && f.id.bytes().all(|b| b.is_ascii_hexdigit());
            if !id_ok || f.id == me || f.id == peer {
                continue;
            }
            if let Some(p) = self.settings.get().paired(&f.id) {
                // Paired again here after it was found: that wins.
                if p.paired_at > f.at {
                    continue;
                }
                let name = p.name.clone();
                self.drop_device(&f.id);
                self.notice(format!(
                    "{from} said {name} is lost or stolen, so it was forgotten here too."
                ));
            }
            let entry = wire::ForgottenDevice {
                name: wire::clean_name(&f.name),
                ..f
            };
            let mut added = false;
            self.settings
                .update(|s| added = s.remember_forgotten(entry));
            grew |= added;
        }
        if grew {
            self.send_forgotten(Some(peer));
        }
    }

    /// Our list of lost devices, for paired devices (None: there are none).
    fn forgotten_msg(&self) -> Option<Msg> {
        let devices = self.settings.get().forgotten.clone();
        (!devices.is_empty()).then_some(Msg::Forgotten { devices })
    }

    /// Pass the list of lost devices to every connected paired device but `except`.
    fn send_forgotten(&self, except: Option<&str>) {
        let Some(msg) = self.forgotten_msg() else {
            return;
        };
        for id in self.links.keys() {
            if Some(id.as_str()) != except && self.shared.is_paired(id) {
                self.send_to(id, msg.clone());
            }
        }
    }

    fn send_to(&self, id: &str, msg: Msg) {
        if let Some(l) = self.links.get(id) {
            let _ = l.tx.send(LinkCmd::Send(msg));
        }
    }

    fn name_of(&self, id: &str) -> String {
        self.links
            .get(id)
            .map(|l| l.name.clone())
            .or_else(|| self.settings.get().paired(id).map(|d| d.name.clone()))
            .or_else(|| self.discovered.get(id).map(|d| d.name.clone()))
            .unwrap_or_else(|| crate::crypto::short_id(id))
    }

    fn say_hiding(&mut self) {
        self.notice(if self.networks.is_empty() {
            "This computer isn't on a network.".into()
        } else {
            "hubba hides on this network, because you haven't said you trust it.".into()
        });
    }

    fn notice(&mut self, text: String) {
        self.add_notice(None, text);
    }

    /// The same about a paired device: shown on its card.
    fn notice_about(&mut self, id: &str, text: String) {
        self.add_notice(Some(id.to_owned()), text);
    }

    fn add_notice(&mut self, about: Option<String>, text: String) {
        self.notices.push(Notice {
            at: now_unix(),
            text,
            about,
        });
        if self.notices.len() > 5 {
            self.notices.remove(0);
        }
    }

    fn update_clipboard_active(&self) {
        let any = self.settings.get().clipboard_sync
            && self.links.keys().any(|id| self.shared.is_paired(id));
        let _ = self.clip_tx.send(ClipReq::Watch(any));
    }

    fn devices(&self) -> Vec<DeviceView> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let paired = self.settings.get().paired.clone();
        let ids = paired
            .iter()
            .map(|d| d.id.clone())
            .chain(self.links.keys().cloned())
            .chain(self.discovered.keys().cloned());
        for id in ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            let p = paired.iter().find(|d| d.id == id);
            let link = self.links.get(&id);
            let pairing = match self.pairing.get(&id) {
                Some(r) => {
                    let code = r.code.clone().unwrap_or_default();
                    let confirmed = r.confirmed;
                    if r.incoming {
                        Pairing::Incoming { code, confirmed }
                    } else {
                        Pairing::Outgoing { code, confirmed }
                    }
                }
                None if self.pair_when_up.contains(&id) => Pairing::Outgoing {
                    code: String::new(),
                    confirmed: false,
                },
                None => Pairing::None,
            };
            out.push(DeviceView {
                name: self.name_of(&id),
                paired: p.is_some(),
                connected: link.is_some(),
                address: link
                    .map(|l| l.addr.ip().to_string())
                    .or_else(|| self.discovered.get(&id).map(|d| d.addr.ip().to_string()))
                    .unwrap_or_default(),
                last_seen: if link.is_some() {
                    now_unix()
                } else {
                    p.map_or(0, |d| d.last_seen)
                },
                pairing,
                forgotten_at: if p.is_some() {
                    None
                } else {
                    self.settings.get().forgotten_at(&id)
                },
                commands_allowed: self.remote_commands.get(&id).map(|r| r.0),
                links_allowed: self.remote_links.get(&id).copied(),
                screen: self.remote_screens.get(&id).copied(),
                battery: self.remote_batteries.get(&id).copied(),
                files_browsable: self.remote_files.get(&id).map(|f| f.0),
                files_addable: self.remote_files.get(&id).is_some_and(|f| f.1),
                controls_mine: p.is_some_and(|d| d.control),
                runs_mine: p.is_some_and(|d| d.run_commands),
                opens_mine: p.is_some_and(|d| d.open_links),
                chats_mine: p.is_some_and(|d| d.use_assistant),
                sends_input: self.remote_sends_input.get(&id).copied(),
                browses_mine: p.is_some_and(|d| d.browse_files),
                adds_mine: p.is_some_and(|d| d.add_files),
                files_split: p.and_then(|d| d.files_split).unwrap_or(0.5),
                scripts: self
                    .remote_commands
                    .get(&id)
                    .map_or_default(|r| r.1.clone()),
                sync_tasks: p.is_some_and(|d| d.sync_tasks),
                app: link.map_or_default(|l| l.app.clone()),
                compat: link.map_or(Compat::Same, |l| Compat::of(l.proto, &l.app)),
                id,
            });
        }
        out
    }

    /// Show or hide the bar to match who controls this computer.
    fn update_bar(&mut self) {
        let shows = self.controlled_by.as_ref().map(|id| self.name_of(id));
        if shows == self.bar_shows {
            return;
        }
        if self.bar.is_none() && shows.is_some() {
            let events = self.shared.events.clone();
            self.bar = crate::bar::Bar::start(Box::new(move || {
                let _ = events.send(Event::StopControl);
            }));
        }
        if let Some(bar) = &self.bar {
            bar.show(shows.as_deref());
        }
        self.bar_shows = shows;
    }

    /// Copy the state to the UI and to `status.json` (for agents).
    fn publish(&mut self) {
        self.update_bar();
        let devices = self.devices();
        let networks = self.network_views();
        let mut problems = self.not_synced_texts();
        problems.extend_from_slice(&self.problems);
        let snapshot = Snapshot {
            running: true,
            updated: 0,
            my_name: self.shared.my_name(),
            my_id: self.shared.identity.fingerprint.clone(),
            port: self.shared.port.load(Ordering::Relaxed),
            devices: devices.iter().map(snapshot_device).collect(),
            transfers: self.transfers.iter().map(snapshot_transfer).collect(),
            problems: problems.clone(),
            command_results: self.command_results.clone(),
            controlled_by: self.controlled_by.as_ref().map(|id| self.name_of(id)),
            hidden: self.shared.gate.is_hiding(),
            networks: networks.iter().map(snapshot_network).collect(),
        };
        let mut old = self.snapshot.get().clone();
        old.updated = 0;
        if old != snapshot {
            self.snapshot.update(|s| {
                *s = snapshot;
                s.updated = now_unix();
            });
        }
        let st = Status {
            running: true,
            my_name: self.shared.my_name(),
            my_id: self.shared.identity.fingerprint.clone(),
            port: self.shared.port.load(Ordering::Relaxed),
            clipboard_sync: self.settings.get().clipboard_sync,
            notify_on_receive: self.settings.get().notify_on_receive,
            download_dir: self.shared.download_dir(),
            devices,
            transfers: self.transfers.clone(),
            problems,
            not_synced: self.not_synced.len(),
            notices: self.notices.clone(),
            failed_link: self.failed_link.clone(),
            last_clipboard_from: self.last_clipboard_from.clone(),
            controlled_by: self
                .controlled_by
                .as_ref()
                .map(|id| (id.clone(), self.name_of(id))),
            networks,
            desk: self.settings.get().desk.clone(),
            scripts: self.settings.get().scripts.clone(),
            assistant: self.chats.hosting(),
            battery: self.battery,
            listings: self.listings.clone(),
            here: self.here.clone(),
        };
        if let Ok(mut s) = self.status.lock() {
            *s = st;
        }
        if let Ok(r) = self.repaint.lock() {
            if let Some(ctx) = r.as_ref() {
                ctx.request_repaint();
            }
        }
        self.window.request_repaint();
        #[cfg(feature = "phone")]
        crate::phone::changed();
    }
}

/// "192.168.1.20", "192.168.1.20:41821" or "laptop.local".
pub fn parse_address(text: &str) -> Option<SocketAddr> {
    use std::net::ToSocketAddrs;
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(a) = t.parse::<SocketAddr>() {
        return Some(a);
    }
    if let Ok(ip) = t.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, wire::LINK_PORT));
    }
    let with_port = if t.contains(':') {
        t.to_owned()
    } else {
        format!("{t}:{}", wire::LINK_PORT)
    };
    with_port
        .to_socket_addrs()
        .ok()?
        .find(std::net::SocketAddr::is_ipv4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_transfer_again_is_not_a_second_copy() {
        let dir = std::env::temp_dir().join(format!("hubba-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join(".part");
        let mut saved = Saved::default();
        let mut comes = |transfer, sha| {
            std::fs::write(&part, "hello").unwrap();
            let at = saved
                .keep(("deck", transfer, sha), &part, &dir, "a.txt")
                .unwrap();
            assert!(!part.exists());
            at.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(comes(1, "x"), "a.txt");
        assert_eq!(comes(1, "x"), "a.txt");
        assert_eq!(comes(2, "x"), "a (2).txt", "sent once more on purpose");
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        assert_eq!(comes(1, "x"), "a.txt", "it was gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Files copied from another computer into a folder: the ones that started more than
    /// ten minutes after they were asked for, and the ones that were interrupted, ended
    /// up in the download folder.
    #[test]
    fn a_file_asked_for_lands_in_its_folder_however_long_it_takes() {
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let mut e = Expected::default();
        for name in ["film.mkv", "last.mkv", "never.mkv"] {
            e.ask("deck", name, "/films".into(), start);
        }
        e.ask("laptop", "other.txt", "/docs".into(), start);
        let films = Some("/films".to_owned());
        assert_eq!(e.offered("deck", "film.mkv", 7, at(1)), films);
        // It takes half an hour, and the connection breaks on the way.
        for m in 2..30 {
            e.moved_on("deck", 7, false, at(m));
        }
        assert_eq!(e.offered("deck", "film.mkv", 7, at(200)), films);
        e.moved_on("deck", 7, true, at(201));
        assert_eq!(e.offered("deck", "film.mkv", 7, at(202)), None, "it came");
        // The other device sent nothing for long: what it sends now isn't that file.
        assert_eq!(e.offered("laptop", "other.txt", 8, at(12)), None);

        let mut e = Expected::default();
        for name in ["film.mkv", "last.mkv"] {
            e.ask("deck", name, "/films".into(), start);
        }
        assert_eq!(e.offered("deck", "film.mkv", 7, at(1)), films);
        for m in 2..30 {
            e.moved_on("deck", 7, m == 29, at(m));
        }
        assert_eq!(e.offered("deck", "last.mkv", 9, at(30)), films);
        assert_eq!(
            e.offered("deck", "last.mkv", 10, at(31)),
            None,
            "another one"
        );
    }

    #[test]
    fn only_links_over_a_lost_address_are_cut_off() {
        let ip = |s: &str| Some(s.parse().unwrap());
        let wifi = [Ipv4Addr::new(192, 168, 1, 20)];
        assert!(cut_off(ip("192.168.1.20"), &wifi));
        assert!(cut_off(ip("::ffff:192.168.1.20"), &wifi));
        assert!(
            !cut_off(ip("10.8.0.2"), &wifi),
            "over a VPN that is still up"
        );
        assert!(!cut_off(ip("127.0.0.1"), &wifi));
        assert!(cut_off(ip("fe80::1"), &wifi));
        assert!(!cut_off(ip("fe80::1"), &[]), "only new addresses came");
    }

    #[test]
    fn a_sleeping_computer_is_not_a_closed_window() {
        let mut s = Silence::default();
        assert!(!s.too_long(true, TICK));
        assert!(!s.too_long(false, Duration::from_hours(8)), "a night");
        assert!(!s.too_long(true, IDLE_TICK));
        // Nobody calls for minutes on end.
        let rounds = (1..1000).find(|_| s.too_long(false, IDLE_TICK)).unwrap();
        assert_eq!(IDLE_TICK * (rounds - 1), HEARTBEAT_TIMEOUT);
    }

    #[test]
    fn addresses() {
        assert_eq!(
            parse_address("192.168.1.20"),
            Some("192.168.1.20:41821".parse().unwrap())
        );
        assert_eq!(
            parse_address(" 10.0.0.2:5000 "),
            Some("10.0.0.2:5000".parse().unwrap())
        );
        assert_eq!(parse_address(""), None);
    }
}
