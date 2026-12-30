//! Which networks this computer is on, and which of them hubba may use (T-152).
//!
//! hubba only shows itself and listens on networks the person said are theirs. On any
//! other it is silent: nothing is announced, no port is open, no connection is made.
//!
//! - [`Watch`] finds the networks (used by the discovery thread). A network is known by
//!   its router's hardware address together with its address range, never by its name:
//!   anyone can give a wifi the same name.
//! - [`Gate`] is what the network threads ask before they send, listen or connect. It
//!   starts closed; the service opens it (see `Core::apply_networks`).
//!
//! What the router's address is, and the network's name for people, comes from the
//! operating system: `/proc` and `NetworkManager` on Linux, the IP helper API and the
//! Network List Manager on Windows, `netstat` and `arp` on macOS (which only gives the name to apps
//! that may see the user's location, so there it is missing).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::wire;

pub(crate) type Mac = [u8; 6];

/// How this computer reaches a network, as far as the system says.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Wifi,
    Cable,
}

/// A network this computer is on right now (one per local address).
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    /// The same every time this computer is on this network. Empty while the router
    /// hasn't answered yet.
    pub id: String,
    /// What the system calls it ("Home wifi"), if it says. Chosen by whoever set up the
    /// network, so only for showing.
    pub name: String,
    pub kind: Option<Kind>,
    pub router: Option<Ipv4Addr>,
    /// This computer's address there.
    pub ip: Ipv4Addr,
    pub mask: Ipv4Addr,
}

impl Network {
    pub fn contains(&self, ip: IpAddr) -> bool {
        matches!(ip, IpAddr::V4(ip) if same_net(self.ip, self.mask, ip))
    }

    /// For people: its name, or something to recognise it by.
    pub fn label(&self) -> String {
        label(&self.name, self.kind, self.router, Some(self.ip))
    }

    /// Whoever is on this network came through a router: a wifi or a cable, not
    /// something inside this computer (containers, virtual machines).
    pub fn is_shared(&self) -> bool {
        !self.id.is_empty() && self.router.is_some()
    }
}

/// A network without a name is called by how this computer reaches it. The router's address
/// is told beside it where there is room (see `networks_ui`).
fn label(name: &str, kind: Option<Kind>, router: Option<Ipv4Addr>, ip: Option<Ipv4Addr>) -> String {
    match (name, router, ip) {
        ("", Some(_), _) => match kind {
            Some(Kind::Wifi) => "Wifi".into(),
            Some(Kind::Cable) => "Cable".into(),
            None => "Network".into(),
        },
        ("", None, Some(ip)) => format!("No router ({ip})"),
        ("", None, None) => "No router".into(),
        (n, ..) => n.to_owned(),
    }
}

/// A network this computer has been on, and what the person said about it (saved in
/// `devices.json`, never synced).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KnownNetwork {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub router: Option<Ipv4Addr>,
    /// `Some(true)`: theirs, hubba works there. `Some(false)`: stay hidden, and don't
    /// ask again. `None`: not answered.
    #[serde(default)]
    pub trusted: Option<bool>,
    /// When they said so (unix seconds).
    #[serde(default)]
    pub since: i64,
    /// When this computer was last on it.
    #[serde(default)]
    pub last_seen: i64,
}

impl KnownNetwork {
    pub fn label(&self) -> String {
        label(&self.name, self.kind, self.router, None)
    }
}

/// Most networks remembered. The ones not trusted go first, oldest first: then hubba
/// asks again.
const MAX_KNOWN: usize = 200;

/// Networks this computer has been on.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(transparent)]
pub struct Known(Vec<KnownNetwork>);

impl Known {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, KnownNetwork> {
        self.0.iter()
    }

    pub fn get(&self, id: &str) -> Option<&KnownNetwork> {
        self.0.iter().find(|k| k.id == id)
    }

    pub fn trusts(&self, id: &str) -> bool {
        !id.is_empty() && self.get(id).is_some_and(|k| k.trusted == Some(true))
    }

    /// This computer is on `n` now. Returns whether there is something new to save.
    pub fn seen(&mut self, n: &Network, now: i64) -> bool {
        if let Some(k) = self.0.iter_mut().find(|k| k.id == n.id) {
            // Once an hour is enough.
            let new = now - k.last_seen > 3600
                || (!n.name.is_empty() && k.name != n.name)
                || (n.kind.is_some() && k.kind != n.kind)
                || k.router != n.router;
            if new {
                k.last_seen = now;
                k.router = n.router;
                k.kind = n.kind.or(k.kind);
                if !n.name.is_empty() {
                    k.name.clone_from(&n.name);
                }
            }
            return new;
        }
        self.0.push(KnownNetwork {
            id: n.id.clone(),
            name: n.name.clone(),
            kind: n.kind,
            router: n.router,
            trusted: None,
            since: 0,
            last_seen: now,
        });
        while self.0.len() > MAX_KNOWN {
            let old = (0..self.0.len() - 1)
                .min_by_key(|i| (self.0[*i].trusted == Some(true), self.0[*i].last_seen));
            self.0.remove(old.unwrap_or(0));
        }
        true
    }

    /// The person's answer. False if there is no such network.
    pub fn answer(&mut self, id: &str, trusted: bool, now: i64) -> bool {
        let Some(k) = self.0.iter_mut().find(|k| k.id == id) else {
            return false;
        };
        if k.trusted != Some(trusted) {
            k.trusted = Some(trusted);
            k.since = now;
        }
        true
    }
}

fn same_net(ip: Ipv4Addr, mask: Ipv4Addr, other: Ipv4Addr) -> bool {
    let m = u32::from(mask);
    u32::from(ip) & m == u32::from(other) & m
}

