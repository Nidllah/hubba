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

mod commands;
mod crypto;
mod link;
mod model;
mod service;
mod ui;
mod wire;

use std::time::Instant;

use hubba_core::plugin::args;
use hubba_core::serde_json::{json, Value};
use hubba_core::{egui, JsonStore, Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};

use model::{Outbox, OutboxItem, Settings, Snapshot};
use service::Service;

pub const ID: &str = "devices";

pub struct DevicesPlugin {
    ctx: PluginContext,
    service: Option<Service>,
    start_error: Option<(String, Instant)>,
    settings: JsonStore<Settings>,
    snapshot: JsonStore<Snapshot>,
    outbox: JsonStore<Outbox>,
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

    fn queue(&mut self, item: OutboxItem) {
        self.outbox.update(|o| o.requests.push(item));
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

    fn badge(&self) -> Option<String> {
        let st = self.service.as_ref()?.status();
        let n = st
            .devices
            .iter()
            .filter(|d| d.paired && d.connected)
            .count();
        let asks = st
            .devices
            .iter()
            .any(|d| matches!(d.pairing, service::Pairing::Incoming { .. }));
        if asks {
            Some("!".into())
        } else {
            (n > 0).then(|| format!("● {n}"))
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
            })
            .collect()
    }

    fn open_item(&mut self, item_id: &str) {
        self.ui.highlight = Some(item_id.to_owned());
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::new(
                "list_devices",
                "List paired devices (the user's other computers) and whether each is connected right now.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "send_file",
                "Send a file from this computer to a paired device over wifi. The device must be connected; the transfer is done by the open hubba window.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "path": {"type": "string", "description": "Absolute path of the file to send"}
                }, "required": ["device", "path"]}),
            ),
            ToolSpec::new(
                "send_text",
                "Put text on a paired device's clipboard.",
                json!({"type": "object", "properties": {
                    "device": {"type": "string", "description": "Device name (or part of it) or id"},
                    "text": {"type": "string"}
                }, "required": ["device", "text"]}),
            ),
            ToolSpec::new(
                "run_command",
                "Run a command on a paired device right away, without asking: lock, sleep, restart, shutdown, or the name of one of that device's own scripts (see list_devices). The result shows up in list_devices under recent_commands.",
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
                    "command": {"type": "string"}
                }, "required": ["name", "command"]}),
            ),
            ToolSpec::new(
                "remove_script",
                "Remove one of this computer's own commands, by name.",
                json!({"type": "object", "properties": {
                    "name": {"type": "string"}
                }, "required": ["name"]}),
            ),
            ToolSpec::new(
                "set_allow_commands",
                "Allow or forbid paired devices to run commands (lock, sleep, restart, shut down, scripts) on THIS computer.",
                json!({"type": "object", "properties": {
                    "allow": {"type": "boolean"}
                }, "required": ["allow"]}),
            ),
        ]
    }

    fn call_tool(&mut self, name: &str, a: Value) -> ToolResult {
        match name {
            "list_devices" => {
                let snap = self.snapshot.get();
                let devices: Vec<Value> = self
                    .settings
                    .get()
                    .paired
                    .iter()
                    .map(|d| {
                        let live = snap.devices.iter().find(|s| s.id == d.id);
                        let commands: Vec<String> = match live.and_then(|s| s.commands_allowed) {
                            Some(true) => commands::Action::BUILT_IN
                                .iter()
                                .map(|a| a.to_wire())
                                .chain(live.into_iter().flat_map(|s| s.scripts.iter().map(|x| x.name.clone())))
                                .collect(),
                            _ => Vec::new(),
                        };
                        json!({
                            "id": d.id,
                            "name": d.name,
                            "connected": snap.running && live.is_some_and(|s| s.connected),
                            "address": live.map(|s| s.address.clone()).unwrap_or_else(|| d.last_addr.clone()),
                            "commands": commands,
                        })
                    })
                    .collect();
                let s = self.settings.get();
                Ok(json!({
                    "window_running": snap.running,
                    "devices": devices,
                    "recent_commands": snap.command_results,
                    "this_computer": {
                        "allow_commands": s.allow_commands,
                        "scripts": s.scripts.iter().map(|x| json!({"name": x.name, "command": x.command})).collect::<Vec<_>>(),
                    },
                    "note": if snap.running { "" } else { "The hubba window is not open, so nothing can be sent right now." },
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
                self.queue(OutboxItem {
                    device_id: id.clone(),
                    file: Some(abs.to_string_lossy().into_owned()),
                    text: None,
                    command: None,
                });
                Ok(json!({"queued": true, "device_id": id, "path": abs}))
            }
            "send_text" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let text = args::required_str(&a, "text")?.to_owned();
                if text.len() > wire::MAX_CLIPBOARD {
                    return Err("text is too long (max 1 MB)".into());
                }
                self.queue(OutboxItem {
                    device_id: id.clone(),
                    file: None,
                    text: Some(text),
                    command: None,
                });
                Ok(json!({"queued": true, "device_id": id}))
            }
            "run_command" => {
                let id = self.find_device(args::required_str(&a, "device")?)?;
                let what = args::required_str(&a, "command")?;
                let action = match commands::Action::parse(what) {
                    Some(commands::Action::Script(_)) | None => {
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
                        commands::Action::Script(script.id.clone())
                    }
                    Some(a) => a,
                };
                self.queue(OutboxItem {
                    device_id: id.clone(),
                    file: None,
                    text: None,
                    command: Some(action.to_wire()),
                });
                Ok(json!({"queued": true, "device_id": id, "command": action.to_wire()}))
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
                let id = commands::new_script_id(&self.settings.get().scripts);
                self.settings.update(|s| {
                    s.scripts.push(model::Script {
                        id,
                        name: name.clone(),
                        command,
                    })
                });
                Ok(json!({"added": name}))
            }
            "remove_script" => {
                let name = args::required_str(&a, "name")?.trim().to_lowercase();
                let before = self.settings.get().scripts.len();
                self.settings
                    .update(|s| s.scripts.retain(|x| x.name.to_lowercase() != name));
                if self.settings.get().scripts.len() == before {
                    return Err(format!("no command called `{name}` on this computer"));
                }
                Ok(json!({"removed": name}))
            }
            "set_allow_commands" => {
                let allow = a
                    .get("allow")
                    .and_then(Value::as_bool)
                    .ok_or("missing boolean `allow`")?;
                self.settings.update(|s| s.allow_commands = allow);
                Ok(json!({"allow_commands": allow}))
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

#[cfg(test)]
mod end_to_end {
    //! Two devices on this computer: pair them, share the clipboard, send a file.

    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::service::{Command, Pairing, Service, Status, TransferState};
    use hubba_core::PluginContext;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hubba-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wait_for(a: &Service, b: &Service, what: &str, ok: impl Fn(&Status, &Status) -> bool) {
        let start = Instant::now();
        loop {
            a.heartbeat();
            b.heartbeat();
            if ok(&a.status(), &b.status()) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn pair_and_send_a_file() {
        let (da, db) = (temp("a"), temp("b"));
        let (ctx_a, ctx_b) = (
            PluginContext::new(da.join("data")),
            PluginContext::new(db.join("data")),
        );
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

        // A asks, B sees the same code and accepts.
        a.send(Command::Pair(b_id.clone()));
        wait_for(&a, &b, "pair request", |_, sb| {
            sb.devices
                .iter()
                .any(|d| d.id == a_id && matches!(d.pairing, Pairing::Incoming { .. }))
        });
        let code_a = a
            .status()
            .devices
            .iter()
            .find(|d| d.id == b_id)
            .map(|d| d.pairing.clone());
        let code_b = b
            .status()
            .devices
            .iter()
            .find(|d| d.id == a_id)
            .map(|d| d.pairing.clone());
        match (code_a, code_b) {
            (Some(Pairing::Outgoing { code: x }), Some(Pairing::Incoming { code: y })) => {
                assert_eq!(x, y)
            }
            other => panic!("unexpected pairing state {other:?}"),
        }
        b.send(Command::AcceptPair(a_id.clone()));
        wait_for(&a, &b, "paired", |sa, sb| {
            sa.devices.iter().any(|d| d.id == b_id && d.paired)
                && sb.devices.iter().any(|d| d.id == a_id && d.paired)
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
            crate::commands::Action::Script("s1".into()),
        ));
        wait_for(&a, &b, "script result", |sa, _| {
            sa.notices.iter().any(|(_, n)| n.contains("Touch ✔"))
        });
        assert!(marker.exists());
        // Turned off on B: A is told no, and nothing runs.
        b.send(Command::SetAllowCommands(false));
        wait_for(&a, &b, "commands off", |sa, _| {
            sa.devices
                .iter()
                .any(|d| d.id == b_id && d.commands_allowed == Some(false))
        });
        std::fs::remove_file(&marker).unwrap();
        a.send(Command::RunOn(
            b_id.clone(),
            crate::commands::Action::Script("s1".into()),
        ));
        wait_for(&a, &b, "refused", |sa, _| {
            sa.notices.iter().any(|(_, n)| n.contains("turned off"))
        });
        assert!(!marker.exists());
        b.send(Command::SetAllowCommands(true));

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

        // A broken transfer continues where it stopped: B already has the first 1 MB.
        let src2 = da.join("resume.bin");
        std::fs::write(&src2, &data).unwrap();
        let part = crate::model::part_path(&db.join("in"), &a_id, "resume.bin", data.len() as u64);
        std::fs::write(&part, &data[..1_000_000]).unwrap();
        a.send(Command::SendFiles(b_id.clone(), vec![src2]));
        wait_for(&a, &b, "resumed file saved", |_, sb| {
            sb.transfers
                .iter()
                .filter(|t| matches!(t.state, TransferState::Done(_)))
                .count()
                == 2
        });
        let got = std::fs::read(db.join("in").join("resume.bin")).unwrap();
        assert!(got == data, "resumed file content differs");
        assert!(!part.exists(), "partial file should be gone");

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
}
