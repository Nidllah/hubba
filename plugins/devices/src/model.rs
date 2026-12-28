//! Saved data and small helpers, no networking and no UI.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// `devices.json`: settings and the list of paired devices.
///
/// Read through [`Settings::migrate`] (see the `Deserialize` impl below), so every
/// process that loads the file sees it the same way.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, remote = "Self")]
pub struct Settings {
    /// This computer's name as others see it. Empty: use the computer's own name.
    pub name: String,
    /// Share the clipboard with connected paired devices.
    pub clipboard_sync: bool,
    /// Where received files go. Empty: `Downloads/hubba`.
    pub download_dir: String,
    pub paired: Vec<PairedDevice>,
    /// Your own commands that paired devices can run on this computer.
    pub scripts: Vec<Script>,
    /// Show a system notification when a file arrives, or when another device sends
    /// its clipboard here with "Send clipboard" (automatic clipboard sharing stays quiet).
    pub notify_on_receive: bool,
    /// What each paired device may do here is set per device ([`PairedDevice::control`]
    /// and the two after it). Missing (files from before that): see `migrate`.
    #[serde(default)]
    pub access_per_device: bool,
    /// Older versions' switches, for all paired devices at once. Only read once, to
    /// give each device that was already paired the same access (see `migrate`).
    #[serde(rename = "allow_commands", skip_serializing)]
    pub old_allow_commands: Option<bool>,
    #[serde(rename = "allow_links", skip_serializing)]
    pub old_allow_links: Option<bool>,
    #[serde(rename = "allow_input", skip_serializing)]
    pub old_allow_input: Option<bool>,
    /// Older versions' layout: where other devices' screens sat next to this
    /// computer's monitors. Only read once, to start the desk from it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screen_layout: Vec<crate::input::layout::Placement>,
    /// Where all the devices' screens sit, the same on every paired device (see
    /// `desk`). The mouse goes over to a device across the edges that touch.
    pub desk: crate::desk::Desk,
    /// Devices the person (here or on another paired device) said are lost or
    /// stolen. They stay unpaired until paired again with the code.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forgotten: Vec<crate::wire::ForgottenDevice>,
    /// Networks this computer has been on, and whether the person trusts them.
    #[serde(skip_serializing_if = "crate::net::Known::is_empty")]
    pub networks: crate::net::Known,
}

/// A command the user set up on this computer; paired devices get a button for it.
/// Only the name and id are ever sent to other devices, never the command itself.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Script {
    pub id: String,
    pub name: String,
    /// Run with `cmd /C` on Windows and `sh -c` elsewhere.
    pub command: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            // Off for new installs; saved settings keep whatever was chosen.
            clipboard_sync: false,
            download_dir: String::new(),
            paired: Vec::new(),
            scripts: Vec::new(),
            notify_on_receive: true,
            access_per_device: true,
            old_allow_commands: None,
            old_allow_links: None,
            old_allow_input: None,
            screen_layout: Vec::new(),
            desk: crate::desk::Desk::default(),
            forgotten: Vec::new(),
            networks: crate::net::Known::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PairedDevice {
    /// Fingerprint of its certificate (see `crypto`).
    pub id: String,
    pub name: String,
    /// Last address it was reached at ("192.168.1.20:41821"); tried directly when
    /// broadcasts don't get through.
    #[serde(default)]
    pub last_addr: String,
    #[serde(default)]
    pub paired_at: i64,
    #[serde(default)]
    pub last_seen: i64,
    /// Keep tasks the same on this device and that one. On unless the person turns it off.
    #[serde(default = "yes")]
    pub sync_tasks: bool,
    /// This device may browse this computer's home folder and drives and fetch files
    /// from them (read-only). Off unless the person turns it on.
    #[serde(default)]
    pub browse_files: bool,
    /// This device may also put files into those folders (copies; nothing is ever
    /// overwritten or removed). Only counts while `browse_files` is on.
    #[serde(default)]
    pub add_files: bool,
    /// How much of the Files page this computer's side takes when showing this device
    /// (0.2 to 0.8; None: half), as the user dragged it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_split: Option<f32>,
    /// This device may move this computer's mouse and type on it, when its mouse
    /// crosses the screen edge onto this one. Off unless the person turns it on.
    #[serde(default)]
    pub control: bool,
    /// This device may run commands here (lock, sleep, restart, shut down, scripts).
    /// Off unless the person turns it on.
    #[serde(default)]
    pub run_commands: bool,
    /// This device may open web links in this computer's browser. Off unless the
    /// person turns it on.
    #[serde(default)]
    pub open_links: bool,
    /// This device may chat with this computer's assistant, which can read and
    /// change tasks. What it does on other devices, this device does itself, with its own
    /// permissions there. Off unless the person turns it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub use_assistant: bool,
}

