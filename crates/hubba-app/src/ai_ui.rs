//! The AI section of the Settings page: one list of AI apps, those that have hubba first. A
//! row says so and has a menu, or a Connect button. No app is special: the order depends only
//! on what you connected.
//!
//! Reading and changing the apps' settings happens in background threads (see
//! `ai_apps.rs` and `claude.rs`), so the window never waits for a disk or for the
//! `claude` command.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, RichText};
use hubba_core::theme::{self, Palette, ThemedText, Tone};

use crate::ai_apps::{self, Status, Target};
use crate::ai_config::State;
use crate::ai_text::{Instructions, TEXT};
use crate::claude::Launch;

/// Look again when the page is used and the last look is older than this: an app may
/// have been installed, or its settings changed, in the meantime.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// ✔ or ✖ and a sentence.
type Lines = Vec<(bool, String)>;

/// Connect or disconnect an app, or change its instructions.
type Work = (Target, fn(Target, &Launch) -> Lines);

/// What a background thread sends back.
struct Answer {
    /// Counts the jobs, so a slow look can't overwrite what a later click changed.
    job: u64,
    apps: Vec<Status>,
    did: Option<(Target, Lines)>,
}

pub struct AiPanel {
    launch: Result<Launch, String>,
    apps: Vec<Status>,
    answers: (mpsc::Sender<Answer>, mpsc::Receiver<Answer>),
    job: u64,
    shown_job: u64,
    looked: Option<Instant>,
    /// Being changed right now.
    busy: Option<Target>,
    /// How the last click went, shown at its app.
    did: Option<(Target, Lines)>,
    /// Just connected: ask whether it should keep the board up to date by itself.
    ask: Option<Target>,
    /// The app whose text for that is shown ("Show text").
    text_of: Option<Target>,
    claude_by_hand: bool,
    other_by_hand: bool,
}

