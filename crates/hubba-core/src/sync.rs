//! Building blocks for syncing plugin data between devices.
//!
//! The devices plugin owns the network; plugins that want their data on every device
//! (tasks first) hand a JSON copy of it to the [`SyncHub`] and merge what other devices
//! send back. The hub is shared by every plugin in the window through
//! [`crate::PluginContext::sync_hub`]. Nothing here touches the network.
//!
//! Merging uses [`Clock`]s: each synced field remembers which device changed it and a
//! version vector, so "changed here *and* there since the last sync" (a conflict) can be
//! told apart from "changed in one place" (just take the newer one).

use std::collections::BTreeMap;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// 64-bit FNV-1a. Stable across runs and machines (unlike `std`'s hasher).
pub fn hash64(bytes: &[u8]) -> u64 {
    let mut h = Hash64::default();
    h.add(bytes);
    h.0
}

/// [`hash64`] of the JSON text of `value`, without making that text.
pub fn json_hash64(value: &(impl Serialize + ?Sized)) -> u64 {
    let mut h = Hash64::default();
    // Can't fail for data that can be saved: writing to a hash always works.
    let _ = serde_json::to_writer(&mut h, value);
    h.0
}

struct Hash64(u64);

impl Default for Hash64 {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hash64 {
    fn add(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

impl std::io::Write for Hash64 {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.add(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A new random id, 16 hex characters.
pub fn new_uid() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())
}

/// The computer's name, for showing where a change was made.
pub fn host_name() -> String {
    let from_env = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok();
    let from_file = || {
        std::fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_owned())
    };
    from_env
        .filter(|s| !s.trim().is_empty())
        .or_else(from_file)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this computer".into())
}

// ---------------------------------------------------------------------------------------
// Version vectors

/// Device id -> counter. "a happened before b" when every counter in a is <= b's.
pub type VersionVector = BTreeMap<String, u64>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Causality {
    Same,
    /// The first one is older: the second has seen it.
    Before,
    /// The first one is newer.
    After,
    /// Changed on two devices without either seeing the other's change.
    Concurrent,
}

pub fn compare(a: &VersionVector, b: &VersionVector) -> Causality {
    let mut a_more = false;
    let mut b_more = false;
    for k in a.keys().chain(b.keys()) {
        let x = a.get(k).copied().unwrap_or(0);
        let y = b.get(k).copied().unwrap_or(0);
        a_more |= x > y;
        b_more |= y > x;
    }
    match (a_more, b_more) {
        (false, false) => Causality::Same,
        (false, true) => Causality::Before,
        (true, false) => Causality::After,
        (true, true) => Causality::Concurrent,
    }
}

/// The smallest vector that has seen both.
pub fn join(a: &VersionVector, b: &VersionVector) -> VersionVector {
    let mut v = a.clone();
    for (k, n) in b {
        let e = v.entry(k.clone()).or_insert(0);
        *e = (*e).max(*n);
    }
    v
}

/// `a` has seen everything `b` has.
pub fn covers(a: &VersionVector, b: &VersionVector) -> bool {
    matches!(compare(b, a), Causality::Same | Causality::Before)
}

/// When and where a synced field was last changed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Clock {
    pub vv: VersionVector,
    /// Unix seconds of the change.
    pub at: i64,
    /// Replica id of the device that made the change.
    pub by: String,
    /// That device's name when it made the change (for people).
    pub name: String,
    /// Hash of the value the change produced (see [`hash64`]).
    pub h: u64,
}

impl Clock {
    /// Which of two concurrent changes is applied: the newest, ties broken by device.
    pub fn wins_over(&self, other: &Clock) -> bool {
        (self.at, &self.by, self.h) > (other.at, &other.by, other.h)
    }
}

// ---------------------------------------------------------------------------------------
// The hub between plugins and the network

/// A plugin's data as it is on this device right now.
#[derive(Clone, Debug)]
pub struct SharedDoc {
    pub doc: String,
    pub hash: u64,
    pub data: Arc<str>,
}

/// Unread copies of one document kept per device (see [`SyncHub::deliver`]).
pub const INBOX_KEEP: usize = 4;

/// Data another device sent.
#[derive(Clone, Debug)]
pub struct Incoming {
    /// Device name, for messages.
    pub from: String,
    pub data: String,
}

#[derive(Default)]
struct Inner {
    device_name: Option<String>,
    replica: Option<String>,
    docs: BTreeMap<String, SharedDoc>,
    inbox: BTreeMap<String, Vec<Incoming>>,
}

/// Called when a plugin publishes something new (see [`SyncHub::on_publish`]).
type Waker = Box<dyn Fn() + Send + Sync>;

/// Shared by all plugins in one process. Cheap to call often.
pub struct SyncHub {
    data_dir: PathBuf,
    inner: Mutex<Inner>,
    version: AtomicU64,
    /// Counts documents that arrived from other devices (see [`SyncHub::arrivals`]).
    arrivals: AtomicU64,
    waker: Mutex<Option<Waker>>,
}

impl fmt::Debug for SyncHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncHub")
            .field("version", &self.version())
            .finish()
    }
}

