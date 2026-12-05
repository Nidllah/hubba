//! The Devices page: paired devices, devices found on the network, transfers.
//! Only draws and sends commands; all decisions are in `service.rs`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hubba_core::egui::{
    self, Align, Button, Color32, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText,
    ScrollArea, Stroke, TextEdit,
};
use hubba_core::theme::{self, Palette};
use hubba_core::time::relative;

use crate::commands::{self, Run};
use crate::model::{human_size, Script};
use crate::service::{
    Command, Compat, DeviceView, Pairing, Service, Status, TransferState, TransferView,
};
use crate::wire::ScriptInfo;

#[derive(Default)]
pub struct UiState {
    /// Device picked from the global search.
    pub highlight: Option<String>,
    /// Files dropped on the window while more than one device could receive them.
    dropped: Vec<PathBuf>,
    address: String,
    renaming: Option<String>,
    confirm_unpair: Option<String>,
    /// "Open link there" field: (device id, what is typed).
    link: (String, String),
    /// "Add a command" form: name and what to run.
    new_script: (String, String),
    /// "Refresh" was clicked: show that we're looking until then.
    searching_until: Option<Instant>,
    /// This computer's addresses on the network, and when they were read.
    addresses: Option<(Instant, Vec<String>)>,
}

/// This computer's IPv4 addresses on the local network (for "Connect by address").
pub(crate) fn local_addresses() -> Vec<String> {
    let mut v: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() && !a.ip.is_link_local() => {
                Some(a.ip.to_string())
            }
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn not_running(ui: &mut egui::Ui, error: Option<&str>) {
    let p = theme::palette(ui.ctx());
    page(ui, |ui| {
        ui.label(RichText::new("Devices").size(22.0).strong());
        ui.add_space(8.0);
        match error {
            Some(e) => ui.label(RichText::new(format!("Could not start: {e}")).color(p.warning)),
            None => ui.label(RichText::new("Starting…").color(p.muted)),
        };
    });
}

fn page(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(28, 22))
            .show(ui, |ui| {
                ui.set_max_width(900.0);
                add(ui);
            });
    });
}

pub fn show(ui: &mut egui::Ui, service: &Service, st_ui: &mut UiState) {
    let p = theme::palette(ui.ctx());
    let st = service.status();
    let send = |c: Command| service.send(c);

    handle_drops(ui, &st, st_ui, &send);
    pairing_dialogs(ui, &p, &st, &send);

    page(ui, |ui| {
        header(ui, &p, &st, st_ui, &send);
        for problem in &st.problems {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("⚠ {problem}")).color(p.warning));
        }
        if let Some((at, text)) = st.notices.last() {
            if hubba_core::time::now_unix() - at < 20 {
                ui.add_space(6.0);
                ui.label(RichText::new(text).color(p.muted));
            }
        }

        ui.add_space(18.0);
        theme::section_label(ui, &p, "Paired");
        ui.add_space(4.0);
        let paired: Vec<&DeviceView> = st.devices.iter().filter(|d| d.paired).collect();
        if paired.is_empty() {
            ui.label(
                RichText::new(
                    "No paired devices yet. Open hubba on your other computer, then pair with it below.",
                )
                .color(p.muted),
            );
        }
        for d in &paired {
            paired_card(ui, &p, d, st_ui, &send);
            ui.add_space(8.0);
        }
        if !paired.is_empty() {
            drop_zone(ui, &p, st_ui, &paired, &send);
        }

        ui.add_space(18.0);
        my_commands(ui, &p, &st, st_ui, &send);

        ui.add_space(18.0);
        theme::section_label(ui, &p, "Found on this network");
        ui.add_space(4.0);
        let found: Vec<&DeviceView> = st.devices.iter().filter(|d| !d.paired).collect();
        if found.is_empty() {
            ui.label(RichText::new("Looking for other computers running hubba…").color(p.muted));
        }
        for d in found {
            found_row(ui, &p, d, &send);
            ui.add_space(6.0);
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Not showing up? Connect by address:").color(p.muted))
                .on_hover_text(
                    "Use the address shown at the bottom of the Devices page on the other \
                     computer. If that doesn't work either, check the firewall (see the README).",
                );
            ui.add(
                TextEdit::singleline(&mut st_ui.address)
                    .hint_text("192.168.1.20")
                    .desired_width(150.0),
            );
            if ui.button("Connect").clicked() && !st_ui.address.trim().is_empty() {
                send(Command::ConnectTo(std::mem::take(&mut st_ui.address)));
            }
        });

        if !st.transfers.is_empty() {
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                theme::section_label(ui, &p, "Transfers");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if st.transfers.iter().any(|t| t.state.finished())
                        && ui.small_button("Clear finished").clicked()
                    {
                        send(Command::ClearFinished);
                    }
                });
            });
            ui.add_space(4.0);
            for t in st.transfers.iter().rev() {
                transfer_row(ui, &p, t, &send);
                ui.add_space(6.0);
            }
        }

        ui.add_space(18.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Received files are saved in").color(p.muted));
            ui.label(RichText::new(st.download_dir.display().to_string()).monospace());
            if ui.small_button("Change…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    send(Command::SetDownloadDir(dir.to_string_lossy().into_owned()));
                }
            }
            if ui.small_button("Open").clicked() {
                let _ = std::fs::create_dir_all(&st.download_dir);
                crate::notify::open_path(&st.download_dir);
            }
        });
        let stale = st_ui
            .addresses
            .as_ref()
            .is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(10));
        if stale {
            st_ui.addresses = Some((Instant::now(), local_addresses()));
        }
        let addrs = st_ui
            .addresses
            .as_ref()
            .map(|(_, a)| a.join(", "))
            .unwrap_or_default();
        ui.label(
            RichText::new(format!(
                "This computer's address: {} · id {} · port {}",
                if addrs.is_empty() {
                    "none (not on a network?)"
                } else {
                    addrs.as_str()
                },
                crate::crypto::short_id(&st.my_id),
                st.port
            ))
            .size(11.0)
            .color(p.muted),
        );
    });
}