/// One of the things a paired device may be allowed to do on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Move the mouse and type ([`PairedDevice::control`]).
    Control,
    /// Run commands ([`PairedDevice::run_commands`]).
    Commands,
    /// Open links ([`PairedDevice::open_links`]).
    Links,
    /// Chat with the assistant ([`PairedDevice::use_assistant`]).
    Assistant,
}

impl PairedDevice {
    pub fn may(&self, what: Access) -> bool {
        match what {
            Access::Control => self.control,
            Access::Commands => self.run_commands,
            Access::Links => self.open_links,
            Access::Assistant => self.use_assistant,
        }
    }

    pub fn set(&mut self, what: Access, on: bool) {
        match what {
            Access::Control => self.control = on,
            Access::Commands => self.run_commands = on,
            Access::Links => self.open_links = on,
            Access::Assistant => self.use_assistant = on,
        }
    }

    /// It may add files here: both switches are on.
    pub fn may_add_files(&self) -> bool {
        self.browse_files && self.add_files
    }
}

fn yes() -> bool {
    true
}

impl Serialize for Settings {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Settings::serialize(self, s)
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut s = Settings::deserialize(d)?;
        s.migrate();
        Ok(s)
    }
}

/// Devices that were already paired when per-device access came (0.2.24) keep what the
/// old shared switches let them do, so nothing that worked stops working. Devices
/// paired after that start with everything off.
const KEEP_OLD_ACCESS: bool = true;

impl Settings {
    /// Files from before per-device access: give each paired device what the old
    /// shared switches allowed (they were on unless turned off). Does nothing after
    /// that, so it's the same whichever process loads the file first.
    fn migrate(&mut self) {
        if !self.access_per_device {
            let input = self.old_allow_input.unwrap_or(true) && KEEP_OLD_ACCESS;
            let commands = self.old_allow_commands.unwrap_or(true) && KEEP_OLD_ACCESS;
            let links = self.old_allow_links.unwrap_or(true) && KEEP_OLD_ACCESS;
            for d in &mut self.paired {
                d.control = input;
                d.run_commands = commands;
                d.open_links = links;
            }
            self.access_per_device = true;
        }
        self.old_allow_input = None;
        self.old_allow_commands = None;
        self.old_allow_links = None;
    }

    /// The paired device `id` may do `what` here.
    pub fn may(&self, id: &str, what: Access) -> bool {
        self.paired(id).is_some_and(|d| d.may(what))
    }

    /// Add a lost device to [`Settings::forgotten`] (or keep the later date if it is
    /// there). Returns true if it wasn't known yet. Keeps the newest 100.
    pub fn remember_forgotten(&mut self, f: crate::wire::ForgottenDevice) -> bool {
        if let Some(old) = self.forgotten.iter_mut().find(|o| o.id == f.id) {
            old.at = old.at.max(f.at);
            return false;
        }
        self.forgotten.push(f);
        if self.forgotten.len() > 100 {
            self.forgotten.sort_by_key(|f| std::cmp::Reverse(f.at));
            self.forgotten.truncate(100);
        }
        true
    }

    /// When the person said this device is lost (None: never, or paired again since).
    pub fn forgotten_at(&self, id: &str) -> Option<i64> {
        self.forgotten.iter().find(|f| f.id == id).map(|f| f.at)
    }

    pub fn paired(&self, id: &str) -> Option<&PairedDevice> {
        self.paired.iter().find(|d| d.id == id)
    }

    pub fn paired_mut(&mut self, id: &str) -> Option<&mut PairedDevice> {
        self.paired.iter_mut().find(|d| d.id == id)
    }

    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            hostname()
        } else {
            self.name.trim().to_owned()
        }
    }

    pub fn download_dir(&self) -> PathBuf {
        if self.download_dir.trim().is_empty() {
            default_download_dir()
        } else {
            PathBuf::from(self.download_dir.trim())
        }
    }
}