impl SyncHub {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            inner: Mutex::new(Inner::default()),
            version: AtomicU64::new(0),
            arrivals: AtomicU64::new(0),
            waker: Mutex::new(None),
        }
    }

    /// Run `wake` every time a plugin publishes or withdraws a document, so the network
    /// side can send it at once instead of when it next looks (the devices plugin sets
    /// this). Keep it quick: it runs on the publishing thread.
    pub fn on_publish(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(wake));
    }

    fn changed(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
        if let Some(w) = self
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            w();
        }
    }

    /// Changes every time a document arrives from another device. The window compares it
    /// between frames to merge new data right away instead of on its next timed refresh.
    pub fn arrivals(&self) -> u64 {
        self.arrivals.load(Ordering::Acquire)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// This installation's id for version vectors: random, made once, kept in the data
    /// folder (not synced). Every process using the same data folder gets the same id.
    pub fn replica_id(&self) -> String {
        let mut inner = self.lock();
        if let Some(r) = &inner.replica {
            return r.clone();
        }
        let path = self.data_dir.join("replica-id");
        let id = std::fs::read_to_string(&path)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| s.len() >= 8 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or_else(|| {
                let id = new_uid();
                let _ = std::fs::create_dir_all(&self.data_dir);
                let _ = std::fs::write(&path, &id);
                id
            });
        inner.replica = Some(id.clone());
        id
    }

    /// The name other devices see for this one.
    pub fn device_name(&self) -> String {
        self.lock().device_name.clone().unwrap_or_else(host_name)
    }

    pub fn set_device_name(&self, name: &str) {
        self.lock().device_name = Some(name.to_owned());
    }

    /// Changes every time a plugin publishes new data.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Offer this device's current copy of `doc` to other devices.
    pub fn publish(&self, doc: &str, data: String) {
        let hash = hash64(data.as_bytes());
        let mut inner = self.lock();
        if inner.docs.get(doc).is_some_and(|d| d.hash == hash) {
            return;
        }
        inner.docs.insert(
            doc.to_owned(),
            SharedDoc {
                doc: doc.to_owned(),
                hash,
                data: data.into(),
            },
        );
        drop(inner);
        self.changed();
    }

    /// Stop offering `doc` (e.g. a picture no other device needs any more).
    pub fn unpublish(&self, doc: &str) {
        let removed = self.lock().docs.remove(doc).is_some();
        if removed {
            self.changed();
        }
    }

    /// Names of the published documents that start with `prefix`.
    pub fn published(&self, prefix: &str) -> Vec<String> {
        self.lock()
            .docs
            .keys()
            .filter(|d| d.starts_with(prefix))
            .cloned()
            .collect()
    }

    /// Everything plugins have published.
    pub fn shared_docs(&self) -> Vec<SharedDoc> {
        self.lock().docs.values().cloned().collect()
    }

    /// The network got `doc` from another device.
    ///
    /// Waits here until a plugin takes it. Nothing may pile up while hubba runs for days,
    /// so: the same copy sent again (every new connection sends everything) is kept once,
    /// and a document no plugin here takes (e.g. from a newer hubba version) keeps only
    /// the newest [`INBOX_KEEP`] copies per device. Each copy is a whole document, so a
    /// newer one from the same device has all the older one had.
    pub fn deliver(&self, doc: &str, from: &str, data: String) {
        let mut inner = self.lock();
        let list = inner.inbox.entry(doc.to_owned()).or_default();
        list.retain(|i| !(i.from == from && i.data == data));
        list.push(Incoming {
            from: from.to_owned(),
            data,
        });
        let mut extra = list.iter().filter(|i| i.from == from).count();
        list.retain(|i| {
            let drop = extra > INBOX_KEEP && i.from == from;
            extra -= usize::from(drop);
            !drop
        });
        drop(inner);
        self.arrivals.fetch_add(1, Ordering::AcqRel);
    }

    /// What other devices sent for `doc` since the last call.
    pub fn take_inbox(&self, doc: &str) -> Vec<Incoming> {
        self.lock().inbox.remove(doc).unwrap_or_default()
    }

    /// What other devices sent for every document starting with `prefix`, as
    /// (document, copy). What the caller doesn't use is gone, so pictures this device
    /// already has don't wait here forever.
    pub fn take_inbox_prefix(&self, prefix: &str) -> Vec<(String, Incoming)> {
        let mut inner = self.lock();
        let docs: Vec<String> = inner
            .inbox
            .keys()
            .filter(|d| d.starts_with(prefix))
            .cloned()
            .collect();
        docs.into_iter()
            .flat_map(|d| {
                let list = inner.inbox.remove(&d).unwrap_or_default();
                list.into_iter().map(move |i| (d.clone(), i))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vv(p: &[(&str, u64)]) -> VersionVector {
        p.iter().map(|(k, n)| (k.to_string(), *n)).collect()
    }

    #[test]
    fn causality() {
        let a = vv(&[("x", 1)]);
        let b = vv(&[("x", 1), ("y", 1)]);
        let c = vv(&[("x", 2)]);
        assert_eq!(compare(&a, &a), Causality::Same);
        assert_eq!(compare(&a, &b), Causality::Before);
        assert_eq!(compare(&b, &a), Causality::After);
        assert_eq!(compare(&b, &c), Causality::Concurrent);
        assert_eq!(join(&b, &c), vv(&[("x", 2), ("y", 1)]));
        assert!(covers(&b, &a));
        assert!(!covers(&a, &b));
        assert_eq!(compare(&VersionVector::new(), &a), Causality::Before);
    }

    #[test]
    fn hub_publish_and_inbox() {
        let dir = std::env::temp_dir().join(format!("hubba-hub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let hub = SyncHub::new(&dir);
        let id = hub.replica_id();
        assert_eq!(SyncHub::new(&dir).replica_id(), id, "kept on disk");
        let v = hub.version();
        hub.publish("tasks", "{}".into());
        hub.publish("tasks", "{}".into());
        assert_eq!(hub.version(), v + 1, "same data is not a new version");
        hub.deliver("tasks", "Desk", "{\"a\":1}".into());
        assert_eq!(hub.take_inbox("tasks").len(), 1);
        assert!(hub.take_inbox("tasks").is_empty());
        assert_ne!(new_uid(), new_uid());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// X7: the network side is woken by a publish, and the window can see an arrival,
    /// so a change doesn't wait for anyone's timer.
    #[test]
    fn hub_wakes_on_publish_and_counts_arrivals() {
        use std::sync::atomic::AtomicUsize;
        let hub = SyncHub::new(std::env::temp_dir());
        let woke = Arc::new(AtomicUsize::new(0));
        let w = woke.clone();
        hub.on_publish(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        hub.publish("tasks", "{}".into());
        hub.publish("tasks", "{}".into());
        assert_eq!(woke.load(Ordering::SeqCst), 1, "same data wakes nobody");
        hub.unpublish("tasks");
        assert_eq!(woke.load(Ordering::SeqCst), 2);
        let a = hub.arrivals();
        hub.deliver("tasks", "Desk", "{}".into());
        assert_eq!(hub.arrivals(), a + 1);
    }

    /// T-74: a document nobody takes must not pile up while hubba runs for days.
    #[test]
    fn inbox_stays_small() {
        let hub = SyncHub::new(std::env::temp_dir());
        // Every new connection sends the same picture again.
        for _ in 0..100 {
            hub.deliver("tasks.image.ab", "Laptop", "png".into());
            hub.deliver("tasks.image.ab", "Desk", "png".into());
        }
        assert_eq!(hub.take_inbox("tasks.image.ab").len(), 2);
        // A document no plugin takes keeps only the newest few per device, in order.
        for i in 0..100 {
            hub.deliver("notes", "Laptop", format!("{i}"));
        }
        hub.deliver("notes", "Desk", "d".into());
        let got: Vec<String> = hub
            .take_inbox("notes")
            .into_iter()
            .map(|i| i.data)
            .collect();
        assert_eq!(got, ["96", "97", "98", "99", "d"]);
        hub.deliver("tasks.image.cd", "Laptop", "png".into());
        hub.deliver("tasks.image.ef", "Laptop", "png".into());
        hub.deliver("tasks", "Laptop", "{}".into());
        let pics: Vec<String> = hub
            .take_inbox_prefix("tasks.image.")
            .into_iter()
            .map(|(d, _)| d)
            .collect();
        assert_eq!(pics, ["tasks.image.cd", "tasks.image.ef"]);
        assert!(hub.take_inbox("tasks.image.cd").is_empty());
        assert_eq!(hub.take_inbox("tasks").len(), 1);
    }
}