fn header(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    ui.horizontal_wrapped(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Devices").size(22.0).strong());
            ui.horizontal(|ui| {
                if let Some(name) = &mut st_ui.renaming {
                    let r = ui.add(TextEdit::singleline(name).desired_width(200.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Save").clicked() || enter {
                        send(Command::SetName(name.clone()));
                        st_ui.renaming = None;
                    } else if ui.button("Cancel").clicked() {
                        st_ui.renaming = None;
                    }
                } else {
                    ui.label(RichText::new("This computer is").color(p.muted));
                    ui.label(RichText::new(&st.my_name).strong());
                    ui.label(RichText::new("on the network.").color(p.muted));
                    if ui.small_button("Rename").clicked() {
                        st_ui.renaming = Some(st.my_name.clone());
                    }
                }
            });
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let searching = st_ui.searching_until.is_some_and(|t| Instant::now() < t);
            if searching {
                ui.ctx().request_repaint_after(Duration::from_millis(200));
                ui.add_enabled(false, Button::new("Searching…"));
                ui.spinner();
            } else if ui
                .add(Button::new("⟳  Refresh").min_size(egui::vec2(0.0, 30.0)))
                .on_hover_text(
                    "Look for your other computers again and reconnect to paired ones. \
                     Use it if a computer with hubba open doesn't show up.",
                )
                .clicked()
            {
                send(Command::Rescan);
                st_ui.searching_until = Some(Instant::now() + Duration::from_secs(4));
            }
            ui.add_space(12.0);
            let mut on = st.clipboard_sync;
            if ui
                .checkbox(&mut on, "Share clipboard")
                .on_hover_text("Text you copy here can be pasted on your connected paired devices, and the other way round.")
                .changed()
            {
                send(Command::SetClipboardSync(on));
            }
            ui.add_space(12.0);
            let mut notify = st.notify_on_receive;
            if ui
                .checkbox(&mut notify, "Notify me")
                .on_hover_text(
                    "Show a notification on this computer when a file arrives, or when \
                     another device sends its clipboard here. Automatic clipboard sharing \
                     stays quiet.",
                )
                .changed()
            {
                send(Command::SetNotifyOnReceive(notify));
            }
        });
    });
    if let Some((from, at)) = &st.last_clipboard_from {
        ui.label(
            RichText::new(format!("Clipboard from {from} {}", relative(*at)))
                .size(12.0)
                .color(p.muted),
        );
    }
}