/// `outbox.json`: requests from agents (the MCP server runs in another process and
/// can't reach the network service directly). The window picks them up within a second.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Outbox {
    #[serde(default)]
    pub requests: Vec<OutboxItem>,
    /// Everything else an agent can ask for (pairing, settings, …).
    #[serde(default)]
    pub actions: Vec<Action>,
}

/// One request from an agent, done by the window's network service.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    SendClipboard {
        device_id: String,
    },
    Pair {
        device_id: String,
    },
    RejectPair {
        device_id: String,
    },
    Unpair {
        device_id: String,
    },
    ForgetLost {
        device_id: String,
    },
    SetName {
        name: String,
    },
    SetDownloadDir {
        dir: String,
    },
    SetClipboardSync {
        on: bool,
    },
    SetNotifyOnReceive {
        on: bool,
    },
    SetSyncTasks {
        device_id: String,
        on: bool,
    },
    ConnectTo {
        address: String,
    },
    Rescan,
    Cancel {
        device_id: String,
        tid: u64,
        incoming: bool,
    },
    ClearFinished,
    /// Run "lock", "sleep", "restart", "shutdown" or "script:<id>" on a paired device.
    RunCommand {
        device_id: String,
        command: String,
    },
    SetScripts {
        scripts: Vec<Script>,
    },
    /// Open a web link in a paired device's browser.
    OpenLink {
        device_id: String,
        url: String,
    },
    /// Stop a paired device from browsing this computer's shared folders. (Turning it
    /// on and choosing folders is only done by the person, in the window.)
    StopFileBrowsing {
        device_id: String,
    },
    /// Hide on this network (its id). (Trusting one is only done by the person, in the
    /// window.)
    HideNetwork {
        network: String,
    },
    /// List a folder on a paired device; the answer goes to `browse.json` under
    /// `request`.
    Browse {
        device_id: String,
        path: String,
        request: u64,
    },
    /// Ask a paired device to send one of its shared files here.
    Fetch {
        device_id: String,
        path: String,
    },
    /// Send a file into a folder on a paired device that lets us add files.
    SendFileTo {
        device_id: String,
        file: String,
        folder: String,
    },
    /// Put a device's screen here (top-left corner of its desktop, this computer's
    /// desktop pixels).
    PlaceScreen {
        device_id: String,
        x: i32,
        y: i32,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OutboxItem {
    pub device_id: String,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

/// `status.json`: who is connected right now, for agents. Written by the window.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Snapshot {
    pub running: bool,
    pub updated: i64,
    pub my_name: String,
    pub my_id: String,
    pub port: u16,
    pub devices: Vec<SnapshotDevice>,
    pub transfers: Vec<SnapshotTransfer>,
    /// Problems shown on the Devices page (port taken, no clipboard…).
    pub problems: Vec<String>,
    /// Latest results of commands sent to other devices, newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_results: Vec<CommandResult>,
    /// The paired device controlling this computer's mouse and keyboard right now
    /// (its name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controlled_by: Option<String>,
    /// Not on any network the person trusts: nothing is sent or heard.
    #[serde(default)]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub networks: Vec<SnapshotNetwork>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SnapshotNetwork {
    pub id: String,
    pub name: String,
    pub router: Option<String>,
    /// This computer is on it now.
    pub connected: bool,
    /// "trusted", "not_trusted" or "new" (not answered yet).
    pub state: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CommandResult {
    pub at: i64,
    pub device: String,
    pub command: String,
    pub ok: bool,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SnapshotDevice {
    pub id: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub address: String,
    /// The device lets us run commands on it (None: not known yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands_allowed: Option<bool>,
    /// Its own scripts we can run there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<crate::wire::ScriptInfo>,
    /// The device opens links we send (None: not known yet, or an older version).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links_allowed: Option<bool>,
    /// Its screen, if it lets us control its mouse and keyboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<crate::wire::Screen>,
    /// It lets us browse its shared folders (None: not known yet, or an older version).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_browsable: Option<bool>,
    /// It lets us add files to its folders.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub files_addable: bool,
    /// Its battery (None: it has none, isn't connected, or runs an older hubba).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<crate::battery::Battery>,
    /// "outgoing" (we asked) or "incoming" (they asked), with the code shown on both
    /// screens. Empty when no pairing is going on.
    #[serde(default)]
    pub pairing: String,
    #[serde(default)]
    pub pairing_code: String,
    /// Its hubba version, e.g. "0.2.6" (empty while not connected).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_version: String,
    /// Compared to this computer: "same", "older", "newer", or "too_old"/"too_new" when
    /// the versions can't talk fully and one side must be updated.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version_compat: String,
}

/// `browse.json`: answers to agents' [`Action::Browse`] requests, newest last (the
/// MCP server waits for its own `request` to show up here).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BrowseResults {
    pub results: Vec<BrowseResult>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BrowseResult {
    pub request: u64,
    pub device_id: String,
    pub path: String,
    #[serde(default)]
    pub entries: Vec<crate::browse::Entry>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// `path` as written on that device ("/home/deck/Videos").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub location: String,
}

/// A file transfer, for agents.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SnapshotTransfer {
    pub device_id: String,
    pub device: String,
    pub tid: u64,
    pub incoming: bool,
    pub name: String,
    pub size: u64,
    pub done: u64,
    /// waiting, running, done, failed, cancelled
    pub state: String,
    /// Where a received file was saved, or why it failed.
    #[serde(default)]
    pub detail: String,
}

/// The computer's own name, e.g. "filip-laptop".
pub fn hostname() -> String {
    #[cfg(feature = "phone")]
    if let Some(name) = crate::phone::name() {
        return name;
    }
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
        .unwrap_or_else(|| "hubba".into())
}

pub fn default_download_dir() -> PathBuf {
    #[cfg(feature = "phone")]
    if let Some(dir) = crate::phone::arrivals() {
        return dir;
    }
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(Path::to_path_buf))
        .or_else(|| directories::UserDirs::new().map(|u| u.home_dir().join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("hubba")
}

/// A file name from another device, made safe: no folders, no tricks like `..`,
/// nothing Windows can't store.
pub fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' ']);
    let cleaned: String = cleaned.chars().take(200).collect();
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4);
    if cleaned.is_empty() || reserved {
        format!("file-{}", hubba_core::time::now_unix())
    } else {
        cleaned
    }
}