// ---------------------------------------------------------------------------------------
// The gate

/// What hubba may do on a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// The person said it is theirs: show ourselves, listen and connect.
    Open,
    /// A phone on a network nobody said anything about. It says nothing to anyone and
    /// takes no connections, but it may knock where a paired device was last, or where
    /// one says it is. Only that device's own key opens the conversation: anyone else
    /// there learns that something tried an address, not what or who (see
    /// `crypto::TlsConfigs::client_for`).
    ///
    /// Someone in between can pass the traffic on to the real device somewhere else, so
    /// an answer doesn't prove where the phone is. That is why it opens nothing more.
    Quiet,
    Hidden,
}

impl From<bool> for Use {
    fn from(open: bool) -> Self {
        if open {
            Self::Open
        } else {
            Self::Hidden
        }
    }
}

/// Our address on a network, and its mask.
type Place = (Ipv4Addr, Ipv4Addr);

fn is_in(places: &[Place], ip: Ipv4Addr) -> bool {
    places.iter().any(|(ours, mask)| same_net(*ours, *mask, ip))
}

#[derive(Default)]
struct Open {
    /// No networks are looked at (tests, which only use this computer itself).
    everything: bool,
    mine: Vec<Place>,
    quiet: Vec<Place>,
    hidden: Vec<Place>,
}

impl Open {
    /// Networks we don't show ourselves on.
    fn others(&self) -> impl Iterator<Item = &Place> {
        self.hidden.iter().chain(&self.quiet)
    }
}

/// Where hubba may send, listen and connect. Closed until told otherwise.
#[derive(Default)]
pub struct Gate {
    now: RwLock<Open>,
    /// Goes up every time something changes.
    version: AtomicU64,
    /// Told after every change (see [`Gate::on_change`]).
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Gate {
    pub fn everything() -> Self {
        let g = Self::default();
        if let Ok(mut n) = g.now.write() {
            n.everything = true;
        }
        g
    }

    fn read<T>(&self, f: impl FnOnce(&Open) -> T) -> Option<T> {
        self.now.read().ok().map(|n| f(&n))
    }

    /// Run `wake` after every change, so the network threads can sleep until then. Can
    /// be set once.
    pub fn on_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(wake));
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// What to do on each network. Returns whether that is a change.
    pub fn set<U: Into<Use> + Copy>(&self, networks: &[(Network, U)]) -> bool {
        let pick = |want: Use| -> Vec<Place> {
            let mut v: Vec<_> = networks
                .iter()
                .filter(|(_, u)| (*u).into() == want)
                .map(|(n, _)| (n.ip, n.mask))
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let (mine, quiet, hidden) = (pick(Use::Open), pick(Use::Quiet), pick(Use::Hidden));
        let Ok(mut now) = self.now.write() else {
            return false;
        };
        if !now.everything && now.mine == mine && now.quiet == quiet && now.hidden == hidden {
            return false;
        }
        *now = Open {
            everything: false,
            mine,
            quiet,
            hidden,
        };
        drop(now);
        self.version.fetch_add(1, Ordering::Release);
        if let Some(wake) = self.changed.get() {
            wake();
        }
        true
    }

    /// Nothing at all, until [`Gate::set`]: this computer slept, and may be somewhere else.
    pub fn close(&self) {
        if self.read(|n| n.everything) != Some(true) {
            self.set::<Use>(&[]);
        }
    }

    /// Nowhere to go at all.
    pub fn is_closed(&self) -> bool {
        self.read(|n| !n.everything && n.mine.is_empty() && n.quiet.is_empty())
            .unwrap_or(true)
    }

    /// Nobody can see this device on any network it is on.
    pub fn is_hiding(&self) -> bool {
        self.read(|n| !n.everything && n.mine.is_empty())
            .unwrap_or(true)
    }

    /// Our own addresses to take connections on.
    pub fn listen_on(&self) -> Vec<Ipv4Addr> {
        self.read(|n| {
            if n.everything {
                return vec![Ipv4Addr::LOCALHOST];
            }
            n.mine.iter().map(|(ip, _)| *ip).collect()
        })
        .unwrap_or_default()
    }

    /// `ip` is one of our own addresses, on a network hubba may use.
    pub fn is_open(&self, ip: IpAddr) -> bool {
        match ip.to_canonical() {
            IpAddr::V4(ip) => self
                .read(|n| n.everything || n.mine.iter().any(|(o, _)| *o == ip))
                .unwrap_or(false),
            // Networks are told apart by IPv4: the same adapter must be open there.
            IpAddr::V6(ip) => {
                if self.read(|n| n.everything) == Some(true) {
                    return true;
                }
                let all = if_addrs::get_if_addrs().unwrap_or_default();
                let Some(on) = all.iter().find(|i| i.ip() == IpAddr::V6(ip)) else {
                    return false;
                };
                let mut v4 = all
                    .iter()
                    .filter(|i| i.name == on.name && i.ip().is_ipv4())
                    .peekable();
                v4.peek().is_some() && v4.all(|i| self.is_open(i.ip()))
            }
        }
    }

    /// Something from this address came over a network hubba may use.
    pub fn may_hear(&self, from: IpAddr) -> bool {
        let IpAddr::V4(from) = from.to_canonical() else {
            return false;
        };
        self.read(|n| {
            n.everything
                || (is_in(&n.mine, from) && !n.others().any(|(ip, m)| same_net(*ip, *m, from)))
        })
        .unwrap_or(false)
    }

    /// Something from this address came over a quiet network ([`Use::Quiet`]): only a
    /// paired device's "here I am" matters, and it gets no answer.
    pub fn may_overhear(&self, from: IpAddr) -> bool {
        let IpAddr::V4(from) = from.to_canonical() else {
            return false;
        };
        self.read(|n| is_in(&n.quiet, from) && !is_in(&n.hidden, from))
            .unwrap_or(false)
    }

    /// `ip` is our own address on a quiet network.
    pub fn is_quiet(&self, ip: IpAddr) -> bool {
        let IpAddr::V4(ip) = ip.to_canonical() else {
            return false;
        };
        self.read(|n| n.quiet.iter().any(|(ours, _)| *ours == ip))
            .unwrap_or(false)
    }

    /// A connection to a paired device at `to` would stay on a quiet network: it doesn't
    /// go through the router there.
    pub fn may_knock(&self, to: SocketAddr) -> bool {
        self.may_overhear(to.ip()) && way_to(to).is_some_and(|ours| self.is_quiet(ours))
    }

    /// A connection to `to` would go over a network hubba may use.
    pub fn may_reach(&self, to: SocketAddr) -> bool {
        if self.read(|n| n.everything) == Some(true) {
            return true;
        }
        way_to(to).is_some_and(|ours| self.is_open(ours))
    }

    /// Where to announce ourselves: the broadcast address of every open network.
    pub fn broadcasts(&self) -> Vec<SocketAddr> {
        let to = |ip: Ipv4Addr| SocketAddr::from((ip, wire::DISCOVERY_PORT));
        self.read(|n| {
            if n.everything {
                return vec![to(Ipv4Addr::BROADCAST)];
            }
            let mut v: Vec<SocketAddr> = n
                .mine
                .iter()
                // The same range on another network too: it could go out there.
                .filter(|(ip, m)| {
                    !n.others()
                        .any(|(h, hm)| same_net(*ip, *m, *h) || same_net(*h, *hm, *ip))
                })
                .filter(|(_, m)| u32::from(*m).leading_ones() < 31)
                .map(|(ip, m)| to(Ipv4Addr::from(u32::from(*ip) | !u32::from(*m))))
                .collect();
            // The general one goes where the system likes.
            if !n.mine.is_empty() && n.others().next().is_none() {
                v.push(to(Ipv4Addr::BROADCAST));
            }
            v
        })
        .unwrap_or_default()
    }
}

/// Our own address on the way to `to`, from the system. Nothing is sent.
fn way_to(to: SocketAddr) -> Option<IpAddr> {
    let any: IpAddr = if to.is_ipv4() {
        Ipv4Addr::UNSPECIFIED.into()
    } else {
        std::net::Ipv6Addr::UNSPECIFIED.into()
    };
    let s = UdpSocket::bind((any, 0)).ok()?;
    s.connect(to).ok()?;
    Some(s.local_addr().ok()?.ip())
}

// ---------------------------------------------------------------------------------------
// Finding the networks

/// A router the system sends through, and the adapter it is on (see [`adapter_key`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Router {
    pub(crate) adapter: String,
    pub(crate) ip: Ipv4Addr,
}