/// "hubba 0.2.6", plus what to do when that computer's version doesn't match this one.
fn version_line(ui: &mut hubba_core::egui::Ui, p: &Palette, d: &DeviceView) {
    if !d.connected || d.app.is_empty() {
        return;
    }
    let version = format!("hubba {}", d.app);
    let (hint, warn) = match d.compat {
        Compat::Same => ("", false),
        Compat::Older => (" · older, update it for the newest features", false),
        Compat::Newer => (" · newer, update this computer", false),
        Compat::TooOld => (" · too old, update hubba on that computer", true),
        Compat::TooNew => (" · too new, update hubba on this computer", true),
    };
    let color = if warn { p.warning } else { p.muted };
    ui.label(
        RichText::new(format!("{version}{hint}"))
            .size(12.5)
            .color(color),
    )
    .on_hover_text(
        "Computers with different hubba versions still share what both know \
             (clipboard, files, tasks). Update to get new features on both.",
    );
}

/// The computer icon. `online`: `Some(true)` adds a green dot (connected), `Some(false)`
/// a grey one (paired but not reachable), `None` no dot.
fn device_icon(ui: &mut egui::Ui, p: &Palette, online: Option<bool>) {
    let r = Frame::new()
        .fill(p.chip)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| ui.label(RichText::new("💻").size(16.0)))
        .response;
    if let Some(on) = online {
        let center = r.rect.right_bottom() - egui::vec2(3.0, 3.0);
        let fill = if on { p.success } else { p.muted };
        ui.painter()
            .circle(center, 6.0, fill, Stroke::new(2.5, p.panel));
    }
    if online == Some(true) {
        r.on_hover_text("Connected");
    }
}

fn paired_card(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let selected = st_ui.highlight.as_deref() == Some(d.id.as_str());
    theme::card(p, selected).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            device_icon(ui, p, Some(d.connected));
            ui.vertical(|ui| {
                ui.label(RichText::new(&d.name).strong());
                let (text, color) = if d.connected {
                    (format!("Connected · {}", d.address), p.success)
                } else if d.last_seen > 0 {
                    (
                        format!("Not reachable · last seen {}", relative(d.last_seen)),
                        p.muted,
                    )
                } else {
                    ("Not reachable".to_string(), p.muted)
                };
                ui.label(RichText::new(text).size(13.0).color(color));
                version_line(ui, p, d);
                let mut on = d.sync_tasks;
                if ui
                    .checkbox(&mut on, RichText::new("Sync tasks").size(13.0))
                    .on_hover_text(
                        "Keep your tasks the same on this computer and that one. \
                         Both computers need it switched on.",
                    )
                    .changed()
                {
                    send(Command::SetSyncTasks(d.id.clone(), on));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if st_ui.confirm_unpair.as_deref() == Some(d.id.as_str()) {
                    if ui.button("Cancel").clicked() {
                        st_ui.confirm_unpair = None;
                    }
                    if ui
                        .add(
                            Button::new(RichText::new("Remove").color(Color32::WHITE))
                                .fill(p.warning),
                        )
                        .clicked()
                    {
                        send(Command::Unpair(d.id.clone()));
                        st_ui.confirm_unpair = None;
                    }
                    ui.label(RichText::new("Remove this pairing?").color(p.muted));
                } else {
                    if ui
                        .small_button("Unpair")
                        .on_hover_text("Stop trusting this device")
                        .clicked()
                    {
                        st_ui.confirm_unpair = Some(d.id.clone());
                    }
                    let clip = Button::new(RichText::new("📋  Send clipboard").strong());
                    if ui
                        .add_enabled(d.connected, clip)
                        .on_hover_text(
                            "Put what you copied on this computer on that device's clipboard",
                        )
                        .clicked()
                    {
                        send(Command::SendClipboard(d.id.clone()));
                    }
                    let files = Button::new(
                        RichText::new("📁  Send files…")
                            .color(Color32::WHITE)
                            .strong(),
                    )
                    .fill(p.accent);
                    if ui
                        .add_enabled(d.connected, files)
                        .on_hover_text("Pick files to send (or drop them on the window)")
                        .clicked()
                    {
                        if let Some(files) = rfd::FileDialog::new().pick_files() {
                            send(Command::SendFiles(d.id.clone(), files));
                        }
                    }
                }
            });
        });
        if d.connected {
            command_row(ui, p, d, send);
            link_row(ui, p, d, st_ui, send);
        }
    });
}