/// `dir/name`, or `dir/name (2)`, `dir/name (3)`… if that already exists.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..=u32::MAX)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some number is free")
}

/// `transfers.json`: what must go on after hubba was closed in the middle of it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Unfinished {
    /// Files the other device hasn't said it saved. In the order they are sent.
    pub to_send: Vec<WaitingFile>,
    /// Folders where files were received lately, newest last: half a file may be left
    /// there (see [`remove_old_parts`]).
    pub received_in: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WaitingFile {
    pub device_id: String,
    /// Kept too: the device knows a file it already has by it.
    pub tid: u64,
    pub path: String,
    /// The folder on that device, if not its download folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// Half a file that hasn't grown for this long is not continued any more.
pub const PART_KEPT: std::time::Duration = std::time::Duration::from_hours(7 * 24);

/// Remove what is left in `folder` of files that never came whole ([`part_path`]) and
/// haven't grown for [`PART_KEPT`]. Nothing else is touched. Returns how many.
pub fn remove_old_parts(folder: &Path) -> usize {
    let mut removed = 0;
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = f.file_name();
        let ours = name.to_str().and_then(|n| {
            let key = n.strip_prefix('.')?.strip_suffix(".hubba-part")?;
            Some(key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit()))
        });
        // (Of a link, this is the link itself: it stays.)
        let old = |m: std::fs::Metadata| {
            let age = m.modified().ok()?.elapsed().ok()?;
            Some(m.is_file() && age > PART_KEPT)
        };
        if ours == Some(true)
            && f.metadata().ok().and_then(old) == Some(true)
            && std::fs::remove_file(f.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// Where a file being received is kept until it is complete. The name is stable for
/// the same file from the same device, so a broken transfer can continue later.
pub fn part_path(dir: &Path, sender: &str, name: &str, size: u64) -> PathBuf {
    let key = crate::crypto::hex(&crate::crypto::sha256(
        format!("{sender}:{name}:{size}").as_bytes(),
    ));
    dir.join(format!(".{}.hubba-part", &key[..16]))
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// "1.4 MB", "820 KB".
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.0} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_installs_dont_share_the_clipboard_but_saved_choices_stay() {
        let new = Settings::default();
        assert!(!new.clipboard_sync);
        assert!(new.notify_on_receive && new.access_per_device);
        // Nothing can be browsed until the person allows a device.
        let old: PairedDevice =
            hubba_core::serde_json::from_str(r#"{"id": "a", "name": "Laptop"}"#).unwrap();
        assert!(!old.browse_files && !old.add_files && old.sync_tasks);
        let only_add = PairedDevice {
            add_files: true,
            files_split: None,
            ..old
        };
        assert!(!only_add.may_add_files(), "adding needs browsing on too");
        let saved: Settings =
            hubba_core::serde_json::from_str(r#"{"clipboard_sync": true, "allow_links": false}"#)
                .unwrap();
        assert!(saved.clipboard_sync);
    }

    #[test]
    fn devices_paired_before_per_device_access_keep_what_they_had() {
        let old = r#"{"allow_links": false, "allow_input": true,
            "paired": [{"id": "a", "name": "Laptop"}, {"id": "b", "name": "Deck"}]}"#;
        let s: Settings = hubba_core::serde_json::from_str(old).unwrap();
        assert!(s.access_per_device);
        for d in &s.paired {
            // allow_commands was missing: it was on by default.
            assert!(d.control && d.run_commands && !d.open_links, "{d:?}");
        }
        // Saved again: the old switches are gone and the devices keep their access.
        let json = hubba_core::serde_json::to_string(&s).unwrap();
        assert!(!json.contains("allow_"), "{json}");
        let again: Settings = hubba_core::serde_json::from_str(&json).unwrap();
        assert_eq!(again.paired, s.paired);

        // A device turned off later stays off when the file is read again.
        let mut s = again;
        s.paired[0].set(Access::Control, false);
        let json = hubba_core::serde_json::to_string(&s).unwrap();
        let again: Settings = hubba_core::serde_json::from_str(&json).unwrap();
        assert!(!again.may("a", Access::Control) && again.may("b", Access::Control));
    }

    #[test]
    fn newly_paired_devices_may_do_nothing() {
        let s: Settings = hubba_core::serde_json::from_str(
            r#"{"access_per_device": true, "paired": [{"id": "a", "name": "New"}]}"#,
        )
        .unwrap();
        for what in [
            Access::Control,
            Access::Commands,
            Access::Links,
            Access::Assistant,
        ] {
            assert!(!s.may("a", what));
        }
        assert!(!s.may("unknown", Access::Control));
    }

    #[test]
    fn file_names_are_made_safe() {
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\Users\\x\\bild.png"), "bild.png");
        assert_eq!(safe_file_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_file_name(".hidden"), "hidden");
        assert!(safe_file_name("..").starts_with("file-"));
        assert!(safe_file_name("CON.txt").starts_with("file-"));
        assert_eq!(safe_file_name("rapport.pdf"), "rapport.pdf");
    }

    #[test]
    fn unique_paths() {
        let dir = std::env::temp_dir().join(format!("hubba-uniq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a (2).txt"));
        std::fs::write(dir.join("noext"), "x").unwrap();
        assert_eq!(unique_path(&dir, "noext"), dir.join("noext (2)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1_400_000), "1.4 MB");
        assert_eq!(human_size(820_000), "820 KB");
    }

    #[test]
    fn only_old_halves_of_files_are_removed() {
        let d = std::env::temp_dir().join(format!("hubba-parts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let old = std::time::SystemTime::now() - PART_KEPT - std::time::Duration::from_mins(1);
        let make = |path: PathBuf, is_old: bool| {
            let f = std::fs::File::create(&path).unwrap();
            if is_old {
                f.set_modified(old).unwrap();
            }
            path
        };
        let gone = make(part_path(&d, "a", "old.iso", 1), true);
        let stay = [
            make(part_path(&d, "a", "new.iso", 1), false),
            make(d.join("holiday.jpg"), true),
            make(d.join(".notes.hubba-part"), true),
            make(d.join("0123456789abcdef.hubba-part"), true),
        ];
        assert_eq!(remove_old_parts(&d), 1);
        assert!(!gone.exists());
        assert!(stay.iter().all(|p| p.exists()));
        assert_eq!(remove_old_parts(&d.join("not there")), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn part_path_is_stable() {
        let d = Path::new("/x");
        assert_eq!(part_path(d, "a", "f", 1), part_path(d, "a", "f", 1));
        assert_ne!(part_path(d, "a", "f", 1), part_path(d, "b", "f", 1));
    }
}