/// A local address: (adapter, our address, mask).
type Local = (String, Ipv4Addr, Ipv4Addr);

/// A router that doesn't give its hardware address for this long never will (some VPNs).
const NO_ANSWER: Duration = Duration::from_secs(15);
/// How long a router's address is remembered when the system forgets it for a moment.
const KEEP: Duration = Duration::from_secs(60);
/// How often to ask for a network's name: right after connecting, the system may not know
/// it yet. After that it has none.
const NAME_TRIES: u8 = 5;

/// What the system says about a network, asked for once.
#[derive(Default)]
struct Named {
    name: String,
    kind: Option<Kind>,
    tries: u8,
}

impl Named {
    /// Ask for the name again, if it is still missing.
    fn ask(&mut self, name: impl FnOnce() -> Option<String>) {
        if self.name.is_empty() && self.tries < NAME_TRIES {
            self.tries += 1;
            self.name = clean(&name().unwrap_or_default());
        }
    }
}

/// What was found out about a router: (its adapter, our address, its address) → its
/// hardware address and when that was last seen, or since when it is missing.
#[derive(Default)]
pub struct Watch {
    seen: HashMap<(String, Ipv4Addr, Ipv4Addr), (Option<Mac>, Instant)>,
    /// By network and adapter: a wifi and a cable can lead to the same network.
    names: HashMap<(String, String), Named>,
}

impl Watch {
    /// This computer slept or changed networks: don't trust what was seen before.
    pub fn forget(&mut self) {
        self.seen.clear();
        for r in os::routers() {
            nudge(r.ip);
        }
    }

    /// The networks this computer is on right now. None if the system couldn't say.
    pub fn look(&mut self) -> Option<Vec<Network>> {
        let routers = os::routers();
        let local: Vec<Local> = if_addrs::get_if_addrs()
            .ok()?
            .into_iter()
            .filter_map(|i| {
                let key = adapter_key(&i);
                match i.addr {
                    if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() => Some((key, a.ip, a.netmask)),
                    _ => None,
                }
            })
            // A phone's other adapters are the mobile network's: never for hubba.
            .filter(|(key, ..)| {
                !cfg!(feature = "phone") || routers.iter().any(|r| r.adapter == *key)
            })
            .collect();
        let mut nets = self.networks(&local, &routers, os::mac_of, Instant::now());
        for (n, (adapter, ..)) in nets.iter_mut().zip(&local) {
            if n.id.is_empty() {
                if let Some(r) = n.router {
                    nudge(r);
                }
                continue;
            }
            let known = self
                .names
                .entry((n.id.clone(), adapter.clone()))
                .or_insert_with(|| Named {
                    kind: os::kind_of(adapter),
                    ..Named::default()
                });
            known.ask(|| os::name_of(adapter));
            n.name.clone_from(&known.name);
            n.kind = known.kind;
        }
        Some(nets)
    }

