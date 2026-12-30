//! hubba on a phone: the same network service as on a computer, without its window.
//!
//! The app around it (`android/`) draws the screen and knows the phone. It tells us what
//! a computer finds out by itself ([`set_networks`], [`set_battery`]), asks for things
//! with [`Phone::command`], sleeps in [`wait`] until something changed, and then reads
//! [`Phone::state`] and [`take_happened`]. Everything goes as JSON text, so the bridge to
//! the app stays small.
//!
//! What a phone is asked about stays the person's to answer, like on a computer: whether
//! a network is theirs and whether the pairing codes match. The app may only send
//! [`Ask::AcceptPair`] and [`Ask::TrustNetwork`] when the person pressed the button.

use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hubba_core::serde_json::{self, json, Value};
use hubba_core::PluginContext;
use serde::{Deserialize, Serialize};

use crate::battery::Battery;
use crate::model::Access;
use crate::net::Kind;
use crate::service::{
    Command, DeviceView, Pairing, Service, TransferKey, TransferState, TransferView, Whereabouts,
};

/// A network the phone is on, as its system tells it.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct PhoneNetwork {
    /// "wlan0".
    pub adapter: String,
    pub router: Ipv4Addr,
    /// Stands for this one connection to it, and is another one after every reconnect.
    /// A phone doesn't tell apps the router's hardware address, which is how a computer
    /// knows a network again. An address range is no proof (half of all networks are
    /// 192.168.1.x), so what the person says counts for one connection. On a network they
    /// said nothing about, the phone only talks to devices it is paired with (see
    /// [`crate::net::Use::Quiet`]): they only have to be asked before it looks for new ones.
    pub connection: String,
    #[serde(default)]
    pub kind: Option<Kind>,
}

/// Something the app should do something about.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Happened {
    /// A file arrived whole, at `path` in the folder given to [`Phone::start`].
    File {
        from: String,
        name: String,
        path: PathBuf,
    },
    /// Another device sent this text for the clipboard.
    Clipboard { text: String },
}

/// What the app can ask for.
#[derive(Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Ask {
    Pair {
        device: String,
    },
    /// The person says both screens show the same code.
    AcceptPair {
        device: String,
    },
    RejectPair {
        device: String,
    },
    Unpair {
        device: String,
    },
    SendFiles {
        device: String,
        files: Vec<PathBuf>,
    },
    SendText {
        device: String,
        text: String,
    },
    Cancel {
        device: String,
        id: u64,
        incoming: bool,
    },
    ClearFinished,
    ConnectTo {
        address: String,
    },
    Rescan,
    /// The person says this network is theirs (or not).
    TrustNetwork {
        network: String,
        yes: bool,
    },
}

/// How looking for computers goes, for the screen: without it nobody can tell whether the
/// phone looks at all, or whether nobody answers.
#[derive(Serialize, Clone, Copy)]
pub(crate) struct Search {
    /// Times the phone said "here I am", which computers answer.
    pub asked: u32,
    /// Times another device said it.
    pub answers: u32,
    /// Times something came that wasn't from the phone's own network.
    pub ignored: u32,
}

/// What the app told us, and what it hasn't fetched yet.
struct Around {
    name: Option<String>,
    arrivals: Option<PathBuf>,
    networks: Vec<PhoneNetwork>,
    battery: Option<Battery>,
    search: Search,
    happened: VecDeque<Happened>,
    /// Goes up with every change.
    version: u64,
}

static AROUND: Mutex<Around> = Mutex::new(Around {
    name: None,
    arrivals: None,
    networks: Vec::new(),
    battery: None,
    search: Search {
        asked: 0,
        answers: 0,
        ignored: 0,
    },
    happened: VecDeque::new(),
    version: 0,
});
static CHANGED: Condvar = Condvar::new();

/// If the app never fetches them, the oldest go.
const MAX_HAPPENED: usize = 1000;

fn around() -> MutexGuard<'static, Around> {
    AROUND.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Something the screen shows has changed: [`wait`] ends.
pub fn changed() {
    around().version += 1;
    CHANGED.notify_all();
}

