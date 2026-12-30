//! # Devices plugin
//!
//! Pair your own computers over wifi, then share the clipboard and send files between
//! them. Everything is end-to-end encrypted (TLS 1.3), and only devices you paired by
//! comparing a code on both screens are trusted.
//!
//! Files: `wire.rs` (the protocol), `crypto.rs` (keys, TLS, pairing code), `link.rs`
//! (one connection), `service.rs` (background threads and all decisions), `model.rs`
//! (saved data, helpers), `ui.rs` (the page), this file (plugin glue and agent tools).
//!
//! The network service only runs inside the window (`hubba`), never inside `hubba mcp`.
//! Agent tools talk to it through `outbox.json` and read `status.json`.

#![cfg_attr(
    feature = "phone",
    allow(dead_code, reason = "the phone app draws its own screen")
)]

mod bar;
mod battery;
mod browse;
#[cfg(not(feature = "phone"))]
mod clip;
#[cfg(feature = "phone")]
#[path = "phone/clip.rs"]
mod clip;
mod commands;
mod crypto;
mod cursor;
mod desk;
mod docs;
mod files_ui;
#[cfg(not(feature = "phone"))]
mod fullscreen;
mod guard;
mod input;
mod link;
mod links;
mod model;
mod net;
mod networks_ui;
#[cfg(not(feature = "phone"))]
mod notify;
#[cfg(not(feature = "phone"))]
pub use notify::quietly;
#[cfg(feature = "phone")]
#[path = "phone/notify.rs"]
mod notify;
#[cfg(feature = "phone")]
pub mod phone;
mod service;
mod ui;
mod wait;
mod wire;

use std::time::{Duration, Instant};

/// How long `browse_files` waits for the window and the device to answer.
const BROWSE_WAIT: Duration = Duration::from_secs(15);

use hubba_core::plugin::args;
use hubba_core::serde_json::{json, Value};
use hubba_core::{
    egui, Banner, JsonStore, Mark, MarkBox, NavStatus, Plugin, PluginContext, SearchItem,
    ToolResult, ToolSpec,
};

use model::{Action, Outbox, OutboxItem, Settings, Snapshot};
use service::{Service, Whereabouts};

pub const ID: &str = "devices";

pub struct DevicesPlugin {
    ctx: PluginContext,
    service: Option<Service>,
    start_error: Option<(String, Instant)>,
    settings: JsonStore<Settings>,
    snapshot: JsonStore<Snapshot>,
    outbox: JsonStore<Outbox>,
    /// Answers to `browse_files` (written by the window).
    browse_results: JsonStore<model::BrowseResults>,
    ui: ui::UiState,
}

impl DevicesPlugin {
    pub fn new(ctx: &PluginContext) -> Self {
        Self {
            ctx: ctx.clone(),
            service: None,
            start_error: None,
            settings: ctx.store(ID, "devices.json"),
            snapshot: ctx.store(ID, "status.json").without_history(),
            outbox: ctx.store(ID, "outbox.json").without_history(),
            browse_results: ctx.store(ID, "browse.json").without_history(),
            ui: ui::UiState::default(),
        }
    }