    /// One network per local address, in the same order.
    fn networks(
        &mut self,
        local: &[Local],
        routers: &[Router],
        mac_of: impl Fn(&str, Ipv4Addr, Ipv4Addr) -> Option<Mac>,
        now: Instant,
    ) -> Vec<Network> {
        let mut used = Vec::new();
        let nets = local
            .iter()
            .map(|(adapter, ip, mask)| {
                let range = Ipv4Addr::from(u32::from(*ip) & u32::from(*mask));
                let bits = u32::from(*mask).leading_ones();
                let net = |id: String, router| Network {
                    id,
                    name: String::new(),
                    kind: None,
                    router,
                    ip: *ip,
                    mask: *mask,
                };
                let on_it = |r: &&Router| r.adapter == *adapter;
                let Some(router) = routers
                    .iter()
                    .filter(on_it)
                    .find(|r| same_net(*ip, *mask, r.ip))
                    .or_else(|| routers.iter().find(on_it))
                else {
                    return net(format!("no router, {range}/{bits} on {adapter}"), None);
                };
                let key = (adapter.clone(), *ip, router.ip);
                let entry = self.seen.entry(key.clone()).or_insert((None, now));
                match mac_of(adapter, *ip, router.ip) {
                    Some(mac) => *entry = (Some(mac), now),
                    None if entry.0.is_some() && now.duration_since(entry.1) > KEEP => {
                        *entry = (None, now);
                    }
                    None => {}
                }
                used.push(key);
                match entry {
                    (Some(m), _) => net(
                        format!(
                            "router {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, {range}/{bits}",
                            m[0], m[1], m[2], m[3], m[4], m[5]
                        ),
                        Some(router.ip),
                    ),
                    (None, since) if now.duration_since(*since) > NO_ANSWER => {
                        net(format!("no router, {range}/{bits} on {adapter}"), None)
                    }
                    (None, _) => net(String::new(), Some(router.ip)),
                }
            })
            .collect();
        self.seen.retain(|k, _| used.contains(k));
        nets
    }
}

/// How an adapter is named in [`Router`].
fn adapter_key(i: &if_addrs::Interface) -> String {
    if cfg!(windows) {
        i.index.unwrap_or(0).to_string()
    } else {
        i.name.clone()
    }
}

/// Make the system find out the router's hardware address: one empty packet to it.
fn nudge(router: Ipv4Addr) {
    if let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        // Port 9 is "discard".
        let _ = s.send_to(&[], (router, 9));
    }
}

/// A network's name, fit for showing.
fn clean(name: &str) -> String {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    if name.chars().count() > 40 {
        name.chars().take(39).chain(['…']).collect()
    } else {
        name
    }
}