pub(crate) fn happened(what: Happened) {
    let mut a = around();
    if a.happened.len() >= MAX_HAPPENED {
        a.happened.pop_front();
    }
    a.happened.push_back(what);
    a.version += 1;
    drop(a);
    CHANGED.notify_all();
}

pub(crate) fn searched(what: impl FnOnce(&mut Search)) {
    let mut a = around();
    what(&mut a.search);
    a.version += 1;
    drop(a);
    CHANGED.notify_all();
}

pub(crate) fn name() -> Option<String> {
    around().name.clone()
}

pub(crate) fn arrivals() -> Option<PathBuf> {
    around().arrivals.clone()
}

pub(crate) fn battery() -> Option<Battery> {
    around().battery
}

/// Sleep until something changed after `seen` (or `most` has passed). Returns the number
/// to pass next time.
pub fn wait(seen: u64, most: Duration) -> u64 {
    let (a, _) = CHANGED
        .wait_timeout_while(around(), most, |a| a.version == seen)
        .unwrap_or_else(PoisonError::into_inner);
    a.version
}

/// What happened since the last call, oldest first, as a JSON list of [`Happened`].
pub fn take_happened() -> String {
    let list: Vec<Happened> = around().happened.drain(..).collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

pub fn set_battery(percent: u8, charging: bool) {
    around().battery = Battery { percent, charging }.checked();
}

/// What `net.rs` asks the system on a computer.
pub(crate) mod os {
    use super::{around, Ipv4Addr, Kind};
    use crate::net::{Mac, Router};

    pub fn kind_of(adapter: &str) -> Option<Kind> {
        let a = around();
        a.networks.iter().find(|n| n.adapter == adapter)?.kind
    }

    pub fn routers() -> Vec<Router> {
        let router = |n: &super::PhoneNetwork| Router {
            adapter: n.adapter.clone(),
            ip: n.router,
        };
        around().networks.iter().map(router).collect()
    }

    /// Not the router's own address, but a number for this connection to it in the same
    /// form (see [`super::PhoneNetwork::connection`]).
    pub fn mac_of(adapter: &str, _ours: Ipv4Addr, router: Ipv4Addr) -> Option<Mac> {
        let a = around();
        let n = a
            .networks
            .iter()
            .find(|n| n.adapter == adapter && n.router == router)?;
        let [_, _, mac @ ..] = hubba_core::sync::hash64(n.connection.as_bytes()).to_be_bytes();
        let mut mac: Mac = mac;
        // "Made up here", in the way hardware addresses say that.
        mac[0] = mac[0] & !1 | 2;
        Some(mac)
    }

    /// Android only tells apps that may see where the person is.
    pub fn name_of(_: &str) -> Option<String> {
        None
    }
}

impl hubba_core::chat::phone::Devices for Phone {
    fn paired(&self) -> Vec<hubba_core::chat::phone::Device> {
        let devices = self.service.status().devices;
        (devices.iter().filter(|d| d.paired))
            .map(|d| hubba_core::chat::phone::Device {
                id: d.id.clone(),
                name: d.name.clone(),
                connected: d.connected,
                battery: d.battery.map(|b| b.percent),
            })
            .collect()
    }

    fn send_text(&self, device: &str, text: &str) -> Result<(), String> {
        let send = Command::SendText(device.to_owned(), text.to_owned());
        self.service.send(send);
        Ok(())
    }
}

/// The network service, running until dropped.
pub struct Phone {
    service: Service,
}

impl Phone {
    /// `ctx`: the app's own folder, and what its plugins share with other devices (with
    /// [`PluginContext::with_background_services`]). `arrivals`: where received files are
    /// put. `name`: what other devices see.
    pub fn start(ctx: &PluginContext, arrivals: PathBuf, name: &str) -> Result<Self, String> {
        {
            let mut a = around();
            a.name = Some(crate::wire::clean_name(name));
            a.arrivals = Some(arrivals);
        }
        let service = Service::start(ctx)?;
        Ok(Self { service })
    }

    /// The networks the phone is on now, as a JSON list of [`PhoneNetwork`]: wifi and
    /// cable, never the mobile network.
    pub fn set_networks(&self, networks: &str) -> Result<(), String> {
        around().networks = serde_json::from_str(networks).map_err(|e| e.to_string())?;
        self.service.look_around();
        Ok(())
    }

    /// `ask`: an [`Ask`] as JSON.
    pub fn command(&self, ask: &str) -> Result<(), String> {
        let ask: Ask = serde_json::from_str(ask).map_err(|e| e.to_string())?;
        self.service.send(match ask {
            Ask::Pair { device } => Command::Pair(device),
            Ask::AcceptPair { device } => Command::AcceptPair(device),
            Ask::RejectPair { device } => Command::RejectPair(device),
            Ask::Unpair { device } => Command::Unpair(device),
            Ask::SendFiles { device, files } => Command::SendFiles(device, files),
            Ask::SendText { device, text } => Command::SendText(device, text),
            Ask::Cancel {
                device,
                id,
                incoming,
            } => Command::Cancel(TransferKey {
                peer: device,
                tid: id,
                incoming,
            }),
            Ask::ClearFinished => Command::ClearFinished,
            Ask::ConnectTo { address } => Command::ConnectTo(address),
            Ask::Rescan => Command::Rescan,
            Ask::TrustNetwork { network, yes } => Command::TrustNetwork(network, yes),
        });
        Ok(())
    }

    /// Lets every paired device use the assistant here, or none. Only for a pretend computer
    /// (`android/native/examples/other_end.rs`): the app has no assistant, and no way to ask this.
    pub fn let_use_assistant(&self, on: bool) {
        for d in self.service.status().devices.iter().filter(|d| d.paired) {
            let allow = Command::SetAccess(d.id.clone(), Access::Assistant, on);
            self.service.send(allow);
        }
    }

    /// Everything the screen shows, as JSON.
    pub fn state(&self) -> String {
        let s = self.service.status();
        let network = s.whereabouts().map(|(w, n)| {
            json!({
                "id": n.id,
                "label": n.label,
                "router": n.router.map(|r| r.to_string()),
                "state": match w {
                    Whereabouts::New => "new",
                    Whereabouts::NotTrusted => "not_trusted",
                    Whereabouts::Trusted => "trusted",
                },
            })
        });
        json!({
            "running": s.running,
            "name": s.my_name,
            "port": s.port,
            "network": network,
            "search": around().search,
            "devices": s.devices.iter().map(device).collect::<Vec<_>>(),
            "transfers": s.transfers.iter().map(transfer).collect::<Vec<_>>(),
            "problems": s.problems,
            "notices": s.notices.iter().map(|(at, text)| json!({"at": at, "text": text})).collect::<Vec<_>>(),
        })
        .to_string()
    }
}

fn device(d: &DeviceView) -> Value {
    let (pairing, code, confirmed) = match &d.pairing {
        Pairing::None => ("", "", false),
        Pairing::Outgoing { code, confirmed } => ("outgoing", code.as_str(), *confirmed),
        Pairing::Incoming { code, confirmed } => ("incoming", code.as_str(), *confirmed),
    };
    json!({
        "id": d.id,
        "name": d.name,
        "paired": d.paired,
        "connected": d.connected,
        "address": d.address,
        "pairing": pairing,
        "code": code,
        "confirmed": confirmed,
        "battery": d.battery,
        "app": d.app,
    })
}

fn transfer(t: &TransferView) -> Value {
    let (state, why) = match &t.state {
        TransferState::Waiting => ("waiting", ""),
        TransferState::Running => ("running", ""),
        TransferState::Done(_) => ("done", ""),
        TransferState::Failed(e) => ("failed", e.as_str()),
        TransferState::Cancelled => ("cancelled", ""),
    };
    json!({
        "device": t.key.peer,
        "device_name": t.peer_name,
        "id": t.key.tid,
        "incoming": t.key.incoming,
        "name": t.name,
        "path": t.path,
        "size": t.size,
        "done": t.done,
        "speed": t.speed(),
        "state": state,
        "why": why,
    })
}
