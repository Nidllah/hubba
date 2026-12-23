//! The AI section of the Settings page. Every AI app that has hubba gets its own card;
//! the ones that don't are rows in "Other AI apps" with a Connect button. No app is
//! special: which cards you see depends only on what you connected.
//!
//! Reading and changing the apps' settings happens in background threads (see
//! `ai_apps.rs` and `claude.rs`), so the window never waits for a disk or for the
//! `claude` command.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, RichText};
use hubba_core::theme::{self, Palette, Tone};

use crate::ai_apps::{self, Status, Target};
use crate::ai_config::State;
use crate::claude::Launch;

/// Look again when the page is used and the last look is older than this: an app may
/// have been installed, or its settings changed, in the meantime.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// ✔ or ✖ and a sentence.
type Lines = Vec<(bool, String)>;

/// Connect or disconnect an app.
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
    /// Being connected or disconnected right now.
    busy: Option<Target>,
    /// How the last click went, shown at its app.
    did: Option<(Target, Lines)>,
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
        for app in &mine {
            theme::group(ui, p, "✚", app.target.name(), "", |ui| {
                self.card(ui, p, app, &launch, &mut clicked);
            });
        }
        let title = if mine.is_empty() {
            "AI apps"
        } else {
            "Other AI apps"
        };
        let about = "Let an AI app use hubba: your tasks, devices, files and settings. \
                     Nothing else in the app's settings is changed, and a copy of the old \
                     settings is kept.";
        theme::group(ui, p, "⚙", title, about, |ui| {
            self.list(ui, p, &others, &launch, &mut clicked);
        });
        if let Some(work) = clicked {
            self.start(ui.ctx(), &launch, Some(work));
        }
    }

    /// An app that has hubba.
    fn card(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        app: &Status,
        launch: &Launch,
        clicked: &mut Option<Work>,
    ) {
        let name = app.target.name();
        ui.label(
            RichText::new(
                "Can use your tasks, devices, files and settings, and keeps your task board \
                 up to date while it works. One board per project works best.",
            )
            .color(p.muted),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let again = if app.target == Target::Claude {
                "Connect to Claude again"
            } else {
                "Connect again"
            };
            let idle = self.busy.is_none();
            if ui.add_enabled(idle, egui::Button::new(again)).clicked() {
                *clicked = Some((app.target, ai_apps::connect_lines));
            }
            if self.busy == Some(app.target) {
                ui.spinner();
            } else if app.state == State::Outdated {
                ui.label(
                    RichText::new("Set up for another copy of hubba. Connect again to fix it.")
                        .color(p.warning),
                );
            } else {
                ui.label(RichText::new("✔").color(p.success));
                ui.label(RichText::new(&app.detail).color(p.muted));
            }
            // Not at the right edge: "Connect" was there a moment ago, and a double click
            // on it would disconnect again.
            ui.add_enabled_ui(idle, |ui| {
                if theme::text_button(ui, "Disconnect", p.size.note, Tone::Quiet)
                    .on_hover_text(format!(
                        "Take hubba's tools out of {name}, from the next time it starts"
                    ))
                    .clicked()
                {
                    *clicked = Some((app.target, ai_apps::disconnect_lines));
                }
            });
        });
        self.outcome(ui, p, app.target);
        if app.target == Target::Claude {
            ui.add_space(4.0);
            ui.checkbox(&mut self.claude_by_hand, "Show how to do it by hand");
            if self.claude_by_hand {
                claude_by_hand(ui, p, launch);
            }
        }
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
            ui.separator();
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.label(app.target.name());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = egui::Button::new("Connect");
                    if ui.add_enabled(self.busy.is_none(), button).clicked() {
                        *clicked = Some((app.target, ai_apps::connect_lines));
                    }
                    if self.busy == Some(app.target) {
                        ui.spinner();
                    }
                });
            });
            self.outcome(ui, p, app.target);
        }
        ui.separator();
        if !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|a| a.target.name()).collect();
            ui.label(
                RichText::new(format!("Not found on this computer: {}", names.join(", ")))
                    .size(p.size.note)
                    .color(p.muted),
            );
        }
        ui.checkbox(&mut self.other_by_hand, "Show how to do it by hand");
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
    ui.horizontal(|ui| {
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