/// `aa:bb:c:dd:ee:ff` (macOS leaves out leading zeros). All zeros is no answer.
#[cfg_attr(any(windows, feature = "phone"), allow(dead_code))]
fn parse_mac(s: &str) -> Option<Mac> {
    let mut m = [0; 6];
    let mut parts = s.split(':');
    for b in &mut m {
        *b = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    (parts.next().is_none() && m != [0; 6]).then_some(m)
}

/// The phone's system tells the app, and the app tells us.
#[cfg(feature = "phone")]
use crate::phone::os;

#[cfg(all(target_os = "linux", not(feature = "phone")))]
mod os {
    use super::{parse_mac, Ipv4Addr, Kind, Mac, Router};

    /// A virtual adapter (a bridge, a VPN) has no `device`: neither.
    pub fn kind_of(adapter: &str) -> Option<Kind> {
        let at = std::path::Path::new("/sys/class/net").join(adapter);
        if at.join("wireless").exists() || at.join("phy80211").exists() {
            Some(Kind::Wifi)
        } else {
            at.join("device").exists().then_some(Kind::Cable)
        }
    }

    pub fn routers() -> Vec<Router> {
        parse_routes(&std::fs::read_to_string("/proc/net/route").unwrap_or_default())
    }

    /// `/proc/net/route`: adapter, destination, gateway, flags, …, mask (hex, as in memory).
    pub fn parse_routes(text: &str) -> Vec<Router> {
        let hex = |s: &str| u32::from_str_radix(s, 16).ok();
        let mut out = Vec::new();
        for l in text.lines().skip(1) {
            let f: Vec<&str> = l.split_whitespace().collect();
            let [adapter, to, via, flags, _, _, _, mask, ..] = f[..] else {
                continue;
            };
            let up = hex(flags).is_some_and(|f| f & 1 != 0);
            if !up || hex(to) != Some(0) || hex(mask) != Some(0) {
                continue;
            }
            let Some(via) = hex(via).filter(|v| *v != 0) else {
                continue;
            };
            let r = Router {
                adapter: adapter.to_owned(),
                ip: Ipv4Addr::from(via.to_ne_bytes()),
            };
            if !out.contains(&r) {
                out.push(r);
            }
        }
        out
    }

    pub fn mac_of(adapter: &str, _ours: Ipv4Addr, router: Ipv4Addr) -> Option<Mac> {
        let arp = std::fs::read_to_string("/proc/net/arp").ok()?;
        parse_arp(&arp, adapter, router)
    }

    /// `/proc/net/arp`: address, type, flags (2 = known), hardware address, mask, adapter.
    pub fn parse_arp(text: &str, adapter: &str, router: Ipv4Addr) -> Option<Mac> {
        let router = router.to_string();
        text.lines().skip(1).find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let [ip, _, flags, mac, _, on] = f[..] else {
                return None;
            };
            let flags = u32::from_str_radix(flags.trim_start_matches("0x"), 16).ok()?;
            (ip == router && on == adapter && flags & 2 != 0)
                .then(|| parse_mac(mac))
                .flatten()
        })
    }

    /// The name of NetworkManager's connection ("Home wifi"), where it is used.
    pub fn name_of(adapter: &str) -> Option<String> {
        let out = std::process::Command::new("nmcli")
            .args(["-t", "-f", "DEVICE,NAME", "connection", "show", "--active"])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        parse_nmcli(&String::from_utf8_lossy(&out.stdout), adapter)
    }

    /// `wlan0:Home wifi`, with `\:` for a colon in the name.
    pub fn parse_nmcli(text: &str, adapter: &str) -> Option<String> {
        text.lines().find_map(|l| {
            let name = l.strip_prefix(adapter)?.strip_prefix(':')?;
            Some(name.replace("\\:", ":").replace("\\\\", "\\"))
        })
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::{mac_text, Ipv4Addr, Kind, Mac, Router};

    fn run(cmd: &str, args: &[&str]) -> String {
        std::process::Command::new(cmd)
            .args(args)
            .stderr(std::process::Stdio::null())
            .output()
            .map_or_default(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    }

    pub fn routers() -> Vec<Router> {
        mac_text::parse_netstat(&run("/usr/sbin/netstat", &["-rn", "-f", "inet"]))
    }

    pub fn mac_of(adapter: &str, _ours: Ipv4Addr, router: Ipv4Addr) -> Option<Mac> {
        mac_text::parse_arp(&run("/usr/sbin/arp", &["-n", &router.to_string()]), adapter)
    }

    pub fn name_of(_adapter: &str) -> Option<String> {
        None
    }

    pub fn kind_of(adapter: &str) -> Option<Kind> {
        let ports = run("/usr/sbin/networksetup", &["-listallhardwareports"]);
        mac_text::parse_ports(&ports, adapter)
    }
}

/// What macOS's tools print. Apart from [`os`] so it is tested everywhere.
#[cfg(any(target_os = "macos", test))]
mod mac_text {
    use super::{parse_mac, Kind, Mac, Router};

    /// `Hardware Port: Wi-Fi`, and `Device: en0` on the next line.
    pub fn parse_ports(text: &str, adapter: &str) -> Option<Kind> {
        let mut port = "";
        for l in text.lines() {
            if let Some(p) = l.strip_prefix("Hardware Port: ") {
                port = p;
            } else if l.strip_prefix("Device: ") == Some(adapter) {
                return if port == "Wi-Fi" {
                    Some(Kind::Wifi)
                } else {
                    let cable = ["Ethernet", "LAN"].iter().any(|w| port.contains(w));
                    cable.then_some(Kind::Cable)
                };
            }
        }
        None
    }

    /// `default  192.168.1.1  UGScg  en0`
    pub fn parse_netstat(text: &str) -> Vec<Router> {
        let mut out = Vec::new();
        for l in text.lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            let ["default", via, _, adapter, ..] = f[..] else {
                continue;
            };
            // "link#12": straight onto the adapter, no router.
            let Ok(ip) = via.parse() else { continue };
            let r = Router {
                adapter: adapter.to_owned(),
                ip,
            };
            if !out.contains(&r) {
                out.push(r);
            }
        }
        out
    }

    /// `? (192.168.1.1) at a4:2b:b0:1:2:3 on en0 ifscope [ethernet]`
    pub fn parse_arp(text: &str, adapter: &str) -> Option<Mac> {
        text.lines().find_map(|l| {
            let mut words = l.split_whitespace().skip_while(|w| *w != "at").skip(1);
            let mac = parse_mac(words.next()?)?;
            (words.next() == Some("on") && words.next() == Some(adapter)).then_some(mac)
        })
    }
}

#[cfg(all(windows, not(feature = "phone")))]
mod os {
    use std::ptr::null;

    use windows::core::{Interface, GUID};
    use windows::Win32::Networking::NetworkListManager::{
        INetwork, INetworkConnection, INetworkListManager, NA_NetworkClass, NetworkListManager,
        NLM_NETWORK_IDENTIFIED,
    };
    use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, SendARP, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST,
        GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    use super::{Ipv4Addr, Kind, Mac, Router};

    pub fn routers() -> Vec<Router> {
        adapters().map_or_default(|list| read_list(&list))
    }