/// Run something on that device: a split button with Lock as the main action and an
/// arrow beside it that opens the rest (sleep, restart, shut down and the scripts that
/// computer offers). No extra confirmation, on purpose.
fn command_row(ui: &mut egui::Ui, p: &Palette, d: &DeviceView, send: &dyn Fn(Command)) {
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Run there:").size(12.5).color(p.muted));
        if d.commands_allowed == Some(false) {
            ui.label(
                RichText::new("commands are turned off on that computer")
                    .size(12.5)
                    .color(p.muted),
            );
            return;
        }
        // Older hubba versions don't know commands yet.
        let enabled = d.commands_allowed == Some(true);
        if let Some(action) = split_button(ui, enabled, d) {
            send(Command::RunOn(d.id.clone(), action));
        }
    });
}

/// "Open link there": a link typed or pasted here opens in that device's browser.
fn link_row(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let mut text = if st_ui.link.0 == d.id {
        st_ui.link.1.clone()
    } else {
        String::new()
    };
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Open link there:").size(12.5).color(p.muted));
        let hover = match d.links_allowed {
            Some(true) => None,
            Some(false) => Some("Opening links is turned off on that computer"),
            None => Some("Update hubba on that computer to open links there"),
        };
        let enabled = hover.is_none();
        let field = ui.add_enabled(
            enabled,
            TextEdit::singleline(&mut text)
                .hint_text("Paste a link, e.g. youtube.com/…")
                .desired_width(320.0),
        );
        if field.changed() {
            st_ui.link = (d.id.clone(), text.clone());
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let valid = crate::links::normalize(&text).is_ok();
        let mut b = ui.add_enabled(
            enabled && valid,
            Button::new(RichText::new("🔗  Open").size(12.5)),
        );
        if let Some(h) = hover {
            b = b.on_disabled_hover_text(h);
        } else if !valid && !text.trim().is_empty() {
            b = b.on_disabled_hover_text("Only web links (http or https) can be opened");
        }
        if enabled && valid && (b.clicked() || entered) {
            send(Command::OpenLink(d.id.clone(), text.trim().to_owned()));
            st_ui.link = Default::default();
        }
    });
}

/// The other actions in the split button's menu, in menu order: the built-ins after
/// Lock, then that computer's own scripts.
fn menu_actions(scripts: &[ScriptInfo]) -> (Vec<Run>, Vec<(Run, String)>) {
    let built_in = Run::BUILT_IN
        .iter()
        .filter(|a| **a != Run::Lock)
        .cloned()
        .collect();
    let scripts = scripts
        .iter()
        .map(|s| (Run::Script(s.id.clone()), s.name.clone()))
        .collect();
    (built_in, scripts)
}

/// "🔒 Lock | ⏷": the left half locks, the arrow opens a menu with the other actions.
/// Returns the action that was picked this frame.
fn split_button(ui: &mut egui::Ui, enabled: bool, d: &DeviceView) -> Option<Run> {
    let hover = "Update hubba on that computer to use commands";
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        let r = ui.visuals().widgets.inactive.corner_radius;
        let left = Button::new(
            RichText::new(format!("{}  {}", Run::Lock.icon(), Run::Lock.label())).size(12.5),
        )
        .corner_radius(egui::CornerRadius { ne: 0, se: 0, ..r });
        let mut main = ui.add_enabled(enabled, left);
        main = if enabled {
            main.on_hover_text("Lock that computer's screen")
        } else {
            main.on_disabled_hover_text(hover)
        };
        if main.clicked() {
            picked = Some(Run::Lock);
        }
        let right = Button::new(RichText::new("⏷").size(12.5)).corner_radius(egui::CornerRadius {
            nw: 0,
            sw: 0,
            ..r
        });
        let mut arrow = ui.add_enabled(enabled, right);
        arrow = if enabled {
            arrow.on_hover_text("Sleep, restart, shut down or run a script")
        } else {
            arrow.on_disabled_hover_text(hover)
        };
        let (built_in, scripts) = menu_actions(&d.scripts);
        egui::Popup::menu(&arrow).show(|ui| {
            for a in built_in {
                if ui.button(format!("{}  {}", a.icon(), a.label())).clicked() {
                    picked = Some(a);
                }
            }
            if !scripts.is_empty() {
                ui.separator();
                for (a, name) in scripts {
                    if ui.button(format!("{}  {name}", a.icon())).clicked() {
                        picked = Some(a);
                    }
                }
            }
        });
    });
    picked
}

