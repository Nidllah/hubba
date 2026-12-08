//! The small "Uninstall hubba" window, opened by `hubba uninstall`: from Windows'
//! "Installed apps", from the button in Settings, or from a terminal.
//!
//! It runs as its own process so the main window (and its background threads) can be
//! quit before anything is deleted.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText};
use hubba_core::theme::Palette;
use hubba_core::PluginContext;

use crate::uninstall::{self, Report};

pub fn run(ctx: PluginContext) -> eframe::Result {
    let s = crate::settings::open(&ctx).get().clone();
    let accent = Color32::from_rgb(
        (s.accent >> 16) as u8,
        (s.accent >> 8) as u8,
        s.accent as u8,
    );
    let palette = if s.dark {
        Palette::dark(accent)
    } else {
        Palette::light(accent)
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Uninstall hubba")
        .with_app_id("hubba")
        .with_inner_size([520.0, 360.0])
        .with_min_inner_size([420.0, 300.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        wgpu_options: crate::gpu::options(),
        ..Default::default()
    };
    let data_dir = ctx.data_dir().to_path_buf();
    eframe::run_native(
        "hubba-uninstall",
        options,
        Box::new(move |cc| {
            hubba_core::fonts::install(&cc.egui_ctx);
            palette.apply(&cc.egui_ctx);
            Ok(Box::new(UninstallWindow {
                palette,
                deletable: uninstall::data_folder_to_delete(&data_dir, &crate::standard_data_dir()),
                data_dir,
                delete_data: false,
                result: Default::default(),
                phase: Phase::Asking,
            }))
        }),
    )
}

enum Phase {
    Asking,
    Working(Instant),
    Done(Report),
}

struct UninstallWindow {
    palette: Palette,
    data_dir: PathBuf,
    /// The folder "delete my data" would remove; `None` if it isn't clearly hubba's.
    deletable: Option<PathBuf>,
    delete_data: bool,
    result: Arc<Mutex<Option<Report>>>,
    phase: Phase,
}

impl UninstallWindow {
    fn start(&mut self, ctx: &egui::Context) {
        self.phase = Phase::Working(Instant::now());
        let slot = self.result.clone();
        let ctx = ctx.clone();
        let data_dir = self.data_dir.clone();
        let delete_data = self.delete_data;
        std::thread::spawn(move || {
            quit_running_window(&data_dir);
            let r = uninstall::uninstall(&data_dir, delete_data);
            if let Ok(mut s) = slot.lock() {
                *s = Some(r);
            }
            ctx.request_repaint();
        });
    }

    fn asking(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let what = if cfg!(windows) {
            "This removes the hubba program, its Start menu shortcut and its entry in \
             Installed apps, and takes hubba out of Claude Desktop and Claude Code."
        } else if cfg!(target_os = "linux") {
            "This removes the hubba program and its app-menu entry, and takes hubba out of \
             Claude Desktop and Claude Code."
        } else {
            "This removes the hubba program and takes hubba out of Claude Desktop and \
             Claude Code."
        };
        ui.label(RichText::new(what).color(p.text));
        ui.add_space(12.0);
        match &self.deletable {
            Some(dir) => {
                ui.checkbox(
                    &mut self.delete_data,
                    "Also delete my data (tasks, devices, settings)",
                );
                let note = if self.delete_data {
                    format!("Deletes {}. This can't be undone.", dir.display())
                } else {
                    format!(
                        "Left unticked, your data stays in {} so a new install finds \
                         everything again.",
                        self.data_dir.display()
                    )
                };
                let color = if self.delete_data { p.warning } else { p.muted };
                ui.label(RichText::new(note).size(12.5).color(color));
            }
            None => {
                ui.label(
                    RichText::new(format!(
                        "Your data in {} is kept (it isn't hubba's own folder, so hubba \
                         won't delete it).",
                        self.data_dir.display()
                    ))
                    .size(12.5)
                    .color(p.muted),
                );
            }
        }
        ui.add_space(18.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let label = if self.delete_data {
                "Uninstall and delete data"
            } else {
                "Uninstall"
            };
            let button = egui::Button::new(RichText::new(label).color(Color32::WHITE))
                .fill(Color32::from_rgb(0xd9, 0x48, 0x48));
            if ui.add(button).clicked() {
                self.start(ui.ctx());
            }
            if ui.button("Cancel").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

impl eframe::App for UninstallWindow {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let p = self.palette;
        if let Some(r) = self.result.lock().ok().and_then(|mut s| s.take()) {
            self.phase = Phase::Done(r);
        }
        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::same(24)))
            .show(ui, |ui| {
                let title = match self.phase {
                    Phase::Done(_) => "hubba is uninstalled",
                    _ => "Uninstall hubba?",
                };
                ui.label(RichText::new(title).size(20.0).strong());
                ui.add_space(12.0);
                match &self.phase {
                    Phase::Asking => self.asking(ui),
                    Phase::Working(since) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Uninstalling…");
                        });
                        if since.elapsed() > Duration::from_secs(3) {
                            ui.label(
                                RichText::new("Waiting for hubba and Claude Code to finish.")
                                    .size(12.5)
                                    .color(p.muted),
                            );
                        }
                    }
                    Phase::Done(report) => {
                        for (ok, line) in report {
                            let (mark, color) = if *ok {
                                ("✓", p.success)
                            } else {
                                ("!", p.warning)
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(mark).color(color).strong());
                                ui.label(line);
                            });
                        }
                        ui.add_space(18.0);
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if ui.button("Close").clicked() {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                }
            });
    }
}

/// Ask a running hubba window to quit, and wait (a few seconds at most) until it has,
/// so it can't write its data back or keep the program file busy.
pub fn quit_running_window(data_dir: &std::path::Path) {
    use crate::tray::Request;
    if !crate::instance::send(data_dir, Request::Quit) {
        return;
    }
    let until = Instant::now() + Duration::from_secs(5);
    while crate::instance::is_running(data_dir) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    // Let it finish writing and exit after its listener closed.
    std::thread::sleep(Duration::from_millis(300));
}