    /// The system's list of adapters, as [`each`] reads it.
    fn adapters() -> Option<Vec<u64>> {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS
            | GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size = 16 * 1024u32;
        // u64s: the list needs that alignment.
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..4 {
            buf.resize(size.div_ceil(8) as usize, 0);
            // SAFETY: `buf` is at least `size` bytes, and `size` says so.
            let r = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_INET),
                    flags,
                    null(),
                    buf.as_mut_ptr().cast(),
                    &raw mut size,
                )
            };
            match r {
                ERROR_SUCCESS => return Some(buf),
                ERROR_BUFFER_OVERFLOW => {}
                _ => return None,
            }
        }
        None
    }

    /// The adapters that are up, each with its number.
    fn each(buf: &[u64]) -> impl Iterator<Item = (u32, &IP_ADAPTER_ADDRESSES_LH)> {
        let mut at: *const IP_ADAPTER_ADDRESSES_LH = buf.as_ptr().cast();
        std::iter::from_fn(move || {
            // SAFETY: GetAdaptersAddresses filled `buf` with a linked list whose pointers
            // stay inside it, ended by null.
            let a = unsafe { at.as_ref() }?;
            at = a.Next;
            Some(a)
        })
        .filter(|a| a.OperStatus == IfOperStatusUp)
        // SAFETY: the union always holds the index.
        .map(|a| (unsafe { a.Anonymous1.Anonymous.IfIndex }, a))
    }

    pub fn kind_of(adapter: &str) -> Option<Kind> {
        // The numbers IANA gave these kinds of adapter.
        const ETHERNET: u32 = 6;
        const WIFI: u32 = 71;
        let list = adapters()?;
        let (_, a) = each(&list).find(|(index, _)| index.to_string() == adapter)?;
        match a.IfType {
            WIFI => Some(Kind::Wifi),
            ETHERNET => Some(Kind::Cable),
            _ => None,
        }
    }

    fn read_list(buf: &[u64]) -> Vec<Router> {
        let mut out = Vec::new();
        for (index, a) in each(buf) {
            let mut gw = a.FirstGatewayAddress;
            // SAFETY: as above.
            while let Some(g) = unsafe { gw.as_ref() } {
                gw = g.Next;
                // SAFETY: the address belongs to the same list.
                let ip = match unsafe { g.Address.lpSockaddr.as_ref() } {
                    // An IPv4 one: two bytes of port, then the address.
                    Some(s) if s.sa_family == AF_INET => {
                        let b = |i: usize| s.sa_data[i].cast_unsigned();
                        Ipv4Addr::new(b(2), b(3), b(4), b(5))
                    }
                    _ => continue,
                };
                if !ip.is_unspecified() {
                    out.push(Router {
                        adapter: index.to_string(),
                        ip,
                    });
                }
            }
        }
        out
    }

    /// Asks the router, or answers from memory.
    pub fn mac_of(_adapter: &str, ours: Ipv4Addr, router: Ipv4Addr) -> Option<Mac> {
        let raw = |ip: Ipv4Addr| u32::from_ne_bytes(ip.octets());
        let mut mac = [0u8; 8];
        let mut len = 6u32;
        // SAFETY: `mac` has room for the `len` bytes asked for.
        let r = unsafe {
            SendARP(
                raw(router),
                raw(ours),
                mac.as_mut_ptr().cast(),
                &raw mut len,
            )
        };
        let mac: Mac = mac[..6].try_into().ok()?;
        (r == ERROR_SUCCESS && len == 6 && mac != [0; 6]).then_some(mac)
    }

    /// COM on this thread, for as long as this lives.
    struct Com(bool);

    impl Com {
        fn start() -> Self {
            // SAFETY: stopped again below, on the same thread. It fails if the
            // thread already uses COM in another way, which works as well.
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: started above.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// The name Windows shows for the network (the wifi's name, unless the user changed
    /// it). Asked of Windows, not read from its list in the registry: only administrators
    /// may read that.
    pub fn name_of(adapter: &str) -> Option<String> {
        let list = adapters()?;
        let (_, a) = each(&list).find(|(index, _)| index.to_string() == adapter)?;
        // SAFETY: the name is a zero-terminated text inside the same list.
        let guid = unsafe { std::ffi::CStr::from_ptr(a.AdapterName.cast()) };
        let guid = parse_guid(guid.to_str().ok()?)?;
        let _com = Com::start();
        network_name(guid).ok().flatten()
    }

    /// `{F31B3ADE-4127-4288-AFB7-B0B64305A609}`
    pub fn parse_guid(s: &str) -> Option<GUID> {
        let hex = s.strip_prefix('{')?.strip_suffix('}')?.replace('-', "");
        (hex.len() == 32)
            .then(|| u128::from_str_radix(&hex, 16).ok())?
            .map(GUID::from_u128)
    }

    fn network_name(adapter: GUID) -> windows::core::Result<Option<String>> {
        // SAFETY: COM is running on this thread (see `name_of`), and everything asked for
        // is let go before it stops.
        unsafe {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            let all = manager.GetNetworkConnections()?;
            loop {
                let mut one: [Option<INetworkConnection>; 1] = [None];
                all.Next(&mut one, None)?;
                let [Some(c)] = one else {
                    return Ok(None);
                };
                if c.GetAdapterId()? != adapter {
                    continue;
                }
                let network = c.GetNetwork()?;
                // Until then it is called "Identifying…" or "Unidentified network".
                if is_identified(&network) {
                    return Ok(Some(network.GetName()?.to_string()));
                }
            }
        }
    }

    /// Windows knows which network this is. Also if it doesn't say.
    fn is_identified(network: &INetwork) -> bool {
        let Ok(about) = network.cast::<IPropertyBag>() else {
            return true;
        };
        let mut class = VARIANT::default();
        // SAFETY: `class` is an empty value to fill in.
        let read = unsafe { about.Read(NA_NetworkClass, &raw mut class, None) };
        read.is_err() || i32::try_from(&class).map_or(true, |c| c == NLM_NETWORK_IDENTIFIED.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    fn net(id: &str, at: &str) -> Network {
        Network {
            id: id.into(),
            name: String::new(),
            kind: None,
            router: None,
            ip: ip(at),
            mask: ip("255.255.255.0"),
        }
    }

    const HOME: Mac = [0xa4, 0x2b, 0xb0, 1, 2, 3];

    #[test]
    fn the_gate_starts_closed_and_opens_per_network() {
        let g = Gate::default();
        assert!(g.is_closed() && g.listen_on().is_empty() && g.broadcasts().is_empty());
        assert!(!g.is_open(IpAddr::V4(ip("192.168.1.5"))));
        let (home, cafe) = (net("home", "192.168.1.5"), net("cafe", "10.0.0.7"));
        assert!(g.set(&[(home.clone(), true), (cafe.clone(), false)]));
        assert!(
            !g.set(&[(home.clone(), true), (cafe.clone(), false)]),
            "same"
        );
        assert_eq!(g.listen_on(), [ip("192.168.1.5")]);
        assert!(g.may_hear(IpAddr::V4(ip("192.168.1.77"))));
        assert!(!g.may_hear(IpAddr::V4(ip("10.0.0.8"))));
        assert!(!g.is_open(IpAddr::V4(ip("10.0.0.7"))));
        // Not the general broadcast while there is a network to hide on.
        let port = wire::DISCOVERY_PORT;
        assert_eq!(g.broadcasts(), [(ip("192.168.1.255"), port).into()]);
        g.set(&[(home.clone(), true)]);
        assert_eq!(g.broadcasts().len(), 2);
        // The same range on both: no telling where it would go out.
        g.set(&[(home, true), (net("cafe", "192.168.1.9"), false)]);
        assert!(g.broadcasts().is_empty());
        assert!(!g.may_hear(IpAddr::V4(ip("192.168.1.77"))));
        g.close();
        assert!(g.is_closed());
        assert!(!g.may_reach("192.168.1.77:41821".parse().unwrap()));
    }

    #[test]
    fn on_a_quiet_network_only_paired_devices_are_looked_for() {
        let g = Gate::default();
        let (cafe, home) = (net("cafe", "192.168.1.5"), net("home", "10.0.0.7"));
        g.set(&[(cafe.clone(), Use::Quiet)]);
        assert!(g.is_hiding() && !g.is_closed());
        assert!(g.listen_on().is_empty() && g.broadcasts().is_empty());
        let (ours, there) = (ip("192.168.1.5").into(), ip("192.168.1.77").into());
        assert!(g.is_quiet(ours) && !g.is_open(ours));
        assert!(g.may_overhear(there) && !g.may_hear(there));
        // Not through its router to somewhere else.
        assert!(!g.may_overhear(ip("192.168.2.77").into()));
        assert!(!g.may_knock((ip("192.168.2.77"), 41821).into()));
        // Beside a network of ours: that one only, also if both use the same addresses.
        g.set(&[(cafe, Use::Quiet), (home, Use::Open)]);
        assert_eq!(g.listen_on(), [ip("10.0.0.7")]);
        assert_eq!(
            g.broadcasts(),
            [(ip("10.0.0.255"), wire::DISCOVERY_PORT).into()]
        );
        g.set(&[
            (net("cafe", "10.0.0.9"), Use::Quiet),
            (net("home", "10.0.0.7"), Use::Open),
        ]);
        assert!(g.broadcasts().is_empty() && !g.may_hear(ip("10.0.0.77").into()));
    }

    #[test]
    fn a_network_is_its_router_not_its_name() {
        let mut w = Watch::default();
        let local = [
            ("wlan0".to_owned(), ip("192.168.1.5"), ip("255.255.255.0")),
            ("docker0".to_owned(), ip("172.17.0.1"), ip("255.255.0.0")),
        ];
        let routers = [Router {
            adapter: "wlan0".into(),
            ip: ip("192.168.1.1"),
        }];
        let t = Instant::now();
        // The router hasn't answered yet: no network, so nothing opens.
        let n = w.networks(&local, &routers, |_, _, _| None, t);
        assert_eq!(
            (n[0].id.as_str(), n[0].router),
            ("", Some(ip("192.168.1.1")))
        );
        assert_eq!(n[1].id, "no router, 172.17.0.0/16 on docker0");
        let n = w.networks(&local, &routers, |_, _, _| Some(HOME), t);
        assert_eq!(n[0].id, "router a4:2b:b0:01:02:03, 192.168.1.0/24");
        // Forgotten by the system for a moment: still the same network.
        let later = t + Duration::from_secs(30);
        assert_eq!(
            w.networks(&local, &routers, |_, _, _| None, later)[0].id,
            n[0].id
        );
        // Another router with the same addresses is another network.
        let mut fake = HOME;
        fake[5] = 9;
        let other = w.networks(&local, &routers, |_, _, _| Some(fake), later);
        assert_ne!(other[0].id, n[0].id);
        // One that never answers counts as none.
        w.seen.clear();
        w.networks(&local, &routers, |_, _, _| None, t);
        let n = w.networks(&local, &routers, |_, _, _| None, later);
        assert_eq!(n[0].id, "no router, 192.168.1.0/24 on wlan0");
        assert_eq!(n[0].router, None);
    }

    #[test]
    fn answers_are_remembered() {
        let mut k = Known::default();
        let home = net("home", "192.168.1.5");
        assert!(k.seen(&home, 100) && !k.trusts("home"));
        assert!(k.answer("home", true, 100) && k.trusts("home"));
        assert!(!k.answer("nowhere", true, 100));
        assert!(!k.trusts(""), "a router that hasn't answered is no network");
        assert!(!k.seen(&home, 200), "nothing worth saving");
        let mut named = home.clone();
        named.name = "Home wifi".into();
        assert!(k.seen(&named, 300) && k.trusts("home"));
        assert_eq!(k.get("home").unwrap().label(), "Home wifi");
        assert!(
            !k.seen(&home, 400),
            "a name that is missing for a moment stays"
        );
        // Many others later: a yes outlives them.
        for i in 0..MAX_KNOWN + 5 {
            k.seen(&net(&i.to_string(), "10.0.0.7"), 1000 + i as i64);
        }
        assert_eq!(k.iter().count(), MAX_KNOWN);
        assert!(k.trusts("home") && k.get("0").is_none() && k.get("204").is_some());
        k.answer("home", false, 5000);
        assert!(!k.trusts("home"));
    }

    #[test]
    fn what_macos_prints() {
        let routes = "Routing tables\n\nInternet:\nDestination        Gateway            Flags               Netif Expire\ndefault            192.168.1.1        UGScg                 en0       \ndefault            link#22            UCSIg             bridge100      !\n127                127.0.0.1          UCS                   lo0       \n";
        assert_eq!(
            mac_text::parse_netstat(routes),
            [Router {
                adapter: "en0".into(),
                ip: ip("192.168.1.1")
            }]
        );
        let arp = "? (192.168.1.1) at a4:2b:b0:1:2:3 on en0 ifscope [ethernet]\n";
        assert_eq!(mac_text::parse_arp(arp, "en0"), Some(HOME));
        assert_eq!(mac_text::parse_arp(arp, "en1"), None);
        let none = "? (192.168.1.1) at (incomplete) on en0 ifscope [ethernet]\n";
        assert_eq!(mac_text::parse_arp(none, "en0"), None);
        assert_eq!(mac_text::parse_arp("192.168.1.1 -- no entry", "en0"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_linux_says() {
        let gw = u32::from_ne_bytes([192, 168, 1, 1]);
        let routes = format!(
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
             wlan0\t00000000\t{gw:08X}\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
             tun0\t00000000\t00000000\t0001\t0\t0\t50\t00000000\t0\t0\t0\n\
             wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n"
        );
        assert_eq!(
            os::parse_routes(&routes),
            [Router {
                adapter: "wlan0".into(),
                ip: ip("192.168.1.1")
            }]
        );
        let arp =
            "IP address       HW type     Flags       HW address            Mask     Device\n\
                   192.168.1.1      0x1         0x2         a4:2b:b0:01:02:03     *        wlan0\n\
                   192.168.1.9      0x1         0x0         00:00:00:00:00:00     *        wlan0\n";
        assert_eq!(os::parse_arp(arp, "wlan0", ip("192.168.1.1")), Some(HOME));
        assert_eq!(os::parse_arp(arp, "wlan0", ip("192.168.1.9")), None);
        assert_eq!(os::parse_arp(arp, "eth0", ip("192.168.1.1")), None);
        let nm = "wlan0:Caf\u{e9}\\: guests\nlo:lo\n";
        assert_eq!(
            os::parse_nmcli(nm, "wlan0").as_deref(),
            Some("Café: guests")
        );
        assert_eq!(os::parse_nmcli(nm, "wlan"), None);
    }

    /// The real thing on every system CI runs on: those computers have a router.
    #[test]
    fn finds_the_network_this_computer_is_on() {
        let mut w = Watch::default();
        w.forget();
        let mut found = Vec::new();
        for _ in 0..10 {
            found = w.look().unwrap_or_default();
            if found.iter().any(|n| n.id.starts_with("router ")) {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert!(std::env::var_os("CI").is_none(), "no router: {found:?}");
    }

    /// Asked as whoever runs the tests. Every computer CI runs on has a named network.
    #[cfg(windows)]
    #[test]
    fn windows_tells_the_networks_name() {
        let guid = os::parse_guid("{F31B3ADE-4127-4288-AFB7-B0B64305A609}").unwrap();
        assert_eq!(guid.to_u128(), 0xf31b_3ade_4127_4288_afb7_b0b6_4305_a609);
        assert!(os::parse_guid("{F31B3ADE}").is_none());
        let names: Vec<_> = os::routers()
            .iter()
            .map(|r| os::name_of(&r.adapter))
            .collect();
        println!("networks: {names:?}");
        assert!(
            std::env::var_os("CI").is_none() || names.iter().flatten().any(|n| !n.is_empty()),
            "no name: {names:?}"
        );
    }

    #[test]
    fn a_missing_name_is_asked_for_again_a_few_times() {
        let mut n = Named::default();
        n.ask(|| None);
        n.ask(|| Some(" Home wifi ".into()));
        assert_eq!(n.name, "Home wifi");
        n.ask(|| panic!("known already"));
        let mut n = Named::default();
        let mut asked = 0;
        for _ in 0..20 {
            n.ask(|| {
                asked += 1;
                None
            });
        }
        assert_eq!(asked, NAME_TRIES);
    }

    #[test]
    fn without_a_name_it_says_how_it_is_reached() {
        let mut n = net("home", "192.168.1.5");
        n.router = Some(ip("192.168.1.1"));
        n.kind = Some(Kind::Cable);
        assert_eq!(n.label(), "Cable");
        let mut k = Known::default();
        k.seen(&n, 1);
        // The kind isn't always known at once, and isn't forgotten then.
        n.kind = None;
        assert!(!k.seen(&n, 2));
        assert_eq!(k.get("home").unwrap().label(), "Cable");
        n.kind = Some(Kind::Wifi);
        assert!(k.seen(&n, 3), "something new to save");
        assert_eq!(k.get("home").unwrap().label(), "Wifi");
        n.name = "Home wifi".into();
        assert_eq!(n.label(), "Home wifi");
        // Saved by a version that didn't know.
        let old: KnownNetwork =
            hubba_core::serde_json::from_str(r#"{"id": "x", "router": "10.0.0.1"}"#).unwrap();
        assert_eq!(old.label(), "Network");
    }

    #[test]
    fn macos_ports() {
        let text = "\nHardware Port: Ethernet Adapter (en3)\nDevice: en3\n\
            Ethernet Address: aa\n\nHardware Port: Wi-Fi\nDevice: en0\n\n\
            Hardware Port: Thunderbolt Bridge\nDevice: bridge0\n";
        let kind = |a| mac_text::parse_ports(text, a);
        assert_eq!(kind("en0"), Some(Kind::Wifi));
        assert_eq!(kind("en3"), Some(Kind::Cable));
        assert_eq!(kind("bridge0"), None);
        assert_eq!(kind("en"), None);
    }

    #[test]
    fn names_are_fit_for_showing() {
        assert_eq!(clean(" Home\u{7}\nwifi "), "Homewifi");
        assert_eq!(clean(&"x".repeat(99)).chars().count(), 40);
    }
}