/// "Commands on this computer": allow paired devices to run commands here, and the
/// user's own scripts (which become buttons on the other devices).
fn my_commands(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    theme::section_label(ui, p, "Commands on this computer");
    ui.add_space(4.0);
    let mut links = st.allow_links;
    if ui
        .checkbox(
            &mut links,
            "Let my paired devices open web links in this computer's browser",
        )
        .changed()
    {
        send(Command::SetAllowLinks(links));
    }
    let mut allow = st.allow_commands;
    if ui
        .checkbox(
            &mut allow,
            "Let my paired devices lock, sleep, restart or shut down this computer, and run my scripts",
        )
        .changed()
    {
        send(Command::SetAllowCommands(allow));
    }
    if !st.allow_commands {
        return;
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Your own commands. They show up as buttons on your other computers; only the \
             name is sent, the command itself stays here.",
        )
        .size(12.5)
        .color(p.muted),
    );
    ui.add_space(4.0);
    let mut remove = None;
    for (i, s) in st.scripts.iter().enumerate() {
        theme::card(p, false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("▶").color(p.muted));
                ui.label(RichText::new(&s.name).strong());
                ui.label(
                    RichText::new(&s.command)
                        .monospace()
                        .size(12.0)
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            });
        });
        ui.add_space(4.0);
    }
    if let Some(i) = remove {
        let mut list = st.scripts.clone();
        list.remove(i);
        send(Command::SetScripts(list));
    }
    ui.horizontal_wrapped(|ui| {
        let (name, cmd) = &mut st_ui.new_script;
        ui.add(
            TextEdit::singleline(name)
                .hint_text("Name, e.g. Mute sound")
                .desired_width(170.0),
        );
        let example = if cfg!(windows) {
            "Command, e.g. start spotify:"
        } else {
            "Command, e.g. pactl set-sink-mute @DEFAULT_SINK@ 1"
        };
        ui.add(
            TextEdit::singleline(cmd)
                .hint_text(example)
                .desired_width(360.0)
                .font(egui::TextStyle::Monospace),
        );
        let ready = !name.trim().is_empty() && !cmd.trim().is_empty();
        if ui.add_enabled(ready, Button::new("Add")).clicked() {
            let mut list = st.scripts.clone();
            list.push(Script {
                id: commands::new_script_id(&list),
                name: crate::wire::clean_name(name),
                command: cmd.trim().to_owned(),
            });
            send(Command::SetScripts(list));
            st_ui.new_script = Default::default();
        }
    });
}

fn drop_zone(
    ui: &mut egui::Ui,
    p: &Palette,
    st_ui: &mut UiState,
    paired: &[&DeviceView],
    send: &dyn Fn(Command),
) {
    let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let stroke = Stroke::new(2.0, if hovering { p.accent } else { p.line });
    Frame::new()
        .stroke(stroke)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if st_ui.dropped.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Drop files here to send them to a connected device")
                            .color(if hovering { p.text } else { p.muted }),
                    );
                });
                return;
            }
            ui.label(format!("Send {} file(s) to:", st_ui.dropped.len()));
            ui.horizontal_wrapped(|ui| {
                for d in paired.iter().filter(|d| d.connected) {
                    if ui.button(&d.name).clicked() {
                        send(Command::SendFiles(
                            d.id.clone(),
                            std::mem::take(&mut st_ui.dropped),
                        ));
                    }
                }
                if ui.button("Cancel").clicked() {
                    st_ui.dropped.clear();
                }
            });
        });
}

fn handle_drops(ui: &egui::Ui, st: &Status, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    let files: Vec<PathBuf> = ui.ctx().input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| p.is_file())
            .collect()
    });
    if files.is_empty() {
        return;
    }
    let targets: Vec<&DeviceView> = st
        .devices
        .iter()
        .filter(|d| d.paired && d.connected)
        .collect();
    match targets.as_slice() {
        [one] => send(Command::SendFiles(one.id.clone(), files)),
        _ => st_ui.dropped = files,
    }
}