impl AiPanel {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            launch: Launch::current(data_dir, &crate::standard_data_dir()),
            apps: Vec::new(),
            answers: mpsc::channel(),
            job: 0,
            shown_job: 0,
            looked: None,
            busy: None,
            did: None,
            ask: None,
            text_of: None,
            claude_by_hand: false,
            other_by_hand: false,
        }
    }

    /// Do `work` (if any) in the background, then look which apps have hubba.
    fn start(&mut self, ctx: &egui::Context, launch: &Launch, work: Option<Work>) {
        self.job += 1;
        self.looked = Some(Instant::now());
        if let Some((target, _)) = work {
            self.busy = Some(target);
            self.did = None;
        }
        let (job, launch, ctx) = (self.job, launch.clone(), ctx.clone());
        let send = self.answers.0.clone();
        std::thread::spawn(move || {
            let did = work.map(|(target, act)| (target, act(target, &launch)));
            let apps = ai_apps::overview(&launch);
            let _ = send.send(Answer { job, apps, did });
            ctx.request_repaint();
        });
    }

    fn receive(&mut self) {
        while let Ok(a) = self.answers.1.try_recv() {
            if a.job >= self.shown_job {
                self.shown_job = a.job;
                self.apps = a.apps;
            }
            if a.did.is_some() {
                self.busy = None;
                self.did = a.did;
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.receive();
        let launch = match &self.launch {
            Ok(l) => l.clone(),
            Err(e) => {
                ui.label(RichText::new(e).color(p.warning));
                return;
            }
        };
        if self.busy.is_none() && self.looked.is_none_or(|t| t.elapsed() > LOOK_AGAIN) {
            self.start(ui.ctx(), &launch, None);
        }
        if self.apps.is_empty() {
            // The first look takes a few milliseconds.
            return;
        }
        let (mine, others): (Vec<Status>, Vec<Status>) = self
            .apps
            .iter()
            .cloned()
            .partition(|a| matches!(a.state, State::Connected | State::Outdated));
        let mut clicked = None;
        let about = "Let an AI app use hubba: your tasks, devices, files and settings. \
                     Nothing else in the app's settings is changed, and a copy of the old \
                     settings is kept.";
        theme::group(ui, p, "✚", "AI apps", about, |ui| {
            for app in &mine {
                self.connected(ui, p, app, &launch, &mut clicked);
                ui.separator();
            }
            self.list(ui, p, &others, &launch, &mut clicked);
        });
        if let Some(work) = clicked {
            self.start(ui.ctx(), &launch, Some(work));
        }
    }

    /// An app that has hubba.
    fn connected(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        app: &Status,
        launch: &Launch,
        clicked: &mut Option<Work>,
    ) {
        let old = app.state == State::Outdated;
        let says = if old {
            "Set up for another copy of hubba. Connect again to fix it.".to_owned()
        } else if app.detail.is_empty() {
            "✔ Connected".to_owned()
        } else {
            format!("✔ Connected · {}", app.detail)
        };
        let color = if old { p.warning } else { p.success };
        let width = if old { 180.0 } else { 40.0 };
        let help = (says.as_str(), color);
        theme::setting(ui, p, app.target.name(), help, width, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.busy == Some(app.target) {
                    ui.spinner();
                    return;
                }
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    self.menu(ui, p, app, clicked);
                    if old && ui.button("Connect again").clicked() {
                        *clicked = Some((app.target, ai_apps::connect_lines));
                    }
                });
            });
        });
        self.outcome(ui, p, app.target);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.vertical(|ui| {
                self.instructions(ui, p, app, clicked);
                if app.target == Target::Claude && self.claude_by_hand {
                    claude_by_hand(ui, p, launch);
                }
            });
        });
    }

    /// "···" on a connected app's row.
    fn menu(&mut self, ui: &mut egui::Ui, p: &Palette, app: &Status, clicked: &mut Option<Work>) {
        egui::Popup::menu(&theme::more_button(ui, p)).show(|ui| {
            ui.set_min_width(170.0);
            if ui.button("Connect again").clicked() {
                *clicked = Some((app.target, ai_apps::connect_lines));
            }
            if app.target == Target::Claude {
                let text = if self.claude_by_hand {
                    "Hide how to do it by hand"
                } else {
                    "How to do it by hand"
                };
                if ui.button(text).clicked() {
                    self.claude_by_hand = !self.claude_by_hand;
                }
            }
            let name = app.target.name();
            let off = ui.button(RichText::new("Disconnect").color(p.danger));
            let tip = format!("Take hubba's tools out of {name}, from the next time it starts");
            if off.on_hover_text(tip).clicked() {
                self.ask = None;
                *clicked = Some((app.target, ai_apps::disconnect_lines));
            }
        });
    }

    /// Whether the app keeps the board up to date by itself: a question right after
    /// connecting, a checkbox from then on (T-206).
    fn instructions(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        app: &Status,
        clicked: &mut Option<Work>,
    ) {
        let (added, by_hand) = match &app.instructions {
            Instructions::Added(text) => (Some(text), false),
            Instructions::NotAdded => (None, false),
            Instructions::ByHand => (None, true),
        };
        if self.ask == Some(app.target) && added.is_none() {
            self.question(ui, p, app.target, by_hand, clicked);
            return;
        }
        ui.separator();
        let name = if by_hand {
            "Can keep the board up to date by itself"
        } else {
            "Keeps the board up to date by itself"
        };
        theme::setting(ui, p, name, "", 130.0, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !by_hand {
                    let mut on = added.is_some();
                    let switch = ui
                        .add_enabled_ui(self.busy.is_none(), |ui| theme::toggle(ui, &mut on))
                        .inner
                        .on_hover_text(if on { "On" } else { "Off" });
                    if switch.changed() {
                        let work = if on {
                            ai_apps::add_instructions
                        } else {
                            ai_apps::remove_instructions
                        };
                        *clicked = Some((app.target, work));
                    }
                }
                let shown = self.text_of == Some(app.target);
                let show = if shown { "Hide text" } else { "Show text" };
                if theme::text_button(ui, show, p.size.note, Tone::Link).clicked() {
                    self.text_of = (!shown).then_some(app.target);
                }
            });
        });
        if self.text_of == Some(app.target) {
            let about = if by_hand {
                "Paste this into the app's own instructions:"
            } else {
                "In the app's own instructions, read in every project:"
            };
            copy_box(ui, p, about, added.map_or(TEXT, String::as_str));
        }
    }

    fn question(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        target: Target,
        by_hand: bool,
        clicked: &mut Option<Work>,
    ) {
        let (title, about) = match target {
            _ if by_hand => (
                "Let it keep your board up to date by itself?",
                "Copy this text and paste it into the app's own instructions.",
            ),
            // Claude Desktop's chats don't read that file.
            Target::Claude => (
                "Let Claude keep your board up to date by itself?",
                "Adds this text to Claude Code's own instructions, which it reads in every \
                 project.",
            ),
            Target::App(_) => (
                "Let it keep your board up to date by itself?",
                "Adds this text to its own instructions, which it reads in every project.",
            ),
        };
        ui.add_space(8.0);
        theme::card(p, true).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).bold(p));
            ui.label(RichText::new(about).color(p.muted));
            ui.add_space(4.0);
            theme::card(p, false).fill(p.field).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(TEXT);
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let idle = self.busy.is_none();
                let yes = RichText::new(if by_hand { "Copy" } else { "Add it" });
                let yes = egui::Button::new(yes.color(p.on_accent(idle))).fill(if idle {
                    p.accent
                } else {
                    p.accent.gamma_multiply(0.4)
                });
                if ui.add_enabled(idle, yes).clicked() {
                    // Answered: taking the text out later shouldn't ask again.
                    self.ask = None;
                    if by_hand {
                        ui.ctx().copy_text(TEXT.to_owned());
                    } else {
                        *clicked = Some((target, ai_apps::add_instructions));
                    }
                }
                if ui.button("Not now").clicked() {
                    self.ask = None;
                }
            });
        });
    }

    /// The apps that don't have hubba.
    fn list(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        apps: &[Status],
        launch: &Launch,
        clicked: &mut Option<Work>,
    ) {
        // Claude is always offered: hubba can be added before Claude is installed.
        let (here, missing): (Vec<&Status>, Vec<&Status>) = apps
            .iter()
            .partition(|a| a.installed || a.target == Target::Claude);
        for app in here {
            theme::setting(ui, p, app.target.name(), "", 100.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = egui::Button::new("Connect");
                    if ui.add_enabled(self.busy.is_none(), button).clicked() {
                        self.ask = Some(app.target);
                        *clicked = Some((app.target, ai_apps::connect_lines));
                    }
                    if self.busy == Some(app.target) {
                        ui.spinner();
                    }
                });
            });
            self.outcome(ui, p, app.target);
            ui.separator();
        }
        let names: Vec<&str> = missing.iter().map(|a| a.target.name()).collect();
        let help = if names.is_empty() {
            "Any AI app that supports MCP".to_owned()
        } else {
            format!("Not found on this computer: {}", names.join(", "))
        };
        theme::setting(ui, p, "Another app", help.as_str(), 120.0, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = if self.other_by_hand {
                    "Hide"
                } else {
                    "Do it by hand"
                };
                if theme::text_button(ui, text, p.size.note, Tone::Link).clicked() {
                    self.other_by_hand = !self.other_by_hand;
                }
            });
        });
        if self.other_by_hand {
            if apps.iter().any(|a| a.target == Target::Claude) {
                claude_by_hand(ui, p, launch);
            }
            copy_box(
                ui,
                p,
                "Any AI app that supports MCP: add a server named hubba that runs",
                &launch.command_line(),
            );
        }
    }

    fn outcome(&self, ui: &mut egui::Ui, p: &Palette, target: Target) {
        let Some((_, lines)) = self.did.as_ref().filter(|(t, _)| *t == target) else {
            return;
        };
        for (ok, line) in lines {
            let (mark, color) = if *ok {
                ("✔", p.text)
            } else {
                ("✖", p.warning)
            };
            ui.label(RichText::new(format!("{mark} {line}")).color(color));
        }
    }
}

fn claude_by_hand(ui: &mut egui::Ui, p: &Palette, launch: &Launch) {
    copy_box(
        ui,
        p,
        "Claude Code (run in a terminal):",
        &launch.claude_code_command(),
    );
    copy_box(
        ui,
        p,
        "Claude Desktop (merge into claude_desktop_config.json):",
        &launch.desktop_snippet(),
    );
}

fn copy_box(ui: &mut egui::Ui, p: &Palette, title: &str, text: &str) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(title).color(p.muted));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
    theme::card(p, false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).monospace().size(p.size.note));
    });
}