    /// Start the network service if we're the window and it isn't running.
    fn ensure_service(&mut self) {
        if !self.ctx.background_services() {
            return;
        }
        if self.service.as_ref().is_some_and(|s| !s.is_stopped()) {
            return;
        }
        if self
            .start_error
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed().as_secs() < 30)
        {
            return;
        }
        match Service::start(&self.ctx) {
            Ok(s) => {
                self.service = Some(s);
                self.start_error = None;
            }
            Err(e) => {
                self.service = None;
                self.start_error = Some((e, Instant::now()));
            }
        }
    }

    /// Find a paired device by id, id prefix or (part of its) name.
    fn find_device(&self, query: &str) -> Result<String, String> {
        let q = query.trim().to_lowercase();
        let paired = &self.settings.get().paired;
        if let Some(d) = paired.iter().find(|d| d.id == q) {
            return Ok(d.id.clone());
        }
        let hits: Vec<_> = paired
            .iter()
            .filter(|d| {
                (q.len() >= 4 && d.id.starts_with(&q)) || d.name.to_lowercase().contains(&q)
            })
            .collect();
        match hits.as_slice() {
            [one] => Ok(one.id.clone()),
            [] => Err(format!(
                "no paired device matches `{query}`. Paired devices: {}",
                paired
                    .iter()
                    .map(|d| d.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            _ => Err(format!("`{query}` matches several devices; use its id")),
        }
    }

    /// Find any device the window can see (paired or nearby) by id, id prefix or name.
    fn find_seen(&self, query: &str) -> Result<String, String> {
        if let Ok(id) = self.find_device(query) {
            return Ok(id);
        }
        let q = query.trim().to_lowercase();
        let seen = &self.snapshot.get().devices;
        let hits: Vec<_> = seen
            .iter()
            .filter(|d| {
                d.id == q
                    || (q.len() >= 4 && d.id.starts_with(&q))
                    || d.name.to_lowercase().contains(&q)
            })
            .collect();
        match hits.as_slice() {
            [one] => Ok(one.id.clone()),
            [] => Err(format!(
                "no device matches `{query}`. Devices the window sees: {}",
                seen.iter()
                    .map(|d| d.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            _ => Err(format!("`{query}` matches several devices; use its id")),
        }
    }

    fn queue(&mut self, item: OutboxItem) {
        self.outbox.update(|o| o.requests.push(item));
    }

    fn act(&mut self, action: Action) {
        self.outbox.update(|o| o.actions.push(action));
    }

    fn window_running(&self) -> bool {
        // If it crashed, `running` is still what it said last.
        self.snapshot.get().running && !hubba_core::window::is_gone(self.ctx.data_dir())
    }

    /// A setting: done by the window if it's open (so it applies right away), or saved
    /// directly if it isn't (it's used next time the window opens).
    fn set(&mut self, action: Action, save: impl FnOnce(&mut Settings)) -> Value {
        if self.window_running() {
            self.act(action);
            json!({"ok": true, "applied": "by the open hubba window, within a second"})
        } else {
            self.settings.update(save);
            json!({"ok": true, "applied": "saved; used when the hubba window opens"})
        }
    }

    fn needs_window(&self) -> Result<(), String> {
        if self.window_running() {
            Ok(())
        } else {
            Err("the hubba window isn't open, so devices can't be reached right now".into())
        }
    }

    /// The id of a network by its name or id; without one, the one we are on now.
    fn find_network(&self, name: Option<&str>) -> Result<String, String> {
        let known = &self.settings.get().networks;
        let found: Vec<(String, String)> = match name.map(str::trim) {
            Some(n) => known
                .iter()
                .filter(|k| k.id == n || k.label().eq_ignore_ascii_case(n))
                .map(|k| (k.id.clone(), k.label()))
                .collect(),
            None => self
                .snapshot
                .get()
                .networks
                .iter()
                .filter(|n| n.connected && n.state != "not_trusted")
                .map(|n| (n.id.clone(), n.name.clone()))
                .collect(),
        };
        match &found[..] {
            [(id, _)] => Ok(id.clone()),
            [] => Err("no such network: see `networks` in get_status".into()),
            many => Err(format!(
                "which one? Pass its id: {}",
                many.iter()
                    .map(|(id, name)| format!("{name} = \"{id}\""))
                    .collect::<Vec<_>>()
                    .join("; ")
            )),
        }
    }

    /// Ask the window to list a folder on a device, and wait for the answer.
    fn browse_files(&mut self, id: &str, path: &str) -> ToolResult {
        let request = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64)
            ^ u64::from(std::process::id());
        self.act(Action::Browse {
            device_id: id.to_owned(),
            path: path.to_owned(),
            request,
        });
        let started = Instant::now();
        // The window looks at requests once a second; the device answers within moments.
        while started.elapsed() < BROWSE_WAIT {
            self.browse_results.reload_if_changed();
            let found = self
                .browse_results
                .get()
                .results
                .iter()
                .find(|r| r.request == request)
                .cloned();
            if let Some(r) = found {
                if !r.error.is_empty() {
                    return Err(r.error);
                }
                let entries: Vec<Value> = r
                    .entries
                    .iter()
                    .map(|e| {
                        json!({
                            "name": e.name,
                            "path": browse::join(&r.path, &e.name),
                            "folder": e.dir,
                            "size": if e.dir { Value::Null } else { json!(e.size) },
                            "modified": e.modified,
                        })
                    })
                    .collect();
                let note = if r.path.trim_matches('/').is_empty() && entries.is_empty() {
                    "That computer shares nothing it can show."
                } else if r.truncated {
                    "Only the first entries are shown: the folder has more."
                } else {
                    ""
                };
                return Ok(json!({
                    "device_id": r.device_id,
                    "path": r.path,
                    "location": r.location,
                    "entries": entries,
                    "truncated": r.truncated,
                    "note": note,
                }));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("no answer from the hubba window in time; try again".into())
    }

    fn status_json(&self) -> Value {
        let running = self.window_running();
        let snap = self.snapshot.get();
        let mut devices = snap.devices.clone();
        for d in &mut devices {
            d.connected &= running;
        }
        let st = self.settings.get();
        json!({
            "window_running": running,
            "this_computer": {
                "name": if snap.my_name.is_empty() { st.display_name() } else { snap.my_name.clone() },
                "id": snap.my_id,
                "clipboard_sync": st.clipboard_sync,
                "notify_on_receive": st.notify_on_receive,
                "download_folder": st.download_dir(),
                "addresses": ui::local_addresses(),
                "port": snap.port,
                "battery": battery::read(),
            },
            "devices": devices,
            "task_sync": st.paired.iter().map(|d| json!({"device_id": d.id, "device": d.name, "on": d.sync_tasks})).collect::<Vec<_>>(),
            "hidden": snap.hidden,
            "networks": snap.networks,
            "transfers": snap.transfers,
            "problems": snap.problems,
            "commands": {
                "my_scripts": st.scripts.iter().map(|x| json!({"name": x.name, "command": x.command})).collect::<Vec<_>>(),
                "recent_results": snap.command_results,
            },
            "what_each_device_may_do_here": st.paired.iter().map(|d| json!({
                "device": d.name,
                "control_mouse_and_keyboard": d.control,
                "run_commands": d.run_commands,
                "open_links": d.open_links,
            })).collect::<Vec<_>>(),
        })
    }
}

impl Plugin for DevicesPlugin {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Devices"
    }

    fn description(&self) -> &'static str {
        "Pair your computers over wifi: shared clipboard and file transfer, encrypted."
    }

    fn icon(&self) -> &'static str {
        "⇄"
    }

    fn nav_status(&self) -> NavStatus {
        let Some(svc) = self.service.as_ref() else {
            return NavStatus::Idle;
        };
        match svc.at_a_glance() {
            (true, _) => NavStatus::Attention,
            (false, 0) => NavStatus::Idle,
            (false, n) => NavStatus::Active(n as u32),
        }
    }

    fn tray_note(&self) -> Option<String> {
        let s = self.service.as_ref()?;
        if let Some(name) = s.controlled_by() {
            return Some(format!("{name} is controlling this computer"));
        }
        match s.whereabouts() {
            Some((Whereabouts::New, n)) => Some(format!("New network: {}. Is it yours?", n.label)),
            _ => s.not_synced(),
        }
    }

    fn banner(&self) -> Option<Banner> {
        let (place, n) = self.service.as_ref()?.whereabouts()?;
        networks_ui::banner(place, &n)
    }

    fn mark(&self) -> Option<Mark> {
        let (place, n) = self.service.as_ref()?.whereabouts()?;
        Some(networks_ui::mark(place, &n))
    }

    fn mark_clicked(&mut self) {
        self.ui.stop_trusting = false;
    }

    fn mark_box(&mut self, ui: &mut egui::Ui) -> MarkBox {
        let Some(s) = &self.service else {
            return MarkBox::Close;
        };
        networks_ui::mark_box(ui, s, &mut self.ui)
    }

    fn banner_clicked(&mut self) {
        if let Some((_, n)) = self.service.as_ref().and_then(Service::whereabouts) {
            self.ui.trust = Some((n.id, true));
        }
    }

    /// They are sent to a device, on every one of its pages.
    fn takes_files(&self) -> bool {
        true
    }

    fn dialogs(&mut self, ui: &mut egui::Ui) {
        if let Some(s) = &self.service {
            networks_ui::dialogs(ui, s, &mut self.ui);
        }
    }

    fn refresh(&mut self) {
        self.ensure_service();
        if let Some(s) = &self.service {
            s.heartbeat();
        }
        self.settings.reload_if_changed();
        self.snapshot.reload_if_changed();
    }

    fn switched_off(&mut self) {
        // Dropping the service stops its threads; `refresh` starts it again.
        self.service = None;
    }

    fn search_revision(&self) -> Option<u64> {
        Some(self.settings.generation())
    }

    fn search_items(&self) -> Vec<SearchItem> {
        self.settings
            .get()
            .paired
            .iter()
            .map(|d| SearchItem {
                id: d.id.clone(),
                title: format!("Send files to {}", d.name),
                subtitle: "Devices".into(),
                keywords: format!("{} device computer share clipboard transfer", d.name),
                ..Default::default()
            })
            .collect()
    }

    fn open_item(&mut self, item_id: &str) {
        self.ui.open_device(item_id);
    }

    fn go_home(&mut self) {
        self.ui.go_to_location("");
    }

    fn location(&self) -> String {
        self.ui.location()
    }

    fn go_to_location(&mut self, location: &str) {
        self.ui.go_to_location(location);
    }

    fn agent_guide(&self) -> &'static str {
        include_str!("../AGENT_GUIDE.md")
    }

    fn shortcuts(&self) -> &'static [hubba_core::shortcuts::Shortcut] {
        files_ui::SHORTCUTS
    }

    fn tools(&self) -> Vec<ToolSpec> {
        let device = json!({"type": "object", "properties": {
            "device": {"type": "string", "description": "Device name (or part of it) or id"}
        }, "required": ["device"]});
        vec![
            ToolSpec::new(
                "browse_files",
                "List a folder on a paired device (read-only). Start with no path: that lists the folders the device shares. Then pass an entry's `path` to look inside a folder. Get a file with get_file. Works only with devices that let this computer browse (list_devices: files_browsable).",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "path": {"type": "string", "description": "A folder's path as browse_files returned it, e.g. \"Home/Documents\", or a full path as written on that device (\"/home/deck/Videos\", \"C:\\Users\", \"~/Videos\"). Empty or left out: what the device shares (its home folder and drives). The answer's `path` is where it is; `location` is the same folder written as on that device."}
                }, "required": ["device"]}),
            ),
            ToolSpec::new(
                "get_file",
                "Copy a file from a paired device to THIS computer's download folder (list_devices: this_computer.download_folder). The path comes from browse_files. The copy arrives as a normal file transfer: get_status shows its progress and where it was saved.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "path": {"type": "string", "description": "The file's path as browse_files returned it, e.g. \"Documents/plan.pdf\""}
                }, "required": ["device", "path"]}),
            ),
            ToolSpec::new(
                "stop_file_browsing",
                "Stop ONE paired device from browsing THIS computer's files (home folder and drives) and adding files to them. Only the person can turn these on (in hubba); an AI can only turn them off.",
                device.clone(),
            ),
            ToolSpec::new(
                "list_devices",
                "List paired devices (the user's other computers): whether each is connected right now, its battery (percent and whether it's charging; null for a computer without one, or one that isn't connected), what it allows and its hubba version. this_computer has this computer's own battery and settings. hidden = true: this computer is on a network the person hasn't said they trust, so no device can be reached until they do (in the hubba window).",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "send_file",
                "Send a file from this computer to a paired device over wifi. It lands in the device's download folder, or in `folder` when the device lets this computer add files (list_devices: files_addable). The device must be connected; the transfer is done by the open hubba window.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "path": {"type": "string", "description": "Absolute path of the file to send"},
                    "folder": {"type": "string", "description": "Optional: a folder on that device, as browse_files shows it (e.g. \"Home/Documents\")"}
                }, "required": ["device", "path"]}),
            ),
            ToolSpec::new(
                "send_text",
                "Put text on a paired device's clipboard. To open a web link there, use open_link.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "text": {"type": "string", "description": "The text to put on its clipboard"}
                }, "required": ["device", "text"]}),
            ),
            ToolSpec::new(
                "send_clipboard",
                "Send what is on this computer's clipboard right now to a paired device's clipboard.",
                device.clone(),
            ),
            ToolSpec::new(
                "get_status",
                "Everything on the Devices page: this computer (name, clipboard sharing, download folder), all devices the window sees (paired and nearby, with pairing state and code), file transfers (with tid for cancel_transfer, and where received files were saved) and problems. `networks`: the networks this computer has been on (connected = on it now) and whether the person trusts each. hidden = true: it is on no trusted network, so hubba hides and reaches no device.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "hide_on_network",
                "Stop trusting a network: hubba hides there and pauses contact with the person's other devices. Only when the person asks for it. Only the person can trust a network again (in the hubba window).",
                json!({"type": "object", "properties": {"network": {"type": "string", "description": "The network's name or id from get_status' networks. Left out: the one this computer is on now"}}}),
            ),
            ToolSpec::new(
                "refresh",
                "Look for devices on the network again and retry connecting to paired ones now.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "connect_to_address",
                "Connect to a computer by its address when it isn't found automatically, e.g. \"192.168.1.20\" or \"192.168.1.20:41820\".",
                json!({"type": "object", "properties": {"address": {"type": "string", "description": "IP address, optionally with :port"}}, "required": ["address"]}),
            ),
            ToolSpec::new(
                "pair_device",
                "Ask a nearby device to pair. Both screens then show the same code; the person must compare it and accept on the other computer (agents can't accept pairings, on purpose). Check get_status for the code and result.",
                device.clone(),
            ),
            ToolSpec::new(
                "reject_pairing",
                "Decline a pairing request from a device, or stop one this computer started.",
                device.clone(),
            ),
            ToolSpec::new(
                "unpair_device",
                "Forget a paired device. Both sides forget each other; pairing again needs the code.",
                device.clone(),
            ),
            ToolSpec::new(
                "forget_lost_device",
                "The person's device is lost or stolen: unpair it here and make all their other paired devices forget it too, so it can't connect again. Only if the person says so. Pairing it again later needs the code on both screens.",
                device.clone(),
            ),
            ToolSpec::new(
                "set_computer_name",
                "Change the name other devices see for this computer. Empty: use the computer's own name.",
                json!({"type": "object", "properties": {"name": {"type": "string", "description": "The new name; empty uses the computer's own name"}}, "required": ["name"]}),
            ),
            ToolSpec::new(
                "set_download_folder",
                "Choose the folder where files from other devices are saved. Empty: Downloads/hubba.",
                json!({"type": "object", "properties": {"path": {"type": "string", "description": "Absolute folder path"}}, "required": ["path"]}),
            ),
            ToolSpec::new(
                "set_clipboard_sharing",
                "Turn automatic clipboard sharing with connected paired devices on or off.",
                json!({"type": "object", "properties": {"on": {"type": "boolean", "description": "true turns it on, false off"}}, "required": ["on"]}),
            ),
            ToolSpec::new(
                "set_receive_notifications",
                "Turn on or off the system notification shown on this computer when a file arrives or another device sends its clipboard here (automatic clipboard sharing never notifies). get_status shows it as this_computer.notify_on_receive.",
                json!({"type": "object", "properties": {"on": {"type": "boolean", "description": "true turns it on, false off"}}, "required": ["on"]}),
            ),
            ToolSpec::new(
                "set_task_sync",
                "Choose whether tasks are kept the same with one paired device (on by default). get_status shows the current choice under task_sync.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "on": {"type": "boolean", "description": "true keeps tasks the same with that device, false stops it"}
                }, "required": ["device", "on"]}),
            ),
            ToolSpec::new(
                "cancel_transfer",
                "Stop a file transfer. Take device_id, tid and incoming from get_status.",
                json!({"type": "object", "properties": {
                    "device_id": {"type": "string", "description": "From get_status"},
                    "tid": {"type": "integer", "description": "Transfer id from get_status"},
                    "incoming": {"type": "boolean", "description": "true for a file coming here, false for one going out"}
                }, "required": ["device_id", "tid", "incoming"]}),
            ),
            ToolSpec::new(
                "clear_finished_transfers",
                "Remove finished, failed and cancelled transfers from the list.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "run_command",
                "Run a command on a paired device right away, without asking anyone there: lock, sleep, restart, shutdown, or the name of one of that device's own scripts (see list_devices). Only do this when the person asked for it. The result shows up in list_devices under recent_commands.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "command": {"type": "string", "description": "lock | sleep | restart | shutdown | <script name>"}
                }, "required": ["device", "command"]}),
            ),
            ToolSpec::new(
                "add_script",
                "Add a command of your own to THIS computer. Paired devices get a button for it (they only see the name). Runs with cmd /C on Windows and sh -c on Linux/macOS.",
                json!({"type": "object", "properties": {
                    "name": {"type": "string", "description": "Button text, e.g. \"Mute sound\""},
                    "command": {"type": "string", "description": "The command line to run on this computer"}
                }, "required": ["name", "command"]}),
            ),
            ToolSpec::new(
                "remove_script",
                "Remove one of this computer's own commands, by name.",
                json!({"type": "object", "properties": {
                    "name": {"type": "string", "description": "The command's name, as in list_devices' this_computer.scripts"}
                }, "required": ["name"]}),
            ),
            ToolSpec::new(
                "open_link",
                "Open a web link (http/https) in a paired device's browser right away. \"example.com\" becomes https://example.com. The device must be connected and allow links (list_devices: opens_links). The result shows up in list_devices under recent_commands.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "url": {"type": "string", "description": "The link, e.g. https://example.com/page"}
                }, "required": ["device", "url"]}),
            ),
            ToolSpec::new(
                "place_screen",
                "Put a paired device's screen next to one of THIS computer's monitors, like arranging monitors in Windows display settings. Moving the mouse over that edge then moves it on the device, and the keyboard types there; moving back over the same edge returns. Monitors are numbered left to right (list_devices: this_computer.monitors). The arrangement is the same on all paired devices (list_devices: this_computer.desk), and placing works whether or not the device lets others control it (can_be_controlled) and while it's offline, once hubba has seen its screens. Devices never placed sit right of everything placed. The mouse only crosses where list_devices shows this_computer.can_send_mouse (Windows, and Linux on X11; a Steam Deck only receives).",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "side": {"type": "string", "enum": ["left", "right", "top", "bottom"]},
                    "monitor": {"type": "integer", "description": "Monitor number, 1 = leftmost. Default: the outermost monitor on that side."},
                    "offset": {"type": "integer", "description": "Pixels along that side, from its top (left/right) or left end (top/bottom). Default 0."}
                }, "required": ["device", "side"]}),
            ),
        ]
    }

    fn call_tool(&mut self, name: &str, a: Value) -> ToolResult {
        match name {
            "list_devices" => {
                let running = self.window_running();
                let snap = self.snapshot.get();
                let devices: Vec<Value> = self
                    .settings
                    .get()
                    .paired
                    .iter()
                    .map(|d| {
                        let live = snap.devices.iter().find(|s| s.id == d.id);
                        let commands: Vec<String> = match live.and_then(|s| s.commands_allowed) {
                            Some(true) => commands::Run::BUILT_IN
                                .iter()
                                .map(commands::Run::to_wire)
                                .chain(live.into_iter().flat_map(|s| s.scripts.iter().map(|x| x.name.clone())))
                                .collect(),
                            _ => Vec::new(),
                        };
                        json!({
                            "id": d.id,
                            "name": d.name,
                            "connected": running && live.is_some_and(|s| s.connected),
                            "address": live.map_or_else(|| d.last_addr.clone(), |s| s.address.clone()),
                            "commands": commands,
                            "opens_links": running && live.is_some_and(|s| s.connected && s.links_allowed == Some(true)),
                            "can_be_controlled": running && live.is_some_and(|s| s.connected && s.screen.is_some()),
                            "screen": live.and_then(|s| s.screen).map(|s| format!("{}x{}", s.w, s.h)),
                            "battery": live.filter(|s| running && s.connected).and_then(|s| s.battery),
                            "files_browsable": running && live.is_some_and(|s| s.connected && s.files_browsable == Some(true)),
                            "files_addable": running && live.is_some_and(|s| s.connected && s.files_addable),
                            "may_browse_my_files": d.browse_files,
                            "may_add_files_here": d.may_add_files(),
                            "may_control_this_computer": d.control,
                            "may_run_commands_here": d.run_commands,
                            "may_open_links_here": d.open_links,
                            "hubba_version": live.map_or_default(|s| s.app_version.clone()),
                            "version_compat": live.map_or_default(|s| s.version_compat.clone()),
                        })
                    })
                    .collect();
                let s = self.settings.get();
                Ok(json!({
                    "window_running": running,
                    "hidden": running && snap.hidden,
                    "devices": devices,
                    "recent_commands": snap.command_results,
                    "this_computer": {
                        "battery": battery::read(),
                        "controlled_by": snap.controlled_by,
                        "can_send_mouse": input::send_blocked().is_none(),
                        "can_send_mouse_why_not": input::send_blocked().unwrap_or_default(),
                        "monitors": input::monitors().iter().enumerate().map(|(i, m)| json!({"number": i + 1, "x": m.x, "y": m.y, "width": m.w, "height": m.h})).collect::<Vec<_>>(),
                        "desk": desk_json(&s.desk),
                        "scripts": s.scripts.iter().map(|x| json!({"name": x.name, "command": x.command})).collect::<Vec<_>>(),
                        "shared_with_allowed_devices": browse::shared_roots().iter().map(|r| json!({"name": r.name, "folder": r.root})).collect::<Vec<_>>(),
                        "download_folder": s.download_dir(),
                    },
                    "note": if running { "" } else { "The hubba window is not open, so nothing can be sent right now." },
                }))
            }
            "send_file" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let path = args::required_str(&a, "path")?;
                let p = std::path::Path::new(path);
                if !p.is_file() {
                    return Err(format!("`{path}` is not a file"));
                }
                let abs = std::fs::canonicalize(p).map_err(|e| e.to_string())?;
                let file = abs.to_string_lossy().into_owned();
                match args::str(&a, "folder")
                    .map(str::trim)
                    .filter(|f| !f.is_empty())
                {
                    Some(folder) => {
                        self.needs_window()?;
                        let snap = self.snapshot.get();
                        let live = snap.devices.iter().find(|d| d.id == id && d.connected);
                        if !live.is_some_and(|d| d.files_addable) {
                            return Err("that device doesn't let this computer add files to its folders (list_devices: files_addable); leave out `folder` to send it to its download folder".into());
                        }
                        self.act(Action::SendFileTo {
                            device_id: id.clone(),
                            file,
                            folder: folder.to_owned(),
                        });
                        Ok(
                            json!({"queued": true, "device_id": id, "path": abs, "folder": folder, "note": "a file with the same name there is kept; this one gets a new name like \"name (2)\""}),
                        )
                    }
                    None => {
                        self.needs_window()?;
                        // As in the window: a file is only sent to a device that is there.
                        let snap = self.snapshot.get();
                        if !snap.devices.iter().any(|d| d.id == id && d.connected) {
                            return Err("that device isn't connected right now, so nothing was sent; list_devices shows when it is back".into());
                        }
                        self.queue(OutboxItem {
                            device_id: id.clone(),
                            file: Some(file),
                            text: None,
                        });
                        Ok(json!({"queued": true, "device_id": id, "path": abs}))
                    }
                }
            }
            "send_text" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let text = args::required_str(&a, "text")?.to_owned();
                if text.len() > wire::MAX_CLIPBOARD {
                    return Err("text is too long (max 1 MB)".into());
                }
                self.needs_window()?;
                self.queue(OutboxItem {
                    device_id: id.clone(),
                    file: None,
                    text: Some(text),
                });
                Ok(json!({"queued": true, "device_id": id}))
            }
            "send_clipboard" => {
                self.needs_window()?;
                let device_id = self.find_device(args::required_str(&a, "device")?)?;
                self.act(Action::SendClipboard {
                    device_id: device_id.clone(),
                });
                Ok(json!({"queued": true, "device_id": device_id}))
            }
            "get_status" => Ok(self.status_json()),
            "hide_on_network" => {
                let id = self.find_network(args::str(&a, "network"))?;
                let network = id.clone();
                Ok(self.set(Action::HideNetwork { network }, |s| {
                    s.networks.answer(&id, false, hubba_core::time::now_unix());
                }))
            }
            "refresh" => {
                self.needs_window()?;
                self.act(Action::Rescan);
                Ok(json!({"ok": true}))
            }
            "connect_to_address" => {
                self.needs_window()?;
                let address = args::required_str(&a, "address")?.trim().to_owned();
                if address.is_empty() {
                    return Err("address is empty".into());
                }
                self.act(Action::ConnectTo { address });
                Ok(
                    json!({"ok": true, "note": "call get_status in a few seconds to see if it connected"}),
                )
            }
            "pair_device" => {
                self.needs_window()?;
                let device_id = self.find_seen(args::required_str(&a, "device")?)?;
                if self.settings.get().paired(&device_id).is_some() {
                    return Ok(json!({"already_paired": true, "device_id": device_id}));
                }
                self.act(Action::Pair {
                    device_id: device_id.clone(),
                });
                Ok(json!({
                    "requested": true,
                    "device_id": device_id,
                    "note": "Ask the person to check that both screens show the same 6-digit code and to confirm on BOTH computers (you can't confirm for them). get_status shows the code (pairing_code, empty for a second until both sides are ready) and when it's paired. The other computer needs a recent hubba."
                }))
            }
            "reject_pairing" => {
                self.needs_window()?;
                let device_id = self.find_seen(args::required_str(&a, "device")?)?;
                self.act(Action::RejectPair { device_id });
                Ok(json!({"ok": true}))
            }
            "unpair_device" => {
                let device_id = self.find_device(args::required_str(&a, "device")?)?;
                let id = device_id.clone();
                let r = self.set(Action::Unpair { device_id }, |s| {
                    s.paired.retain(|d| d.id != id);
                });
                Ok(r)
            }
            "forget_lost_device" => {
                let device_id = self.find_device(args::required_str(&a, "device")?)?;
                let id = device_id.clone();
                let r = self.set(Action::ForgetLost { device_id }, |s| {
                    let name = s.paired(&id).map_or_default(|d| d.name.clone());
                    s.paired.retain(|d| d.id != id);
                    s.remember_forgotten(wire::ForgottenDevice {
                        id,
                        name,
                        at: hubba_core::time::now_unix(),
                    });
                });
                Ok(r)
            }
            "set_computer_name" => {
                let name = args::required_str(&a, "name")?.to_owned();
                let n = wire::clean_name(&name);
                Ok(self.set(Action::SetName { name }, |s| s.name = n))
            }
            "set_download_folder" => {
                let dir = args::required_str(&a, "path")?.trim().to_owned();
                if !dir.is_empty() && !std::path::Path::new(&dir).is_absolute() {
                    return Err("give an absolute folder path".into());
                }
                let d = dir.clone();
                Ok(self.set(Action::SetDownloadDir { dir }, |s| s.download_dir = d))
            }
            "set_clipboard_sharing" => {
                let on = a
                    .get("on")
                    .and_then(Value::as_bool)
                    .ok_or("missing required boolean argument `on`")?;
                Ok(self.set(Action::SetClipboardSync { on }, |s| s.clipboard_sync = on))
            }
            "set_receive_notifications" => {
                let on = a
                    .get("on")
                    .and_then(Value::as_bool)
                    .ok_or("missing required boolean argument `on`")?;
                Ok(self.set(Action::SetNotifyOnReceive { on }, |s| {
                    s.notify_on_receive = on;
                }))
            }
            "set_task_sync" => {
                let device_id = self.find_device(args::required_str(&a, "device")?)?;
                let on = a
                    .get("on")
                    .and_then(Value::as_bool)
                    .ok_or("missing required boolean argument `on`")?;
                let id = device_id.clone();
                Ok(self.set(Action::SetSyncTasks { device_id, on }, |s| {
                    if let Some(d) = s.paired_mut(&id) {
                        d.sync_tasks = on;
                    }
                }))
            }
            "cancel_transfer" => {
                self.needs_window()?;
                let device_id = args::required_str(&a, "device_id")?.to_owned();
                let tid = a
                    .get("tid")
                    .and_then(Value::as_u64)
                    .ok_or("missing required integer argument `tid`")?;
                let incoming = a
                    .get("incoming")
                    .and_then(Value::as_bool)
                    .ok_or("missing required boolean argument `incoming`")?;
                self.act(Action::Cancel {
                    device_id,
                    tid,
                    incoming,
                });
                Ok(json!({"ok": true}))
            }
            "clear_finished_transfers" => {
                self.needs_window()?;
                self.act(Action::ClearFinished);
                Ok(json!({"ok": true}))
            }
            "run_command" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let what = args::required_str(&a, "command")?;
                let action = match commands::Run::parse(what) {
                    Some(commands::Run::Script(_)) | None => {
                        // A script name, as listed by list_devices.
                        let snap = self.snapshot.get();
                        let live = snap.devices.iter().find(|d| d.id == id);
                        let wanted = what.trim().to_lowercase();
                        let script = live
                            .into_iter()
                            .flat_map(|d| d.scripts.iter())
                            .find(|s| s.name.to_lowercase() == wanted)
                            .ok_or_else(|| {
                                format!("`{what}` is not lock, sleep, restart, shutdown or a script on that device")
                            })?;
                        commands::Run::Script(script.id.clone())
                    }
                    Some(a) => a,
                };
                self.needs_window()?;
                self.act(Action::RunCommand {
                    device_id: id.clone(),
                    command: action.to_wire(),
                });
                Ok(json!({
                    "queued": true,
                    "device_id": id,
                    "command": action.to_wire(),
                    "note": "list_devices shows the result under recent_commands within a few seconds"
                }))
            }
            "add_script" => {
                let name = wire::clean_name(args::required_str(&a, "name")?);
                let command = args::required_str(&a, "command")?.trim().to_owned();
                if command.is_empty() {
                    return Err("`command` is empty".into());
                }
                if self
                    .settings
                    .get()
                    .scripts
                    .iter()
                    .any(|s| s.name.eq_ignore_ascii_case(&name))
                {
                    return Err(format!("there is already a command called `{name}`"));
                }
                let mut list = self.settings.get().scripts.clone();
                list.push(model::Script {
                    id: commands::new_script_id(&list),
                    name: name.clone(),
                    command,
                });
                let l = list.clone();
                let mut r = self.set(Action::SetScripts { scripts: list }, |s| s.scripts = l);
                r["added"] = json!(name);
                Ok(r)
            }
            "remove_script" => {
                let name = args::required_str(&a, "name")?.trim().to_lowercase();
                let mut list = self.settings.get().scripts.clone();
                let before = list.len();
                list.retain(|x| x.name.to_lowercase() != name);
                if list.len() == before {
                    return Err(format!("no command called `{name}` on this computer"));
                }
                let l = list.clone();
                let mut r = self.set(Action::SetScripts { scripts: list }, |s| s.scripts = l);
                r["removed"] = json!(name);
                Ok(r)
            }
            "open_link" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let url = links::normalize(args::required_str(&a, "url")?)?;
                self.needs_window()?;
                self.act(Action::OpenLink {
                    device_id: id.clone(),
                    url: url.clone(),
                });
                Ok(json!({
                    "queued": true,
                    "device_id": id,
                    "url": url,
                    "note": "list_devices shows the result under recent_commands within a few seconds"
                }))
            }
            "place_screen" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let side: input::layout::Side =
                    hubba_core::serde_json::from_value(a.get("side").cloned().unwrap_or_default())
                        .map_err(|_| "`side` must be left, right, top or bottom")?;
                self.settings.reload_if_changed();
                // Arranging is only setup: it works whether or not that device lets this
                // one control it, and while it's offline (its last known screens).
                let block = self
                    .settings
                    .get()
                    .desk
                    .get(&id)
                    .and_then(|d| desk::bounds(&d.monitors))
                    .ok_or("hubba doesn't know that device's screens yet: connect it once")?;
                let monitors = input::monitors();
                if monitors.is_empty() {
                    return Err("this computer's monitors can't be read here (yet)".into());
                }
                let monitor = match a.get("monitor").and_then(Value::as_u64) {
                    Some(n) => *monitors
                        .get((n as usize).wrapping_sub(1))
                        .ok_or(format!("there are {} monitors", monitors.len()))?,
                    None => {
                        use input::layout::Side;
                        let key = |m: &&input::layout::Rect| match side {
                            Side::Right => m.x + m.w,
                            Side::Left => -m.x,
                            Side::Bottom => m.y + m.h,
                            Side::Top => -m.y,
                        };
                        *monitors.iter().max_by_key(key).expect("not empty")
                    }
                };
                // Clamped: an agent's huge number must neither wrap around nor overflow
                // the screen arithmetic below (no screen layout is 100 000 px wide).
                let offset = a.get("offset").and_then(Value::as_i64).unwrap_or(0);
                let offset = offset.clamp(-100_000, 100_000) as i32;
                let (x, y) = input::layout::beside(monitor, side, offset, (block.w, block.h));
                // `beside` gives where its screens' outer box goes; the device is placed
                // by its desktop's corner.
                let (x, y) = (x - block.x, y - block.y);
                // The window works out where that is on the shared desk.
                self.needs_window()?;
                self.act(Action::PlaceScreen {
                    device_id: id.clone(),
                    x,
                    y,
                });
                let mut r = json!({"ok": true, "applied": "by the open hubba window, within a second, and on all your devices"});
                r["placed_at"] = json!({"x": x, "y": y, "width": block.w, "height": block.h});
                Ok(r)
            }
            "browse_files" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let path = args::str(&a, "path").unwrap_or("").trim().to_owned();
                self.needs_window()?;
                self.browse_files(&id, &path)
            }
            "get_file" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let path = args::required_str(&a, "path")?.trim().to_owned();
                if path.trim_matches('/').is_empty() {
                    return Err("`path` is empty; use a file's path from browse_files".into());
                }
                self.needs_window()?;
                self.act(Action::Fetch {
                    device_id: id.clone(),
                    path: path.clone(),
                });
                Ok(json!({
                    "queued": true,
                    "device_id": id,
                    "path": path,
                    "saved_to": self.settings.get().download_dir(),
                    "note": "the device sends it as a file transfer: get_status shows progress and the saved path; list_devices' recent_commands shows if it was refused"
                }))
            }
            "stop_file_browsing" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let device_id = id.clone();
                Ok(self.set(Action::StopFileBrowsing { device_id }, |s| {
                    if let Some(d) = s.paired_mut(&id) {
                        d.browse_files = false;
                    }
                }))
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        self.ensure_service();
        match &self.service {
            Some(s) => {
                s.set_repaint(ui.ctx());
                ui::show(ui, s, &mut self.ui);
            }
            None => ui::not_running(ui, self.start_error.as_ref().map(|(e, _)| e.as_str())),
        }
    }
}