fn found_row(ui: &mut egui::Ui, p: &Palette, d: &DeviceView, send: &dyn Fn(Command)) {
    Frame::new()
        .fill(p.column)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                device_icon(ui, p, None);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&d.name).strong());
                    ui.label(
                        RichText::new(format!("{} · not paired", d.address))
                            .size(13.0)
                            .color(p.muted),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let busy = d.pairing != Pairing::None;
                    if ui.add_enabled(!busy, Button::new("Pair")).clicked() {
                        send(Command::Pair(d.id.clone()));
                    }
                });
            });
        });
}

fn transfer_row(ui: &mut egui::Ui, p: &Palette, t: &TransferView, send: &dyn Fn(Command)) {
    Frame::new()
        .fill(p.column)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let arrow = if t.key.incoming { "from" } else { "to" };
            ui.horizontal(|ui| {
                ui.label(RichText::new(&t.name).strong());
                ui.label(RichText::new(format!("{arrow} {}", t.peer_name)).color(p.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &t.state {
                    TransferState::Done(path) => {
                        if t.key.incoming {
                            if ui.small_button("Show in folder").clicked() {
                                if let Some(dir) = path.parent() {
                                    crate::notify::open_path(dir);
                                }
                            }
                            if ui.small_button("Open").clicked() {
                                crate::notify::open_path(path);
                            }
                        }
                        ui.label(
                            RichText::new(format!("✓ {}", human_size(t.size))).color(p.success),
                        );
                    }
                    TransferState::Failed(why) => {
                        ui.label(RichText::new(format!("Failed: {why}")).color(p.warning));
                    }
                    TransferState::Cancelled => {
                        ui.label(RichText::new("Cancelled").color(p.muted));
                    }
                    TransferState::Waiting | TransferState::Running => {
                        if ui.small_button("Cancel").clicked() {
                            send(Command::Cancel(t.key.clone()));
                        }
                        let text = if t.state == TransferState::Waiting {
                            "Waiting for the device…".to_string()
                        } else {
                            let pct = (t.done * 100).checked_div(t.size).unwrap_or(100);
                            format!("{pct} % · {}/s", human_size(t.speed() as u64))
                        };
                        ui.label(RichText::new(text).color(p.muted));
                    }
                });
            });
            if matches!(t.state, TransferState::Running | TransferState::Waiting) && t.size > 0 {
                ui.add(
                    ProgressBar::new(t.done as f32 / t.size as f32)
                        .desired_height(6.0)
                        .fill(p.accent),
                );
            }
        });
}

fn pairing_dialogs(ui: &mut egui::Ui, p: &Palette, st: &Status, send: &dyn Fn(Command)) {
    for d in &st.devices {
        let (code, incoming) = match &d.pairing {
            Pairing::Incoming { code } => (code, true),
            Pairing::Outgoing { code } => (code, false),
            Pairing::None => continue,
        };
        egui::Modal::new(egui::Id::unique(("hubba-pair", &d.id))).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            let title = if incoming {
                format!("Pair with {}?", d.name)
            } else {
                format!("Pairing with {}…", d.name)
            };
            ui.label(RichText::new(title).size(18.0).strong());
            ui.add_space(6.0);
            let help = if incoming {
                "Check that the same code is shown on both computers. Then you know nobody is in between."
            } else {
                "Accept on the other computer, and check that it shows the same code."
            };
            ui.label(RichText::new(help).color(p.muted));
            ui.add_space(10.0);
            Frame::new()
                .fill(p.column)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(code).monospace().size(30.0).strong());
                    });
                });
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if incoming {
                    let ok = Button::new(RichText::new("The code matches, pair").color(Color32::WHITE).strong())
                        .fill(p.accent);
                    if ui.add(ok).clicked() {
                        send(Command::AcceptPair(d.id.clone()));
                    }
                }
                if ui.button("Cancel").clicked() {
                    send(Command::RejectPair(d.id.clone()));
                }
            });
        });
    }
}

#[cfg(test)]
mod split_button_tests {
    use super::*;

    #[test]
    fn menu_has_everything_but_lock_and_scripts_last() {
        let scripts = vec![ScriptInfo {
            id: "s1".into(),
            name: "Backup".into(),
        }];
        let (built_in, scripts) = menu_actions(&scripts);
        assert_eq!(built_in, vec![Run::Sleep, Run::Restart, Run::Shutdown]);
        assert_eq!(scripts, vec![(Run::Script("s1".into()), "Backup".into())]);
    }
}
