//! The "Claude" section of the Settings page: one button that connects hubba to Claude
//! Desktop and Claude Code (see `claude.rs`), plus the commands to do it by hand.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use hubba_core::theme::Palette;

use crate::claude::{self, Launch, Report};

pub struct ClaudePanel {
    launch: Result<Launch, String>,
    /// Filled by the background thread when connecting is done.
    result: Arc<Mutex<Option<Report>>>,
    busy: bool,
    report: Option<Report>,
    /// Claude Desktop already has this exact hubba (checked at start and after connecting).
    desktop_has: bool,
    show_manual: bool,
}

impl ClaudePanel {
    pub fn new(data_dir: &std::path::Path) -> Self {
        let launch = Launch::current(data_dir, &crate::standard_data_dir());
        let mut s = Self {
            launch,
            result: Arc::default(),
            busy: false,
            report: None,
            desktop_has: false,
            show_manual: false,
        };
        s.check();
        s
    }

    fn check(&mut self) {
        self.desktop_has = self.launch.as_ref().is_ok_and(|l| {
            claude::desktop_config_targets(&claude::desktop_config_candidates())
                .iter()
                .any(|f| claude::desktop_file_has(f, l))
        });
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Ok(launch) = self.launch.clone() else {
            return;
        };
        self.busy = true;
        self.report = None;
        let slot = self.result.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = claude::connect_all(&launch);
            if let Ok(mut s) = slot.lock() {
                *s = Some(r);
            }
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if let Some(r) = self.result.lock().ok().and_then(|mut s| s.take()) {
            self.busy = false;
            self.report = Some(r);
            self.check();
        }
        hubba_core::theme::section_label(ui, p, "Claude");
        ui.label(
            RichText::new(
                "Let Claude use hubba: your tasks, devices, files and settings. Adds hubba to \
                 Claude Desktop and Claude Code. Nothing else in their settings is changed, \
                 and a copy of the old Claude Desktop settings is kept.",
            )
            .color(p.muted),
        );
        ui.label(
            RichText::new(
                "When Claude connects, hubba tells it how to work with you: it keeps your \
                 task board up to date while it works (In progress, short notes on what it \
                 did, Done). One board per project works best.",
            )
            .color(p.muted),
        );
        ui.add_space(6.0);
        let launch = match &self.launch {
            Ok(l) => l.clone(),
            Err(e) => {
                ui.label(RichText::new(e).color(p.warning));
                return;
            }
        };
        ui.horizontal(|ui| {
            let label = if self.desktop_has {
                "Connect to Claude again"
            } else {
                "Connect to Claude"
            };
            if ui
                .add_enabled(!self.busy, egui::Button::new(label))
                .clicked()
            {
                self.start(ui.ctx());
            }
            if self.busy {
                ui.spinner();
                ui.label(RichText::new("Connecting…").color(p.muted));
            } else if self.desktop_has && self.report.is_none() {
                ui.label(RichText::new("✔ Claude Desktop has hubba.").color(p.muted));
            }
        });
        if let Some(r) = &self.report {
            for (ok, line) in &r.lines {
                let (mark, color) = if *ok {
                    ("✔", p.text)
                } else {
                    ("✖", p.warning)
                };
                ui.label(RichText::new(format!("{mark} {line}")).color(color));
            }
        }
        ui.add_space(4.0);
        ui.checkbox(&mut self.show_manual, "Show how to do it by hand");
        if self.show_manual {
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
            copy_box(
                ui,
                p,
                "Other AI apps (any app that supports MCP): add a server named hubba that runs",
                &launch.command_line(),
            );
        }
    }
}

fn copy_box(ui: &mut egui::Ui, p: &Palette, title: &str, text: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).color(p.muted));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
    hubba_core::theme::card(p, false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).monospace().size(12.5));
    });
}