/// The desk for agents: each device's screens where they sit, in desk pixels.
fn desk_json(d: &desk::Desk) -> Value {
    d.devices
        .iter()
        .filter(|x| !x.monitors.is_empty())
        .map(|x| {
            json!({
                "device_id": x.id,
                "name": x.name,
                "placed": x.pos.is_some(),
                "screens": x.placed_monitors().iter().map(|m| json!({"x": m.x, "y": m.y, "width": m.w, "height": m.h})).collect::<Vec<_>>(),
            })
        })
        .collect()
}

#[cfg(test)]
mod agent_tools {
    use super::*;

    fn plugin(name: &str) -> (DevicesPlugin, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("hubba-dev-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        (DevicesPlugin::new(&PluginContext::new(&d)), d)
    }

    #[test]
    fn settings_without_the_window() {
        let (mut p, d) = plugin("off");
        assert!(p.tools().iter().all(|t| t.input_schema["type"] == "object"));
        p.call_tool("set_computer_name", json!({"name": "Laptop"}))
            .unwrap();
        p.call_tool("set_clipboard_sharing", json!({"on": false}))
            .unwrap();
        assert!(p
            .call_tool("set_download_folder", json!({"path": "relative/dir"}))
            .is_err());
        let st = p.call_tool("get_status", json!({})).unwrap();
        assert_eq!(st["window_running"], false);
        assert_eq!(st["this_computer"]["name"], "Laptop");
        assert_eq!(st["this_computer"]["clipboard_sync"], false);
        assert_eq!(st["this_computer"]["notify_on_receive"], true);
        p.call_tool("set_receive_notifications", json!({"on": false}))
            .unwrap();
        let st = p.call_tool("get_status", json!({})).unwrap();
        assert_eq!(st["this_computer"]["notify_on_receive"], false);
        p.settings.update(|s| {
            s.paired.push(model::PairedDevice {
                id: "abcdef123456".into(),
                name: "Desktop".into(),
                last_addr: String::new(),
                paired_at: 0,
                last_seen: 0,
                sync_tasks: true,
                browse_files: false,
                add_files: false,
                files_split: None,
                control: false,
                run_commands: false,
                open_links: false,
                use_assistant: false,
            });
        });
        p.call_tool("set_task_sync", json!({"device": "desk", "on": false}))
            .unwrap();
        let st = p.call_tool("get_status", json!({})).unwrap();
        assert_eq!(st["task_sync"][0]["on"], false);
        // Needs the window: a clear error instead of a silent queue.
        assert!(p.call_tool("refresh", json!({})).is_err());
        assert!(p.call_tool("nope", json!({})).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// T-152: an agent can hide hubba on a network, and only that.
    #[test]
    fn a_click_in_the_sidebar_leaves_networks() {
        let (mut p, d) = plugin("home");
        for sub_page in ["@networks", "@this", "@files:abcdef123456:"] {
            p.go_to_location(sub_page);
            assert!(p.location().starts_with(sub_page));
            p.go_home();
            assert_eq!(p.location(), "");
        }
        drop(p);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn agents_can_hide_but_not_trust() {
        let (mut p, d) = plugin("net");
        let net = |id: &str, name: &str| net::Network {
            id: id.into(),
            name: name.into(),
            kind: None,
            router: Some("10.0.0.1".parse().unwrap()),
            ip: "10.0.0.7".parse().unwrap(),
            mask: "255.255.255.0".parse().unwrap(),
        };
        p.settings.update(|s| {
            for n in [
                net("r1", "Home wifi"),
                net("r2", "Guest"),
                net("r3", "Guest"),
            ] {
                s.networks.seen(&n, 1);
                s.networks.answer(&n.id, true, 1);
            }
        });
        let hide = |p: &mut DevicesPlugin, a: Value| p.call_tool("hide_on_network", a);
        hide(&mut p, json!({"network": "home WIFI"})).unwrap();
        assert!(!p.settings.get().networks.trusts("r1"));
        let which = hide(&mut p, json!({"network": "Guest"})).unwrap_err();
        assert!(which.contains("r2") && which.contains("r3"), "{which}");
        assert!(hide(&mut p, json!({"network": "Nowhere"})).is_err());
        assert!(hide(&mut p, json!({})).is_err(), "not on a network now");
        hide(&mut p, json!({"network": "r2"})).unwrap();
        assert!(!p.settings.get().networks.trusts("r2"));
        assert!(p.settings.get().networks.trusts("r3"));
        assert!(
            !p.tools().iter().any(|t| t.name.contains("trust")),
            "trusting is for the person"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_crashed_window_is_not_asked() {
        let (mut p, d) = plugin("crashed");
        p.snapshot.update(|s| s.running = true);
        assert!(p.call_tool("refresh", json!({})).is_ok());
        // Nobody listens on a port that was free a moment ago.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        std::fs::write(
            hubba_core::window::port_file(p.ctx.data_dir()),
            port.to_string(),
        )
        .unwrap();
        let e = p.call_tool("refresh", json!({})).unwrap_err();
        assert!(e.contains("isn't open"), "{e}");
        assert_eq!(p.outbox.get().actions, [Action::Rescan]);
        // A setting is saved right away instead.
        p.call_tool("set_computer_name", json!({"name": "Laptop"}))
            .unwrap();
        assert_eq!(p.settings.get().name, "Laptop");
        assert_eq!(p.status_json()["window_running"], false);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn requests_go_to_the_window() {
        let (mut p, d) = plugin("on");
        p.snapshot.update(|s| {
            s.running = true;
            s.devices.push(model::SnapshotDevice {
                id: "abcdef123456".into(),
                name: "Desktop".into(),
                paired: false,
                connected: true,
                address: "192.168.1.5:41820".into(),
                pairing: String::new(),
                pairing_code: String::new(),
                app_version: String::new(),
                version_compat: String::new(),
                commands_allowed: None,
                links_allowed: None,
                screen: None,
                battery: None,
                files_browsable: None,
                files_addable: false,
                scripts: Vec::new(),
            });
        });
        p.call_tool("pair_device", json!({"device": "desk"}))
            .unwrap();
        p.call_tool("set_computer_name", json!({"name": "Laptop"}))
            .unwrap();
        p.call_tool("refresh", json!({})).unwrap();
        assert!(p
            .call_tool("unpair_device", json!({"device": "desk"}))
            .is_err());
        assert_eq!(
            p.outbox.get().actions,
            vec![
                Action::Pair {
                    device_id: "abcdef123456".into()
                },
                Action::SetName {
                    name: "Laptop".into()
                },
                Action::Rescan,
            ]
        );
        // The window applies settings itself, so the file isn't touched here.
        assert_eq!(p.settings.get().name, "");

        // A file only goes to a device that is there.
        p.settings.update(|s| {
            s.paired.push(model::PairedDevice {
                id: "abcdef123456".into(),
                name: "Desktop".into(),
                last_addr: String::new(),
                paired_at: 0,
                last_seen: 0,
                sync_tasks: true,
                browse_files: false,
                add_files: false,
                files_split: None,
                control: false,
                run_commands: false,
                open_links: false,
                use_assistant: false,
            });
        });
        let file = d.join("photo.jpg");
        std::fs::write(&file, "x").unwrap();
        let send = json!({"device": "desk", "path": file});
        p.snapshot.update(|s| s.devices[0].connected = false);
        let refused = p.call_tool("send_file", send.clone()).unwrap_err();
        assert!(refused.contains("isn't connected"), "{refused}");
        assert!(p.outbox.get().requests.is_empty());
        p.snapshot.update(|s| s.devices[0].connected = true);
        p.call_tool("send_file", send).unwrap();
        assert_eq!(p.outbox.get().requests.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn file_tools() {
        let (mut p, d) = plugin("files");
        let id = "cd".repeat(32);
        p.settings.update(|s| {
            s.paired.push(model::PairedDevice {
                id: id.clone(),
                name: "Desktop".into(),
                last_addr: String::new(),
                paired_at: 0,
                last_seen: 0,
                sync_tasks: true,
                browse_files: false,
                add_files: false,
                files_split: None,
                control: false,
                run_commands: false,
                open_links: false,
                use_assistant: false,
            });
        });
        // Only the person turns browsing on or picks folders: an AI can only stop it.
        let names: Vec<String> = p.tools().into_iter().map(|t| t.name).collect();
        assert!(!names.iter().any(|n| n.contains("share")));
        assert!(!names.iter().any(|n| n == "set_file_browsing"));
        p.settings.update(|s| s.paired[0].browse_files = true);
        p.call_tool("stop_file_browsing", json!({"device": "desk"}))
            .unwrap();
        assert!(!p.settings.get().paired[0].browse_files);
        // Window closed: browsing needs the window.
        assert!(p
            .call_tool("browse_files", json!({"device": "desk"}))
            .is_err());

        // Window open: requests go to it, and browse_files waits for its answer.
        p.snapshot.update(|s| s.running = true);
        let ctx = p.ctx.clone();
        let window = std::thread::spawn(move || {
            let mut outbox: JsonStore<Outbox> = ctx.store(ID, "outbox.json").without_history();
            let start = Instant::now();
            loop {
                outbox.reload_if_changed();
                let asked = outbox.get().actions.iter().find_map(|a| match a {
                    Action::Browse { request, path, .. } => Some((*request, path.clone())),
                    _ => None,
                });
                if let Some((request, path)) = asked {
                    let mut out: JsonStore<model::BrowseResults> =
                        ctx.store(ID, "browse.json").without_history();
                    out.update(|r| {
                        r.results.push(model::BrowseResult {
                            request,
                            device_id: "cd".repeat(32),
                            path,
                            entries: vec![browse::Entry {
                                name: "plan.pdf".into(),
                                dir: false,
                                size: 12,
                                modified: 1,
                            }],
                            error: String::new(),
                            truncated: false,
                            location: String::new(),
                        });
                    });
                    return;
                }
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let got = p
            .call_tool("browse_files", json!({"device": "desk", "path": "Docs"}))
            .unwrap();
        window.join().unwrap();
        assert_eq!(got["entries"][0]["path"], "Docs/plan.pdf");
        assert_eq!(got["entries"][0]["folder"], false);
        assert_eq!(got["entries"][0]["size"], 12);
        p.call_tool(
            "get_file",
            json!({"device": "desk", "path": "Docs/plan.pdf"}),
        )
        .unwrap();
        assert!(p
            .call_tool("get_file", json!({"device": "desk", "path": "/"}))
            .is_err());
        assert!(p.outbox.get().actions.contains(&Action::Fetch {
            device_id: id.clone(),
            path: "Docs/plan.pdf".into()
        }));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn command_tools() {
        let (mut p, d) = plugin("cmd");
        let id = "ab".repeat(32);
        p.settings.update(|s| {
            s.paired.push(model::PairedDevice {
                id: id.clone(),
                name: "Laptop".into(),
                last_addr: String::new(),
                paired_at: 0,
                last_seen: 0,
                sync_tasks: true,
                browse_files: false,
                add_files: false,
                files_split: None,
                control: false,
                run_commands: false,
                open_links: false,
                use_assistant: false,
            });
        });
        // Window closed: can't reach devices; settings are saved directly.
        assert!(p
            .call_tool("run_command", json!({"device": "lap", "command": "lock"}))
            .is_err());
        p.call_tool(
            "add_script",
            json!({"name": "Mute", "command": "pactl set-sink-mute 0 1"}),
        )
        .unwrap();
        assert_eq!(p.settings.get().scripts[0].name, "Mute");
        assert!(p
            .call_tool("add_script", json!({"name": "mute", "command": "x"}))
            .is_err());

        p.snapshot.update(|s| {
            s.running = true;
            s.updated = hubba_core::time::now_unix();
            s.devices.push(model::SnapshotDevice {
                id: id.clone(),
                name: "Laptop".into(),
                paired: true,
                connected: true,
                address: String::new(),
                pairing: String::new(),
                pairing_code: String::new(),
                app_version: String::new(),
                version_compat: String::new(),
                commands_allowed: Some(true),
                links_allowed: Some(true),
                screen: Some(wire::Screen { w: 1280, h: 800 }),
                battery: Some(battery::Battery {
                    percent: 15,
                    charging: false,
                }),
                files_browsable: Some(true),
                files_addable: false,
                scripts: vec![wire::ScriptInfo {
                    id: "s9".into(),
                    name: "Start music".into(),
                }],
            });
        });
        p.call_tool(
            "run_command",
            json!({"device": "lap", "command": "Shut down"}),
        )
        .unwrap();
        p.call_tool(
            "run_command",
            json!({"device": "lap", "command": "start music"}),
        )
        .unwrap();
        assert!(p
            .call_tool("run_command", json!({"device": "lap", "command": "dance"}))
            .is_err());
        // What other devices may do here is only for the person to choose.
        for tool in [
            "set_allow_commands",
            "set_allow_links",
            "set_allow_input",
            "set_allow_assistant",
            "set_access",
        ] {
            assert!(p.call_tool(tool, json!({"allow": true})).is_err(), "{tool}");
        }
        let sent = p
            .call_tool(
                "open_link",
                json!({"device": "lap", "url": "youtube.com/watch?v=1&t=2"}),
            )
            .unwrap();
        assert_eq!(sent["url"], "https://youtube.com/watch?v=1&t=2");
        assert!(p
            .call_tool(
                "open_link",
                json!({"device": "lap", "url": "file:///etc/passwd"})
            )
            .is_err());
        let listed = p.call_tool("list_devices", json!({})).unwrap();
        assert_eq!(listed["devices"][0]["opens_links"], true);
        assert_eq!(listed["devices"][0]["can_be_controlled"], true);
        assert_eq!(listed["devices"][0]["screen"], "1280x800");
        assert_eq!(listed["devices"][0]["battery"]["percent"], 15);
        assert_eq!(listed["devices"][0]["battery"]["charging"], false);
        assert_eq!(
            p.outbox.get().actions,
            vec![
                Action::RunCommand {
                    device_id: id.clone(),
                    command: "shutdown".into()
                },
                Action::RunCommand {
                    device_id: id.clone(),
                    command: "script:s9".into()
                },
                Action::OpenLink {
                    device_id: id.clone(),
                    url: "https://youtube.com/watch?v=1&t=2".into()
                },
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod end_to_end {
    //! Two devices on this computer: pair them, share the clipboard, send a file.

    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use super::model::Access;
    use super::service::{Command, DeviceView, Event, Pairing, Service, Status, TransferState};
    use hubba_core::PluginContext;

    /// What `on` shows about device `id`, checked by `ok`.
    pub(crate) fn sb_view(on: &Service, id: &str, ok: impl Fn(&DeviceView) -> bool) -> bool {
        on.status().devices.iter().any(|d| d.id == id && ok(d))
    }

    pub(crate) fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hubba-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub(crate) fn wait_for(
        a: &Service,
        b: &Service,
        what: &str,
        ok: impl Fn(&Status, &Status) -> bool,
    ) {
        let start = Instant::now();
        loop {
            a.heartbeat();
            b.heartbeat();
            if ok(&a.status(), &b.status()) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "timed out waiting for {what}\nA: {:?}\nB: {:?}",
                a.status().notices,
                b.status().notices
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The code `on` shows while pairing with `id` ("" while it isn't known yet).
    fn code_on(on: &Service, id: &str) -> Option<(String, bool)> {
        on.status()
            .devices
            .into_iter()
            .find(|d| d.id == id)
            .and_then(|d| match d.pairing {
                Pairing::Incoming { code, .. } => Some((code, true)),
                Pairing::Outgoing { code, .. } => Some((code, false)),
                Pairing::None => None,
            })
    }

    /// A asks to pair, both see the same code, both confirm.
    pub(crate) fn pair(a: &Service, b: &Service, a_id: &str, b_id: &str) {
        a.send(Command::Pair(b_id.to_owned()));
        wait_for(a, b, "both show the code", |_, _| {
            let ca = code_on(a, b_id);
            let cb = code_on(b, a_id);
            ca.is_some_and(|c| !c.0.is_empty()) && cb.is_some_and(|c| !c.0.is_empty())
        });
        let (code_a, a_incoming) = code_on(a, b_id).unwrap();
        let (code_b, b_incoming) = code_on(b, a_id).unwrap();
        assert_eq!(code_a, code_b);
        assert_eq!(code_a.len(), 7, "six digits: {code_a}");
        assert!(!a_incoming && b_incoming);
        // One side saying yes is not enough.
        b.send(Command::AcceptPair(a_id.to_owned()));
        wait_for(a, b, "B confirmed", |_, sb| {
            sb.devices.iter().any(|d| {
                d.id == a_id
                    && matches!(
                        d.pairing,
                        Pairing::Incoming {
                            confirmed: true,
                            ..
                        }
                    )
            })
        });
        std::thread::sleep(Duration::from_millis(200));
        a.heartbeat();
        b.heartbeat();
        assert!(!sb_view(a, b_id, |d| d.paired));
        assert!(!sb_view(b, a_id, |d| d.paired));
        a.send(Command::AcceptPair(b_id.to_owned()));
        wait_for(a, b, "paired", |sa, sb| {
            sa.devices.iter().any(|d| d.id == b_id && d.paired)
                && sb.devices.iter().any(|d| d.id == a_id && d.paired)
        });
    }

    /// Both only wrote and neither read, so both stood still until the link timed out, and
    /// then again.
    #[test]
    fn both_send_a_big_file_at_once() {
        let (da, db) = (temp("both-a"), temp("both-b"));
        let (ctx_a, ctx_b) = (
            PluginContext::new(da.join("data")),
            PluginContext::new(db.join("data")),
        );
        let a = Service::start(&ctx_a).unwrap();
        let b = Service::start(&ctx_b).unwrap();
        for (s, dir) in [(&a, &da), (&b, &db)] {
            let to = dir.join("in").to_string_lossy().into_owned();
            s.send(Command::SetDownloadDir(to));
        }
        wait_for(&a, &b, "start", |sa, sb| {
            sa.port != 0 && sb.port != 0 && sa.running && sb.running
        });
        let port_a = a.status().port;
        b.send(Command::ConnectTo(format!("127.0.0.1:{port_a}")));
        wait_for(&a, &b, "connection", |sa, sb| {
            sa.devices.iter().any(|d| d.connected) && sb.devices.iter().any(|d| d.connected)
        });
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        pair(&a, &b, &a_id, &b_id);

        let data: Vec<u8> = (0..30_000_000u32).map(|i| (i >> 3) as u8).collect();
        for (s, dir, to) in [(&a, &da, &b_id), (&b, &db, &a_id)] {
            let file = dir.join("big.bin");
            std::fs::write(&file, &data).unwrap();
            s.send(Command::SendFiles(to.clone(), vec![file]));
        }
        wait_for(&a, &b, "both files saved", |sa, sb| {
            [sa, sb].into_iter().all(|s| {
                s.transfers.len() == 2
                    && s.transfers
                        .iter()
                        .all(|t| matches!(t.state, TransferState::Done(_)))
            })
        });
        for dir in [&da, &db] {
            assert!(std::fs::read(dir.join("in").join("big.bin")).unwrap() == data);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Two devices that are paired and connected. `old`: the second runs an older hubba,
    /// which takes a board only as one message.
    fn two(name: &str, old: bool) -> [Side; 2] {
        let start = |side: &str| {
            let dir = temp(&format!("{name}-{side}"));
            let ctx = PluginContext::new(dir.join("data"));
            let s = Service::start(&ctx).unwrap();
            s.send(Command::SetName(side.into()));
            (ctx, s)
        };
        let ((ctx_a, a), (ctx_b, b)) = (start("Desk"), start("Laptop"));
        b.pretend_older(old);
        wait_for(&a, &b, "start", |sa, sb| {
            sa.port != 0 && sb.port != 0 && sa.my_name == "Desk" && sb.my_name == "Laptop"
        });
        b.send(Command::ConnectTo(format!("127.0.0.1:{}", a.status().port)));
        let connected = |s: &Status| s.devices.iter().any(|d| d.connected);
        wait_for(&a, &b, "connection", |sa, sb| {
            connected(sa) && connected(sb)
        });
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        pair(&a, &b, &a_id, &b_id);
        [(ctx_a, a, a_id), (ctx_b, b, b_id)]
    }

    /// A chat on the laptop with the assistant of the desktop, once that one says yes.
    #[test]
    fn chats_with_the_assistant_of_another_device() {
        use hubba_core::chat::{Ask, ChatHub, Command as Do, Event, RemoteChat, ALL};
        let [desk, laptop] = two("chat", false);
        let hosts = laptop.0.chats();
        let (tell, asked) = std::sync::mpsc::channel();
        let hub = desk.0.chats();
        let answers = std::sync::Arc::downgrade(&hub);
        hub.host(Some(std::sync::Arc::new(
            move |device: &str, chat, ask: Ask| {
                let hub: std::sync::Arc<ChatHub> = answers.upgrade().unwrap();
                if let Ask::Do(Do::Say(text)) = &ask {
                    hub.say(device, chat, Some(Event::Text(text.to_uppercase())));
                }
                tell.send((chat, ask)).unwrap();
            },
        )));
        let soon = Duration::from_secs(20);

        // Not without being let. Even one that asks anyway only hears that it is over.
        wait_for(&desk.1, &laptop.1, "an assistant", |sa, _| sa.assistant);
        assert!(hosts.hosts().is_empty());
        hosts.set_host(&desk.2, Some("Desk"));
        let sneaky = RemoteChat::open(&hosts, &desk.2, || {});
        assert!(sneaky.events.recv_timeout(soon).is_err());
        assert!(asked.try_recv().is_err());
        drop(sneaky);

        let let_it = |on| {
            let c = Command::SetAccess(laptop.2.clone(), Access::Assistant, on);
            desk.1.send(c);
        };
        hosts.set_host(&desk.2, None);
        let_it(true);
        wait_for(&desk.1, &laptop.1, "being let", |_, _| {
            hosts
                .hosts()
                .iter()
                .any(|h| h.id == desk.2 && h.name == "Desk")
        });
        let chat = RemoteChat::open(&hosts, &desk.2, || {});
        chat.send(Do::Say("hej å".into()));
        assert_eq!(
            chat.events.recv_timeout(soon),
            Ok(Event::Text("HEJ Å".into()))
        );
        let mut first = asked.recv_timeout(soon).unwrap().1;
        if first == Ask::Close {
            // Of the sneaky one, when it arrives after the yes.
            first = asked.recv_timeout(soon).unwrap().1;
        }
        assert_eq!(first, Ask::Open);
        assert_eq!(
            asked.recv_timeout(soon).unwrap().1,
            Ask::Do(Do::Say("hej å".into()))
        );

        // Closed there when it is closed here, and when it may not anymore.
        drop(chat);
        assert_eq!(asked.recv_timeout(soon).unwrap().1, Ask::Close);
        let chat = RemoteChat::open(&hosts, &desk.2, || {});
        assert_eq!(asked.recv_timeout(soon).unwrap().1, Ask::Open);
        let_it(false);
        assert_eq!(asked.recv_timeout(soon).unwrap(), (ALL, Ask::Close));
        wait_for(&desk.1, &laptop.1, "not being let", |_, _| {
            hosts.hosts().is_empty()
        });
        chat.send(Do::Say("still there?".into()));
        assert!(chat.events.recv_timeout(soon).is_err());
        assert!(asked.try_recv().is_err());
        drop(chat);

        // On a network the person hasn't said yes to: over at once too.
        let_it(true);
        wait_for(&desk.1, &laptop.1, "being let again", |_, _| {
            !hosts.hosts().is_empty()
        });
        let chat = RemoteChat::open(&hosts, &desk.2, || {});
        while asked.recv_timeout(soon).unwrap().1 != Ask::Open {}
        let net = crate::net::Network {
            id: "cafe".into(),
            name: "Cafe".into(),
            kind: None,
            router: Some("127.0.0.2".parse().unwrap()),
            ip: "127.0.0.1".parse().unwrap(),
            mask: "255.0.0.0".parse().unwrap(),
        };
        desk.1.inject(crate::service::Event::Networks(vec![net]));
        assert_eq!(asked.recv_timeout(soon).unwrap(), (ALL, Ask::Close));
        assert!(chat.events.recv_timeout(soon).is_err());
        drop(chat);
        desk.1.send(Command::TrustNetwork("cafe".into(), true));

        // Lost: over at once, on both sides, and it can't be opened again.
        wait_for(&desk.1, &laptop.1, "being let again", |_, _| {
            !hosts.hosts().is_empty()
        });
        let chat = RemoteChat::open(&hosts, &desk.2, || {});
        while asked.recv_timeout(soon).unwrap().1 != Ask::Open {}
        desk.1.send(Command::ForgetLost(laptop.2.clone()));
        assert_eq!(asked.recv_timeout(soon).unwrap(), (ALL, Ask::Close));
        assert!(chat.events.recv_timeout(soon).is_err());
        let again = RemoteChat::open(&hosts, &desk.2, || {});
        assert!(again.events.recv_timeout(soon).is_err());
        drop(again);
        std::thread::sleep(Duration::from_millis(200));
        assert!(asked.try_iter().all(|(_, ask)| ask == Ask::Close));
        drop((desk, laptop));
        tidy("chat");
    }

    fn tidy(name: &str) {
        for side in ["Desk", "Laptop"] {
            let _ = std::fs::remove_dir_all(temp(&format!("{name}-{side}")));
        }
    }

    type Side = (PluginContext, Service, String);

    /// Publish `board` at `from`, and wait until it is at `to`.
    fn sync_board(from: &Side, to: &Side, board: &str) {
        from.0.sync_hub().publish("tasks", board.into());
        let hub = to.0.sync_hub();
        wait_for(&from.1, &to.1, "the board", |_, _| {
            hub.take_inbox("tasks").iter().any(|i| i.data == board)
        });
    }

    /// A board of about `size` bytes, as different from one task to the next as real ones.
    fn board(size: usize, edit: usize) -> String {
        let mut b = format!("{{\"edit\":{edit},\"tasks\":[");
        let mut n = 0u64;
        while b.len() < size {
            n += 1;
            let h = hubba_core::sync::hash64(&n.to_le_bytes());
            let _ = write!(b, "{{\"uid\":\"{h:x}\",\"title\":\"Task {n}\\n\"}},");
        }
        b + "0]}"
    }

    #[test]
    fn a_board_of_any_size_syncs_both_ways() {
        let [a, b] = two("bigboard", false);
        // Over the 3 MB where it used to stop.
        sync_board(&a, &b, &board(9_000_000, 1));
        sync_board(&b, &a, &board(10_000_000, 2));
        // An edit, and hubba is closed at once: it still gets there.
        let last = board(9_000_000, 3);
        a.0.sync_hub().publish("tasks", last.clone());
        std::thread::sleep(Duration::from_millis(50));
        drop(a.1);
        let start = Instant::now();
        let hub = b.0.sync_hub();
        while !hub.take_inbox("tasks").iter().any(|i| i.data == last) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "the last edit never came"
            );
            b.1.heartbeat();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(b.1.status().not_synced, 0);
        tidy("bigboard");
    }

    /// The other computer stays on an older hubba: small boards sync as before, and when
    /// one gets too big for it hubba says so until it is updated.
    #[test]
    fn an_older_hubba_syncs_until_the_board_is_too_big_for_it() {
        let [a, b] = two("olderhubba", true);
        sync_board(&a, &b, &board(100_000, 1));
        sync_board(&b, &a, &board(2_000_000, 2));
        assert_eq!((a.1.not_synced(), a.1.at_a_glance()), (None, (false, 1)));

        let big = board(4_000_000, 3);
        a.0.sync_hub().publish("tasks", big.clone());
        wait_for(&a.1, &b.1, "a warning", |sa, _| sa.not_synced == 1);
        let said = a.1.status().problems;
        assert!(said[0].contains("Update hubba"), "{said:?}");
        let short = Some("Tasks aren't syncing to Laptop".to_owned());
        assert_eq!((a.1.not_synced(), a.1.at_a_glance()), (short, (true, 1)));
        // Nothing broke: what is changed there still comes here.
        sync_board(&b, &a, &board(2_000_000, 4));
        assert!(b.0.sync_hub().take_inbox("tasks").is_empty());
        // Sync switched off for it: nothing to say. On again: it still doesn't work.
        a.1.send(Command::SetSyncTasks(b.2.clone(), false));
        wait_for(&a.1, &b.1, "no warning", |sa, _| sa.not_synced == 0);
        a.1.send(Command::SetSyncTasks(b.2.clone(), true));
        wait_for(&a.1, &b.1, "the warning again", |sa, _| sa.not_synced == 1);

        // Updated, and connected again: the board is there and the warning gone.
        b.1.pretend_older(false);
        b.1.send(Command::ConnectTo(format!(
            "127.0.0.1:{}",
            a.1.status().port
        )));
        let hub = b.0.sync_hub();
        wait_for(&a.1, &b.1, "the board after the update", |_, _| {
            hub.take_inbox("tasks").iter().any(|i| i.data == big)
        });
        wait_for(&a.1, &b.1, "no more warning", |sa, _| sa.not_synced == 0);
        tidy("olderhubba");
    }

    /// Only bigger than this can't sync at all, and then hubba says it too.
    #[test]
    fn a_board_nobody_can_take_is_not_kept_quiet() {
        let [a, b] = two("hugeboard", false);
        let huge = "x".repeat(crate::wire::MAX_DOC + 1);
        a.0.sync_hub().publish("tasks", huge);
        wait_for(&a.1, &b.1, "a warning", |sa, _| {
            sa.problems.iter().any(|p| p.contains("too big to send"))
        });
        sync_board(&a, &b, &board(100_000, 1));
        wait_for(&a.1, &b.1, "no more warning", |sa, _| sa.not_synced == 0);
        tidy("hugeboard");
    }

    /// Its new name went only to paired devices, so the other one kept the old name until
    /// the next connection.
    #[test]
    fn renamed_between_connecting_and_pairing() {
        let (da, db) = (temp("renamed-a"), temp("renamed-b"));
        let (ctx_a, ctx_b) = (
            PluginContext::new(da.join("data")),
            PluginContext::new(db.join("data")),
        );
        let a = Service::start(&ctx_a).unwrap();
        let b = Service::start(&ctx_b).unwrap();
        wait_for(&a, &b, "start", |sa, sb| sa.port != 0 && sb.port != 0);
        b.send(Command::ConnectTo(format!("127.0.0.1:{}", a.status().port)));
        wait_for(&a, &b, "connection", |sa, sb| {
            sa.devices.iter().any(|d| d.connected) && sb.devices.iter().any(|d| d.connected)
        });
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        a.send(Command::SetName("Desk".into()));
        b.send(Command::SetName("Laptop".into()));
        wait_for(&a, &b, "renamed", |sa, sb| {
            sa.my_name == "Desk" && sb.my_name == "Laptop"
        });
        pair(&a, &b, &a_id, &b_id);
        wait_for(&a, &b, "the new names", |sa, sb| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.name == "Laptop")
                && sb.devices.iter().any(|d| d.id == a_id && d.name == "Desk")
        });
        drop((a, b));
        for dir in [da, db] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn pair_and_send_a_file() {
        let (da, db) = (temp("a"), temp("b"));
        let (ctx_a, ctx_b) = (
            PluginContext::new(da.join("data")),
            PluginContext::new(db.join("data")),
        );
        // Both pretend to be laptops (CI runners have no battery).
        let battery = crate::battery::Battery {
            percent: 64,
            charging: true,
        };
        *crate::battery::FAKE.lock().unwrap() = Some(battery);
        // Something to sync, published before the devices even meet.
        ctx_a.sync_hub().publish("tasks", "{\"from\":\"a\"}".into());
        let a = Service::start(&ctx_a).unwrap();
        let b = Service::start(&ctx_b).unwrap();
        a.send(Command::SetName("Alpha".into()));
        b.send(Command::SetName("Beta".into()));
        b.send(Command::SetDownloadDir(
            db.join("in").to_string_lossy().into_owned(),
        ));
        wait_for(&a, &b, "start", |sa, sb| {
            sa.port != 0 && sb.port != 0 && sa.running && sb.running
        });

        let port_a = a.status().port;
        b.send(Command::ConnectTo(format!("127.0.0.1:{port_a}")));
        wait_for(&a, &b, "connection", |sa, sb| {
            sa.devices.iter().any(|d| d.connected) && sb.devices.iter().any(|d| d.connected)
        });
        let b_id = b.status().my_id;
        let a_id = a.status().my_id;
        // Each side knows which hubba version the other runs.
        let seen = a
            .status()
            .devices
            .into_iter()
            .find(|d| d.id == b_id)
            .unwrap();
        assert_eq!(seen.app, crate::wire::app_version());
        assert_eq!(seen.compat, crate::service::Compat::Same);

        pair(&a, &b, &a_id, &b_id);
        // Both learn right away what the other allows (commands, links, its screen),
        // without waiting for a reconnect. A new device may do nothing (T-145).
        wait_for(&a, &b, "allowed after pairing", |sa, sb| {
            let nothing = |d: &DeviceView| {
                d.commands_allowed == Some(false)
                    && d.links_allowed == Some(false)
                    && d.screen.is_none()
                    && d.scripts.is_empty()
            };
            sa.devices.iter().any(|d| d.id == b_id && nothing(d))
                && sb.devices.iter().any(|d| d.id == a_id && nothing(d))
        });
        assert!(sb_view(&b, &a_id, |d| !d.controls_mine
            && !d.runs_mine
            && !d.opens_mine));
        // B lets A run commands: A learns it at once. (B can't let A have what it
        // doesn't have: allowing is per device, and only for B's own computer.)
        b.send(Command::SetAccess(a_id.clone(), Access::Commands, true));
        wait_for(&a, &b, "commands allowed", |sa, sb| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.commands_allowed == Some(true))
                && sb.devices.iter().any(|d| d.id == a_id && d.runs_mine)
        });
        assert!(
            sb_view(&a, &b_id, |d| !d.runs_mine),
            "A's own access to itself is unchanged"
        );

        // ... and each other's battery.
        wait_for(&a, &b, "battery after pairing", |sa, sb| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.battery == Some(battery))
                && sb
                    .devices
                    .iter()
                    .any(|d| d.id == a_id && d.battery == Some(battery))
        });

        // Arranging screens on one device shows on the other, also when that one
        // doesn't let its mouse and keyboard be controlled (arranging is only setup).
        a.send(Command::PlaceOnDesk(b_id.clone(), -1440, 100));
        wait_for(&a, &b, "desk synced", |_, sb| {
            sb.desk.get(&b_id).and_then(|d| d.pos) == Some((-1440, 100))
        });

        // Synced data reaches the other device once paired, with the sender's name.
        let start = Instant::now();
        let got = loop {
            a.heartbeat();
            b.heartbeat();
            let inbox = ctx_b.sync_hub().take_inbox("tasks");
            if let Some(i) = inbox.into_iter().next() {
                break i;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "sync timed out");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(got.data, "{\"from\":\"a\"}");
        assert_eq!(got.from, "Alpha");

        // X7: a change is sent the moment it is published, not on the service's next
        // once-a-second tick. Three edits in a row would take about 3 s that way.
        let start = Instant::now();
        for n in 0..3 {
            let data = format!("{{\"edit\":{n}}}");
            ctx_a.sync_hub().publish("tasks", data.clone());
            loop {
                let inbox = ctx_b.sync_hub().take_inbox("tasks");
                if inbox.iter().any(|i| i.data == data) {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "edit {n} never came"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(
            start.elapsed() < Duration::from_millis(1500),
            "three edits took {:?}",
            start.elapsed()
        );

        // B offers a script of its own; A sees it as a button and runs it on B.
        let marker = db.join("ran.txt");
        let cmd = if cfg!(windows) {
            format!("echo hej > \"{}\"", marker.display())
        } else {
            format!("echo hej > '{}'", marker.display())
        };
        b.send(Command::SetScripts(vec![crate::model::Script {
            id: "s1".into(),
            name: "Touch".into(),
            command: cmd,
        }]));
        wait_for(&a, &b, "script offered", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.commands_allowed == Some(true) && d.scripts.len() == 1)
        });
        a.send(Command::RunOn(
            b_id.clone(),
            crate::commands::Run::Script("s1".into()),
        ));
        wait_for(&a, &b, "script result", |sa, _| {
            sa.notices.iter().any(|n| n.text.contains("Touch ✔"))
        });
        assert!(marker.exists());
        // Turned off on B: A is told no, and nothing runs.
        b.send(Command::SetAccess(a_id.clone(), Access::Commands, false));
        wait_for(&a, &b, "commands off", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.commands_allowed == Some(false))
        });
        std::fs::remove_file(&marker).unwrap();
        a.send(Command::RunOn(
            b_id.clone(),
            crate::commands::Run::Script("s1".into()),
        ));
        wait_for(&a, &b, "refused", |sa, _| {
            sa.notices
                .iter()
                .any(|n| n.text.contains("doesn't let this one run commands"))
        });
        assert!(!marker.exists());
        b.send(Command::SetAccess(a_id.clone(), Access::Commands, true));

        // A opens a link on B, once B allows it. Turned off on B: A is told no, and
        // nothing opens.
        b.send(Command::SetAccess(a_id.clone(), Access::Links, true));
        wait_for(&a, &b, "links offered", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.links_allowed == Some(true))
        });
        a.send(Command::OpenLink(
            b_id.clone(),
            "example.com/hej?a=1&b=2".into(),
        ));
        wait_for(&a, &b, "link opened", |sa, _| {
            sa.notices
                .iter()
                .any(|n| n.text.contains("Open example.com ✔"))
        });
        let opened = || crate::links::OPENED.lock().unwrap().clone();
        assert!(opened().contains(&"https://example.com/hej?a=1&b=2".to_string()));
        b.send(Command::SetAccess(a_id.clone(), Access::Links, false));
        wait_for(&a, &b, "links off", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.links_allowed == Some(false))
        });
        a.send(Command::OpenLink(
            b_id.clone(),
            "https://example.org".into(),
        ));
        wait_for(&a, &b, "link refused", |sa, _| {
            sa.notices
                .iter()
                .any(|n| n.text.contains("doesn't let this one open links"))
        });
        assert_eq!(a.status().failed_link.url, "https://example.org");
        assert!(!opened().iter().any(|u| u.contains("example.org")));

        // Send a 3 MB file (several chunks) from A to B.
        let src = da.join("big file.bin");
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();
        a.send(Command::SendFiles(b_id.clone(), vec![src]));
        wait_for(&a, &b, "file saved", |sa, sb| {
            sa.transfers
                .iter()
                .any(|t| matches!(t.state, TransferState::Done(_)))
                && sb
                    .transfers
                    .iter()
                    .any(|t| matches!(t.state, TransferState::Done(_)))
        });
        let got = std::fs::read(db.join("in").join("big file.bin")).unwrap();
        assert_eq!(got.len(), data.len());
        assert!(got == data, "file content differs");

        // A file that grows while it is sent (a log): B gets what was there when it was
        // offered, instead of nothing.
        let log = da.join("growing.log");
        std::fs::write(&log, &data).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = std::thread::spawn({
            let (log, stop) = (log.clone(), stop.clone());
            move || {
                let mut f = std::fs::File::options().append(true).open(log).unwrap();
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::io::Write::write_all(&mut f, &[b'x'; 1000]).unwrap();
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        });
        a.send(Command::SendFiles(b_id.clone(), vec![log]));
        wait_for(&a, &b, "growing file saved", |sa, _| {
            sa.transfers
                .iter()
                .any(|t| t.name == "growing.log" && matches!(t.state, TransferState::Done(_)))
        });
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().unwrap();
        let got = std::fs::read(db.join("in").join("growing.log")).unwrap();
        assert!(got.starts_with(&data));

        // A broken transfer continues where it stopped: B already has the first 1 MB.
        let src2 = da.join("resume.bin");
        std::fs::write(&src2, &data).unwrap();
        let part = crate::model::part_path(&db.join("in"), &a_id, "resume.bin", data.len() as u64);
        std::fs::write(&part, &data[..1_000_000]).unwrap();
        a.send(Command::SendFiles(b_id.clone(), vec![src2]));
        wait_for(&a, &b, "resumed file saved", |_, sb| {
            sb.transfers
                .iter()
                .any(|t| t.name == "resume.bin" && matches!(t.state, TransferState::Done(_)))
        });
        let got = std::fs::read(db.join("in").join("resume.bin")).unwrap();
        assert!(got == data, "resumed file content differs");
        assert!(!part.exists(), "partial file should be gone");

        // A browses B's files and takes one. Off until B allows A.
        let share = db.join("Shared stuff");
        std::fs::create_dir_all(share.join("Sub")).unwrap();
        std::fs::write(share.join("hello.txt"), "hej från B").unwrap();
        std::fs::write(share.join(".secret"), "no").unwrap();
        *crate::browse::TEST_ROOTS.lock().unwrap() =
            Some(vec![share.to_string_lossy().into_owned()]);
        a.send(Command::SetDownloadDir(
            da.join("in").to_string_lossy().into_owned(),
        ));
        wait_for(&a, &b, "browsing off by default", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.files_browsable == Some(false))
        });
        let mut results: hubba_core::JsonStore<crate::model::BrowseResults> =
            ctx_a.store(crate::ID, "browse.json").without_history();
        let mut browse = |path: &str, request: u64| {
            a.send(Command::Browse {
                device: b_id.clone(),
                path: path.into(),
                request: Some(request),
            });
            let start = Instant::now();
            loop {
                a.heartbeat();
                b.heartbeat();
                results.reload_if_changed();
                if let Some(r) = results.get().results.iter().find(|r| r.request == request) {
                    break r.clone();
                }
                assert!(start.elapsed() < Duration::from_secs(20), "no listing");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert!(browse("", 1).error.contains("doesn't let"));
        b.send(Command::SetBrowseFiles(a_id.clone(), true));
        wait_for(&a, &b, "browsing allowed", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.files_browsable == Some(true))
        });
        let root = browse("", 2);
        assert_eq!(root.error, "");
        let names = |r: &crate::model::BrowseResult| {
            r.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(&root), ["Shared stuff"]);
        let inside = browse("Shared stuff", 3);
        assert_eq!(names(&inside), ["Sub", "hello.txt"]);
        assert!(inside.entries[0].dir && inside.entries[1].size > 0);
        assert!(!browse("Shared stuff/../data", 4).error.is_empty());
        a.send(Command::Fetch(
            b_id.clone(),
            "Shared stuff/hello.txt".into(),
        ));
        let fetched = da.join("in").join("hello.txt");
        wait_for(&a, &b, "fetched file", |_, _| fetched.exists());
        assert_eq!(std::fs::read_to_string(&fetched).unwrap(), "hej från B");
        a.send(Command::Fetch(b_id.clone(), "Shared stuff/.secret".into()));
        wait_for(&a, &b, "hidden file refused", |sa, _| {
            sa.notices
                .iter()
                .any(|n| n.text.contains("Get .secret failed"))
        });
        assert!(!da.join("in").join("secret").exists());
        // Adding files: off until B allows it, then copies land in the folder, and a
        // file with the same name is never overwritten.
        let up = da.join("up.txt");
        std::fs::write(&up, "first").unwrap();
        a.send(Command::SendFilesTo(
            b_id.clone(),
            vec![up.clone()],
            "Shared stuff/Sub".into(),
        ));
        wait_for(&a, &b, "adding refused", |sa, _| {
            sa.notices
                .iter()
                .any(|n| n.text.contains("doesn't let this computer add files"))
        });
        b.send(Command::SetAddFiles(a_id.clone(), true));
        wait_for(&a, &b, "adding allowed", |sa, _| {
            sa.devices.iter().any(|d| d.id == b_id && d.files_addable)
        });
        // The Files page shows Sub; it shows the new file once it's there.
        a.send(Command::Browse {
            device: b_id.clone(),
            path: "Shared stuff/Sub".into(),
            request: None,
        });
        a.send(Command::SendFilesTo(
            b_id.clone(),
            vec![up.clone()],
            "Shared stuff/Sub".into(),
        ));
        let landed = share.join("Sub").join("up.txt");
        wait_for(&a, &b, "file added", |_, _| landed.exists());
        std::fs::write(&up, "second").unwrap();
        a.send(Command::SendFilesTo(
            b_id.clone(),
            vec![up.clone()],
            "Shared stuff/Sub".into(),
        ));
        let second = share.join("Sub").join("up (2).txt");
        wait_for(&a, &b, "second copy added", |_, _| second.exists());
        assert_eq!(std::fs::read_to_string(&landed).unwrap(), "first");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "second");
        wait_for(&a, &b, "listing shows the new files", |sa, _| {
            sa.listings.get(&b_id).is_some_and(|l| {
                !l.loading
                    && l.path == "Shared stuff/Sub"
                    && l.entries.iter().any(|e| e.name == "up (2).txt")
            })
        });
        // Nothing gets out of the shared roots, even for a device that may add files.
        a.send(Command::SendFilesTo(
            b_id.clone(),
            vec![up.clone()],
            "Shared stuff/../data".into(),
        ));
        wait_for(&a, &b, "escape refused", |sa, _| {
            sa.transfers
                .iter()
                .any(|t| !t.key.incoming && matches!(&t.state, TransferState::Failed(_)))
        });
        assert!(!db.join("data").join("up.txt").exists());
        // Turning browsing off turns adding off too.
        b.send(Command::SetBrowseFiles(a_id.clone(), false));
        wait_for(&a, &b, "adding off with browsing", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && !d.files_addable && d.files_browsable == Some(false))
        });
        b.send(Command::SetBrowseFiles(a_id.clone(), true));
        wait_for(&a, &b, "browsing on again", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.files_browsable == Some(true))
        });
        assert!(!b
            .status()
            .devices
            .iter()
            .any(|d| d.id == a_id && d.adds_mine));
        // A path as typed on B is found there, and shown as B writes it.
        let typed = browse(&share.join("Sub").to_string_lossy(), 6);
        assert_eq!(
            (typed.error.as_str(), typed.path.as_str()),
            ("", "Shared stuff/Sub")
        );
        let real_sub = std::fs::canonicalize(share.join("Sub")).unwrap();
        let real_sub = real_sub.to_string_lossy();
        assert_eq!(typed.location, real_sub.trim_start_matches(r"\\?\"));
        // This computer's side of the Files page, and a file taken into a folder there:
        // it shows up in that folder.
        a.send(Command::BrowseHere(
            share.join("Sub").to_string_lossy().into_owned(),
        ));
        wait_for(&a, &b, "this computer's folder", |sa, _| {
            !sa.here.loading && sa.here.path == "Shared stuff/Sub"
        });
        a.send(Command::FetchInto(
            b_id.clone(),
            "Shared stuff/hello.txt".into(),
            "Shared stuff/Sub".into(),
        ));
        wait_for(&a, &b, "taken into a folder", |sa, _| {
            sa.here.entries.iter().any(|e| e.name == "hello.txt")
        });
        assert_eq!(
            std::fs::read_to_string(share.join("Sub").join("hello.txt")).unwrap(),
            "hej från B"
        );

        // Turned off again on B: A is told so, and B answers nothing.
        b.send(Command::SetBrowseFiles(a_id.clone(), false));
        wait_for(&a, &b, "browsing off", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.files_browsable == Some(false))
        });
        assert!(!browse("Shared stuff", 5).error.is_empty());
        drop(browse);

        // What an agent asked for long ago, before hubba crashed, isn't done now.
        let mut outbox: hubba_core::JsonStore<crate::model::Outbox> =
            ctx_a.store(crate::ID, "outbox.json").without_history();
        let an_hour_ago = std::time::SystemTime::now() - Duration::from_hours(1);
        let mut old = crate::model::Outbox::default();
        old.actions.push(crate::model::Action::SetName {
            name: "Much too late".into(),
        });
        let file = da.join("data/plugins/devices/outbox.json.old");
        std::fs::write(&file, hubba_core::serde_json::to_vec(&old).unwrap()).unwrap();
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(an_hour_ago).unwrap();
        drop(f);
        std::fs::rename(&file, file.with_extension("")).unwrap();
        wait_for(&a, &b, "old requests thrown away", |sa, _| {
            sa.notices
                .iter()
                .any(|n| n.text.contains("1 old request from an AI"))
        });
        outbox.reload_if_changed();
        assert!(outbox.get().actions.is_empty());
        assert_ne!(a.status().my_name, "Much too late");

        // Agents talk to the service through outbox.json and read status.json.
        outbox.update(|o| {
            o.actions.push(crate::model::Action::SetName {
                name: "Gamma".into(),
            });
        });
        wait_for(&a, &b, "agent renamed A", |sa, _| sa.my_name == "Gamma");
        let mut snap: hubba_core::JsonStore<crate::model::Snapshot> =
            ctx_a.store(crate::ID, "status.json").without_history();
        let start = Instant::now();
        while snap.get().my_name != "Gamma" {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "status.json not updated"
            );
            std::thread::sleep(Duration::from_millis(50));
            snap.reload_if_changed();
        }
        let s = snap.get();
        assert!(s.devices.iter().any(|d| d.id == b_id && d.paired));
        assert!(s
            .transfers
            .iter()
            .any(|t| t.name == "big file.bin" && t.state == "done" && !t.incoming));

        // Unpair from B: A forgets B too.
        b.send(Command::Unpair(a_id.clone()));
        wait_for(&a, &b, "unpaired", |sa, _| {
            !sa.devices.iter().any(|d| d.id == b_id && d.paired)
        });
        drop(a);
        drop(b);
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }

    /// The file with who this computer is can't be read for a moment (a virus scanner or a
    /// backup holds it): it became someone else, and all pairings were lost.
    #[test]
    fn never_a_new_identity_because_the_old_one_cant_be_read() {
        let dir = temp("identity");
        let ctx = PluginContext::new(dir.join("data"));
        // The status is filled in by the service's own thread, a moment after the start.
        let my_id = || {
            let service = Service::start(&ctx).unwrap();
            let start = Instant::now();
            loop {
                let id = service.status().my_id;
                if !id.is_empty() {
                    return id;
                }
                assert!(start.elapsed() < Duration::from_secs(20), "no status");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let first = my_id();
        let file = ctx.plugin_dir(crate::ID).join("identity.json");
        let away = dir.join("away");
        std::fs::rename(&file, &away).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(Service::start(&ctx).is_err());
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&away, &file).unwrap();
        assert_eq!(my_id(), first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T-175: a device that was off when it was unpaired hears it when it's back, and
    /// stops connecting.
    #[test]
    fn unpaired_while_it_was_off() {
        let (da, db) = (temp("off-a"), temp("off-b"));
        let ctx_b = PluginContext::new(db.join("data"));
        let a = Service::start(&PluginContext::new(da.join("data"))).unwrap();
        let b = Service::start(&ctx_b).unwrap();
        wait_for(&a, &b, "start", |sa, sb| sa.port != 0 && sb.port != 0);
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        let at = format!("127.0.0.1:{}", a.status().port);
        b.send(Command::ConnectTo(at.clone()));
        wait_for(&a, &b, "connection", |_, _| {
            sb_view(&a, &b_id, |d| d.connected) && sb_view(&b, &a_id, |d| d.connected)
        });
        pair(&a, &b, &a_id, &b_id);

        // Connected for a while: it was last seen when it went, not when it came (T-258).
        std::thread::sleep(Duration::from_millis(2100));
        let gone = hubba_core::time::now_unix();
        drop(b);
        let start = Instant::now();
        while sb_view(&a, &b_id, |d| d.connected) {
            assert!(start.elapsed() < Duration::from_secs(10), "B is gone");
            a.heartbeat();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(sb_view(&a, &b_id, |d| d.last_seen >= gone));
        a.send(Command::Unpair(b_id.clone()));
        wait_for(&a, &a, "unpaired on A", |_, _| {
            !sb_view(&a, &b_id, |d| d.paired)
        });

        let saved = || {
            let s = ctx_b.store::<crate::model::Settings>(crate::ID, "devices.json");
            s.get().paired.len()
        };
        assert_eq!(saved(), 1, "B missed it");
        let b = Service::start(&ctx_b).unwrap();
        b.send(Command::ConnectTo(at));
        wait_for(&a, &b, "unpaired on B", |_, _| saved() == 0);
        assert_eq!(b.status().my_id, b_id, "the same device");
        drop((a, b));
        for d in [da, db] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// Unpaired while still connected: nothing it said about itself is kept, also not when
    /// it's paired again and hasn't said anything yet.
    #[test]
    fn unpairing_forgets_what_a_device_allowed() {
        let (da, db) = (temp("forget-a"), temp("forget-b"));
        let (a, b, a_id, b_id) = linked(&da, &db);
        pair(&a, &b, &a_id, &b_id);
        b.send(Command::SetScripts(vec![crate::model::Script {
            id: "1".into(),
            name: "Backup".into(),
            command: "true".into(),
        }]));
        for what in [Access::Commands, Access::Links] {
            b.send(Command::SetAccess(a_id.clone(), what, true));
        }
        b.send(Command::SetBrowseFiles(a_id.clone(), true));
        b.send(Command::SetAddFiles(a_id.clone(), true));
        let allows = |d: &DeviceView| {
            d.commands_allowed == Some(true)
                && d.links_allowed == Some(true)
                && d.files_browsable == Some(true)
                && d.files_addable
                && d.scripts.len() == 1
        };
        wait_for(&a, &b, "A may do things on B", |_, _| {
            sb_view(&a, &b_id, allows)
        });

        a.send(Command::Unpair(b_id.clone()));
        wait_for(&a, &b, "unpaired", |_, _| !sb_view(&a, &b_id, |d| d.paired));
        assert!(sb_view(&a, &b_id, |d| {
            d.connected
                && d.commands_allowed.is_none()
                && d.links_allowed.is_none()
                && d.files_browsable.is_none()
                && !d.files_addable
                && d.scripts.is_empty()
                && d.sends_input.is_none()
                && d.screen.is_none()
                && d.battery.is_none()
        }));
        wait_for(&a, &b, "B heard it", |_, _| {
            !sb_view(&b, &a_id, |d| d.paired)
                && sb_view(&b, &a_id, |d| d.commands_allowed.is_none())
        });

        // Paired again on the same connection: it says what it allows now (nothing yet).
        pair(&a, &b, &a_id, &b_id);
        wait_for(&a, &b, "told again", |_, _| {
            sb_view(&a, &b_id, |d| {
                d.commands_allowed == Some(false) && d.files_browsable == Some(false)
            })
        });
        drop((a, b));
        for d in [da, db] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// A file on its way stops when the device is unpaired.
    #[test]
    fn unpairing_stops_a_file_on_its_way() {
        for sender_unpairs in [true, false] {
            let (da, db) = (temp("stop-a"), temp("stop-b"));
            let (a, b, a_id, b_id) = linked(&da, &db);
            let into = db.join("in");
            b.send(Command::SetDownloadDir(into.to_string_lossy().into_owned()));
            pair(&a, &b, &a_id, &b_id);
            let big = da.join("big.bin");
            let file = std::fs::File::create(&big).unwrap();
            file.set_len(3_000_000_000).unwrap();
            a.send(Command::SendFiles(b_id.clone(), vec![big]));
            let state = |s: &Status| s.transfers.first().map(|t| t.state.clone());
            wait_for(&a, &b, "on its way", |sa, sb| {
                state(sa) == Some(TransferState::Running)
                    && state(sb) == Some(TransferState::Running)
            });
            if sender_unpairs {
                a.send(Command::Unpair(b_id.clone()));
            } else {
                b.send(Command::Unpair(a_id.clone()));
            }
            let stopped = |s: &Status| matches!(state(s), Some(TransferState::Failed(_)));
            wait_for(&a, &b, "stopped", |sa, sb| stopped(sa) && stopped(sb));
            // And it stays so, also when news from before the unpairing comes in late.
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(400) {
                let (sa, sb) = (a.status(), b.status());
                assert!(
                    stopped(&sa) && stopped(&sb),
                    "{:?} {:?}",
                    state(&sa),
                    state(&sb)
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            // The part that came is gone too.
            wait_for(&a, &b, "nothing left", |_, _| {
                std::fs::read_dir(&into).map_or(0, Iterator::count) == 0
            });
            drop((a, b));
            for d in [da, db] {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    /// A file sent to a computer that is off: hubba is closed and opened before it's back.
    #[test]
    fn files_wait_for_a_device_also_when_hubba_is_closed() {
        let (da, db) = (temp("wait-a"), temp("wait-b"));
        let (ctx_a, ctx_b) = (
            PluginContext::new(da.join("data")),
            PluginContext::new(db.join("data")),
        );
        let a = Service::start(&ctx_a).unwrap();
        let b = Service::start(&ctx_b).unwrap();
        b.send(Command::SetDownloadDir(
            db.join("in").to_string_lossy().into_owned(),
        ));
        wait_for(&a, &b, "start", |sa, sb| sa.port != 0 && sb.port != 0);
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        b.send(Command::ConnectTo(format!("127.0.0.1:{}", a.status().port)));
        wait_for(&a, &b, "connection", |_, _| {
            sb_view(&a, &b_id, |d| d.connected) && sb_view(&b, &a_id, |d| d.connected)
        });
        pair(&a, &b, &a_id, &b_id);
        drop(b);
        wait_for(&a, &a, "B is gone", |_, _| {
            !sb_view(&a, &b_id, |d| d.connected)
        });

        let files = ["one.txt", "two.txt", "three.txt"].map(|n| da.join(n));
        for f in &files {
            std::fs::write(f, f.to_str().unwrap()).unwrap();
        }
        a.send(Command::SendFiles(b_id.clone(), files.to_vec()));
        let waiting = |s: &Status| {
            let all = s.transfers.iter();
            all.filter(|t| t.state == TransferState::Waiting && t.size > 0)
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
        };
        wait_for(&a, &a, "three wait", |s, _| waiting(s).len() == 3);
        // One is not to be sent after all.
        let two = a.status().transfers[1].key.clone();
        a.send(Command::Cancel(two));
        let saved = || {
            let s = ctx_a.store::<crate::model::Unfinished>(crate::ID, "transfers.json");
            s.get().to_send.len()
        };
        wait_for(&a, &a, "two on the disk", |_, _| saved() == 2);
        drop(a);

        let a = Service::start(&ctx_a).unwrap();
        wait_for(&a, &a, "two wait after the start", |s, _| {
            s.port != 0 && waiting(s) == ["one.txt", "three.txt"]
        });
        let b = Service::start(&ctx_b).unwrap();
        b.send(Command::ConnectTo(format!("127.0.0.1:{}", a.status().port)));
        wait_for(&a, &b, "both arrived", |_, _| saved() == 0);
        for f in [&files[0], &files[2]] {
            let got = std::fs::read(db.join("in").join(f.file_name().unwrap())).unwrap();
            assert_eq!(got, std::fs::read(f).unwrap());
        }
        assert!(!db.join("in/two.txt").exists());
        let there = ctx_b.store::<crate::model::Unfinished>(crate::ID, "transfers.json");
        assert_eq!(
            there.get().received_in,
            [db.join("in").to_string_lossy().into_owned()]
        );
        drop((a, b));
        for d in [da, db] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// Both people click Pair at the same moment: one pairing, one code.
    #[test]
    fn both_click_pair_at_once() {
        let (da, db) = (temp("click-a"), temp("click-b"));
        let a = Service::start(&PluginContext::new(da.join("data"))).unwrap();
        let b = Service::start(&PluginContext::new(db.join("data"))).unwrap();
        wait_for(&a, &b, "start", |sa, sb| sa.port != 0 && sb.port != 0);
        b.send(Command::ConnectTo(format!("127.0.0.1:{}", a.status().port)));
        wait_for(&a, &b, "connection", |sa, sb| {
            sa.devices.iter().any(|d| d.connected) && sb.devices.iter().any(|d| d.connected)
        });
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        a.send(Command::Pair(b_id.clone()));
        b.send(Command::Pair(a_id.clone()));
        wait_for(&a, &b, "codes", |_, _| {
            code_on(&a, &b_id).is_some_and(|c| !c.0.is_empty())
                && code_on(&b, &a_id).is_some_and(|c| !c.0.is_empty())
        });
        assert_eq!(code_on(&a, &b_id).unwrap().0, code_on(&b, &a_id).unwrap().0);
        a.send(Command::AcceptPair(b_id.clone()));
        b.send(Command::AcceptPair(a_id.clone()));
        wait_for(&a, &b, "paired", |_, _| {
            sb_view(&a, &b_id, |d| d.paired) && sb_view(&b, &a_id, |d| d.paired)
        });
        drop((a, b));
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }

    /// Two devices on this computer, connected but not paired: (a, b, their ids).
    pub(crate) fn linked(da: &Path, db: &Path) -> (Service, Service, String, String) {
        let ctx_a = PluginContext::new(da.join("data"));
        // Bigger than a stranger may send: it goes out right behind the last yes.
        ctx_a.sync_hub().publish("tasks", "x".repeat(300_000));
        let a = Service::start(&ctx_a).unwrap();
        let b = Service::start(&PluginContext::new(db.join("data"))).unwrap();
        wait_for(&a, &b, "start", |sa, sb| sa.port != 0 && sb.port != 0);
        b.send(Command::ConnectTo(format!("127.0.0.1:{}", a.status().port)));
        wait_for(&a, &b, "connection", |sa, sb| {
            sa.devices.iter().any(|d| d.connected) && sb.devices.iter().any(|d| d.connected)
        });
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        (a, b, a_id, b_id)
    }

    /// T-149: after a no a device can't ask again for a while, until the person who
    /// said no wants to pair after all.
    #[test]
    fn a_no_to_pairing_lasts() {
        let (da, db) = (temp("no-a"), temp("no-b"));
        let (a, b, a_id, b_id) = linked(&da, &db);
        let asked = |x: &Service, id: &str| code_on(x, id).is_some_and(|c| c.1);
        b.send(Command::Pair(a_id.clone()));
        wait_for(&a, &b, "the question on A", |_, _| asked(&a, &b_id));
        a.send(Command::RejectPair(b_id.clone()));
        wait_for(&a, &b, "the no", |_, sb| {
            sb.notices.iter().any(|n| n.text.contains("did not accept"))
        });
        b.send(Command::Pair(a_id.clone()));
        wait_for(&a, &b, "told to wait", |_, sb| {
            sb.notices.iter().any(|n| n.text.contains("isn't taking"))
        });
        assert!(!asked(&a, &b_id), "A isn't bothered again");
        pair(&a, &b, &a_id, &b_id);
        drop((a, b));
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }

    /// T-152: on a network the person hasn't said is theirs, nothing gets through.
    /// Yes connects by itself, and no ends it at once.
    #[test]
    fn only_on_networks_the_person_trusts() {
        let (da, db) = (temp("net-a"), temp("net-b"));
        let (a, b, a_id, b_id) = linked(&da, &db);
        pair(&a, &b, &a_id, &b_id);
        let net = |id: &str| crate::net::Network {
            id: id.into(),
            name: "Cafe".into(),
            kind: None,
            router: Some("127.0.0.2".parse().unwrap()),
            ip: "127.0.0.1".parse().unwrap(),
            mask: "255.0.0.0".parse().unwrap(),
        };
        let place = |s: &Status| s.whereabouts().map(|(w, n)| (w, n.label.clone()));
        let up = |s: &Status| s.devices.iter().any(|d| d.paired && d.connected);
        let port = a.status().port;
        assert_eq!(place(&a.status()), None);
        a.inject(Event::Networks(vec![net("router 1")]));
        wait_for(&a, &b, "A hides", |sa, sb| !up(sa) && !up(sb));
        assert_eq!(
            place(&a.status()),
            Some((crate::service::Whereabouts::New, "Cafe".into()))
        );
        // B keeps trying; nobody answers there.
        b.send(Command::ConnectTo(format!("127.0.0.1:{port}")));
        std::thread::sleep(Duration::from_millis(800));
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
        assert!(!up(&a.status()) && !up(&b.status()));

        a.send(Command::TrustNetwork("router 1".into(), true));
        wait_for(&a, &b, "yes connects again", |sa, sb| up(sa) && up(sb));
        assert_eq!(
            place(&a.status()).unwrap().0,
            crate::service::Whereabouts::Trusted
        );
        // The same name and addresses behind another router is another network.
        a.inject(Event::Networks(vec![net("router 2")]));
        wait_for(&a, &b, "A hides again", |sa, sb| !up(sa) && !up(sb));
        a.inject(Event::Networks(vec![net("router 1")]));
        wait_for(&a, &b, "home again", |sa, sb| up(sa) && up(sb));
        a.send(Command::TrustNetwork("router 1".into(), false));
        wait_for(&a, &b, "no ends it", |sa, sb| !up(sa) && !up(sb));
        let st = a.status();
        assert_eq!(
            place(&st).unwrap().0,
            crate::service::Whereabouts::NotTrusted
        );
        assert_eq!(st.networks.len(), 2, "router 2 is remembered: {st:?}");
        drop((a, b));
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }

    /// T-151: "here I am" messages aren't signed, so a false one can't change what is
    /// saved about a paired device, or keep it from being reached.
    #[test]
    fn a_false_here_i_am_changes_nothing() {
        let (da, db) = (temp("fake-a"), temp("fake-b"));
        let (a, b, a_id, b_id) = linked(&da, &db);
        pair(&a, &b, &a_id, &b_id);
        b.send(Command::SetName("Laptop".into()));
        // The new name comes over the link itself, not from the open message.
        wait_for(&a, &b, "the new name", |_, _| {
            sb_view(&a, &b_id, |d| d.name == "Laptop")
        });
        let saved = |text: &str| {
            let ctx = PluginContext::new(da.join("data"));
            let file = ctx.plugin_dir(crate::ID).join("devices.json");
            std::fs::read_to_string(file).is_ok_and(|s| s.contains(text))
        };
        let real = format!("127.0.0.1:{}", b.status().port);
        wait_for(
            &a,
            &b,
            "the address B said it takes connections at",
            |_, _| saved(&real) && saved("Laptop"),
        );

        // Someone claims to be B at a port nobody answers on, and cuts the connection.
        let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = nobody.local_addr().unwrap().port();
        drop(nobody);
        let lie = || {
            a.inject(Event::Seen(
                crate::wire::Announce {
                    hubba: 1,
                    id: b_id.clone(),
                    name: "Gotcha".into(),
                    port,
                },
                std::net::Ipv4Addr::LOCALHOST.into(),
            ));
        };
        lie();
        let lost = vec![std::net::Ipv4Addr::LOCALHOST];
        a.inject(Event::NetworkChanged { lost });
        wait_for(&a, &b, "A and B find each other again", |_, _| {
            lie();
            sb_view(&a, &b_id, |d| d.connected) && sb_view(&b, &a_id, |d| d.connected)
        });
        assert!(sb_view(&a, &b_id, |d| d.name == "Laptop"));
        assert!(saved(&real) && !saved("Gotcha"));
        drop((a, b));
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }

    /// T-150: strangers can hold only a few connections open, and only for a moment if
    /// they don't get on with it.
    #[test]
    fn strangers_cant_pile_up_connections() {
        use std::io::{Read, Write};
        let d = temp("flood");
        let a = Service::start(&PluginContext::new(d.join("data"))).unwrap();
        wait_for(&a, &a, "start", |s, _| s.port != 0);
        let port = a.status().port;
        // `true` once A has hung up.
        let gone = |s: &mut std::net::TcpStream| {
            // macOS refuses to change a connection the other side has closed (EINVAL).
            if s.set_read_timeout(Some(Duration::from_millis(300)))
                .is_err()
            {
                return true;
            }
            match s.read(&mut [0u8; 64]) {
                Ok(n) => n == 0,
                Err(e) => !matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ),
            }
        };
        let mut open = Vec::new();
        for _ in 0..7 {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            std::thread::sleep(Duration::from_millis(400));
            if !gone(&mut s) {
                open.push(s);
            }
        }
        assert!(open.len() <= 4, "{} connections held open", open.len());
        assert!(!open.is_empty());
        // Sending one byte now and then doesn't keep it open: the whole handshake has
        // ten seconds. (The start of a TLS record that never gets complete.)
        let start = Instant::now();
        let mut sent = [0x16u8, 0x03, 0x01, 0x10, 0x00]
            .into_iter()
            .chain(std::iter::repeat(0));
        while !open.is_empty() {
            a.heartbeat();
            assert!(start.elapsed() < Duration::from_secs(20), "still open");
            let byte = [sent.next().unwrap()];
            open.retain_mut(|s| s.write_all(&byte).is_ok() && !gone(s));
        }
        drop(a);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// T-148: a lost device is forgotten on every paired device, and can only come
    /// back by pairing again with the code.
    #[test]
    fn forget_a_lost_device_everywhere() {
        let dirs = [temp("lost-a"), temp("lost-b"), temp("lost-l")];
        let ctx: Vec<_> = dirs
            .iter()
            .map(|d| PluginContext::new(d.join("data")))
            .collect();
        let a = Service::start(&ctx[0]).unwrap();
        let b = Service::start(&ctx[1]).unwrap();
        let l = Service::start(&ctx[2]).unwrap();
        wait_for(&a, &b, "start", |sa, sb| {
            l.heartbeat();
            sa.port != 0 && sb.port != 0 && l.status().port != 0
        });
        let (a_id, b_id, l_id) = (a.status().my_id, b.status().my_id, l.status().my_id);
        let at = |s: &Service| format!("127.0.0.1:{}", s.status().port);
        let linked = |x: &Service, id: &str| {
            l.heartbeat();
            sb_view(x, id, |d| d.connected)
        };
        // One at a time: a computer takes one new connection per address at a time.
        for (from, to, id, to_id) in [
            (&b, &a, &b_id, &a_id),
            (&l, &a, &l_id, &a_id),
            (&l, &b, &l_id, &b_id),
        ] {
            from.send(Command::ConnectTo(at(to)));
            wait_for(&a, &b, "connection", |_, _| {
                linked(to, id) && linked(from, to_id)
            });
            std::thread::sleep(Duration::from_millis(400));
        }
        pair(&a, &b, &a_id, &b_id);
        pair(&a, &l, &a_id, &l_id);
        pair(&b, &l, &b_id, &l_id);
        // Pairings are dated in whole seconds, and a tie counts as paired before.
        std::thread::sleep(Duration::from_millis(1100));

        // The laptop is stolen: forget it on A.
        a.send(Command::ForgetLost(l_id.clone()));
        wait_for(&a, &b, "forgotten on A and B", |_, _| {
            !sb_view(&a, &l_id, |d| d.paired)
                && !sb_view(&b, &l_id, |d| d.paired)
                && sb_view(&b, &a_id, |d| d.paired)
        });
        let saved = ctx[1].plugin_dir(crate::ID).join("devices.json");
        let text = std::fs::read_to_string(saved).unwrap();
        assert!(text.contains(&l_id), "B remembers it is lost");
        // It asks B to pair again: B warns that it was lost. (B cut its connection;
        // connect by address, since discovery may offer another address on CI.)
        std::thread::sleep(Duration::from_millis(400));
        if !linked(&b, &l_id) {
            l.send(Command::ConnectTo(at(&b)));
            wait_for(&a, &b, "L reconnects to B", |_, _| linked(&b, &l_id));
        }
        l.send(Command::Pair(b_id.clone()));
        wait_for(&a, &b, "warning on B", |_, sb| {
            sb.devices.iter().any(|d| {
                d.id == l_id
                    && d.forgotten_at.is_some()
                    && matches!(d.pairing, Pairing::Incoming { .. })
            })
        });
        b.send(Command::RejectPair(l_id.clone()));

        // Found again: pairing on A with the code lets it back in there, and B's old
        // list doesn't throw it out again.
        std::thread::sleep(Duration::from_millis(1100));
        if !linked(&a, &l_id) {
            std::thread::sleep(Duration::from_millis(400));
            l.send(Command::ConnectTo(at(&a)));
            wait_for(&a, &b, "reconnect", |_, _| linked(&a, &l_id));
        }
        pair(&a, &l, &a_id, &l_id);
        b.send(Command::ConnectTo(at(&a)));
        std::thread::sleep(Duration::from_millis(500));
        wait_for(&a, &b, "A and B linked", |_, _| linked(&a, &b_id));
        std::thread::sleep(Duration::from_millis(500));
        a.heartbeat();
        assert!(sb_view(&a, &l_id, |d| d.paired && d.forgotten_at.is_none()));
        assert!(!sb_view(&b, &l_id, |d| d.paired));
        drop((a, b, l));
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// Threads, open files and memory of this process (Linux).
    #[cfg(target_os = "linux")]
    fn usage() -> (u64, usize, u64) {
        let st = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let field = |k: &str| -> u64 {
            st.lines()
                .find_map(|l| l.strip_prefix(k))
                .and_then(|v| v.split_whitespace().next()?.parse().ok())
                .unwrap_or(0)
        };
        let fds = std::fs::read_dir("/proc/self/fd").map_or(0, std::iter::Iterator::count);
        (field("Threads:"), fds, field("VmRSS:") / 1024)
    }

    /// T-74: hubba runs for days. Two paired devices drop and remake their connection
    /// hundreds of times (wifi blips, sleep) while the board syncs and clipboards travel;
    /// threads, open sockets and memory must stay flat.
    ///
    /// Slow, so not part of `cargo test`:
    /// `cargo test --release -p hubba-devices soak -- --ignored --nocapture`
    /// (`HUBBA_SOAK_ROUNDS` sets the number of reconnects, default 300).
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "slow soak test, run on purpose (see above)"]
    fn soak_reconnects_stay_flat() {
        let rounds: usize = std::env::var("HUBBA_SOAK_ROUNDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(300);
        let (da, db) = (temp("soak-a"), temp("soak-b"));
        let (ctx_a, ctx_b) = (
            PluginContext::new(da.join("data")),
            PluginContext::new(db.join("data")),
        );
        let a = Service::start(&ctx_a).unwrap();
        let b = Service::start(&ctx_b).unwrap();
        wait_for(&a, &b, "start", |sa, sb| {
            sa.port != 0 && sb.port != 0 && sa.running && sb.running
        });
        let addr_a = format!("127.0.0.1:{}", a.status().port);
        b.send(Command::ConnectTo(addr_a.clone()));
        wait_for(&a, &b, "connection", |sa, sb| {
            sa.devices.iter().any(|d| d.connected) && sb.devices.iter().any(|d| d.connected)
        });
        let (a_id, b_id) = (a.status().my_id, b.status().my_id);
        pair(&a, &b, &a_id, &b_id);

        // A picture B already has: B never takes it from its inbox, but A offers it on
        // every new connection.
        ctx_a
            .sync_hub()
            .publish("tasks.image.00000000000000aa", "p".repeat(256 * 1024));
        let pad = "x".repeat(150 * 1024); // about the size of a real board
        let mut base = None;
        let mut last = (0, 0, 0);
        for round in 0..rounds {
            let board = format!("{{\"round\":{round},\"pad\":\"{pad}\"}}");
            ctx_a.sync_hub().publish("tasks", board.clone());
            a.send(Command::SendText(b_id.clone(), format!("clip {round}")));
            // A new connection replaces the old one (on both sides).
            b.send(Command::ConnectTo(addr_a.clone()));
            let start = Instant::now();
            'got: loop {
                a.heartbeat();
                b.heartbeat();
                for inc in ctx_b.sync_hub().take_inbox("tasks") {
                    if inc.data == board {
                        break 'got;
                    }
                }
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "round {round}: board not synced"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            // The listener ignores a second connection from one address within 300 ms.
            std::thread::sleep(Duration::from_millis(320));
            if round == 20 {
                base = Some(usage());
            }
            if round % 50 == 0 || round + 1 == rounds {
                last = usage();
                eprintln!(
                    "round {round}: {} threads, {} open files, {} MB",
                    last.0, last.1, last.2
                );
            }
        }
        let (threads, fds, mb) = base.expect("at least 21 rounds");
        assert!(
            last.0 <= threads + 6,
            "threads grew: {threads} -> {}",
            last.0
        );
        assert!(last.1 <= fds + 10, "open files grew: {fds} -> {}", last.1);
        // Before T-74 every new connection left a copy of the picture behind: +13 MB
        // per 50 rounds.
        assert!(last.2 <= mb + 12, "memory grew: {mb} MB -> {} MB", last.2);
        drop(a);
        drop(b);
        let _ = std::fs::remove_dir_all(&da);
        let _ = std::fs::remove_dir_all(&db);
    }
}
