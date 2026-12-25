//! A plugin file the person has on their computer: picked under Settings > Plugins >
//! Advanced, or dropped on the window. It leads to the same dialog as one from GitHub (see
//! `manage.rs`), but nobody can say who made it, and there is nowhere to look for updates.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use hubba_core::egui::{self, Align2, FontId, Sense, Stroke, StrokeKind};
use hubba_core::theme::Palette;
use hubba_core::PluginContext;

use crate::{clean, is_plugin_file, runtime};

/// The file's name, to show. Whoever made it chose it.
pub fn name(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    clean::line(&name.to_string_lossy(), 60)
}

/// Why a file can't be added: a title, what to do about it, and the exact reason to pass on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub title: String,
    pub text: String,
    pub reason: Option<String>,
}

impl Problem {
    /// `why`: what [`crate::WasmPlugin::load`] said.
    pub fn new(name: &str, why: String) -> Self {
        let (title, text) = if why.ends_with(runtime::TOO_OLD) {
            (
                format!("{name} needs a newer hubba"),
                "Update hubba under Settings > General, then add the file again.",
            )
        } else {
            (
                format!("{name} is not a working plugin"),
                "Nothing was installed. Ask whoever made it for a new file, and pass this on:",
            )
        };
        Self {
            title,
            text: text.into(),
            reason: Some(clean::line(&why, 300)),
        }
    }

    pub fn not_a_plugin(name: &str) -> Self {
        Self {
            title: format!("{name} is not a plugin"),
            text: "A plugin is one file that ends in .wasm.".into(),
            reason: None,
        }
    }

    pub fn several() -> Self {
        Self {
            title: "One plugin at a time".into(),
            text: "Drop one .wasm file, so you see what each plugin wants before you install it."
                .into(),
            reason: None,
        }
    }
}

/// Let the person pick a file. The answer comes later: `None` if they changed their mind.
pub fn pick(ctx: &PluginContext) -> Receiver<Option<PathBuf>> {
    let (tell, told) = mpsc::channel();
    let ctx = ctx.clone();
    let ask = move || {
        let file = rfd::FileDialog::new()
            .set_title("Add a plugin")
            .add_filter("hubba plugin (.wasm)", &["wasm"])
            .pick_file();
        let _ = tell.send(file);
        ctx.request_repaint();
    };
    // On Linux the picker is another program: waiting for it here would leave the window
    // dead, and the system offering to close it. Elsewhere it belongs to this thread.
    if cfg!(target_os = "linux") {
        let started = std::thread::Builder::new()
            .name("hubba-pick-plugin".into())
            .spawn(ask);
        if let Err(e) = started {
            eprintln!("hubba: can't ask for a file: {e}");
        }
    } else {
        ask();
    }
    told
}

/// Take the files dropped on the window that are plugins, before the page sees them.
/// `all`: the page is about plugins, so any other file is a mistake worth a word.
pub fn take_dropped(ctx: &egui::Context, all: bool) -> Vec<PathBuf> {
    if ctx.input(|i| i.raw.dropped_files.is_empty()) {
        return Vec::new();
    }
    let mut taken = Vec::new();
    ctx.input_mut(|i| {
        i.raw.dropped_files.retain(|f| {
            let ours = all || is_plugin_file(f.path());
            if ours {
                taken.push(f.path().to_path_buf());
            }
            !ours
        });
    });
    taken
}

/// While a plugin file is dragged over the window: say that it can be dropped anywhere.
pub fn drop_hint(ctx: &egui::Context, p: &Palette) {
    let is_plugin = |f: &egui::HoveredFile| f.path.as_deref().is_some_and(is_plugin_file);
    if !ctx.input(|i| i.raw.hovered_files.iter().any(is_plugin)) {
        return;
    }
    // An area of its own, so it also lies over a web page (see `web_page.rs`).
    egui::Area::new(egui::Id::unique("hubba-plugin-drop"))
        .order(egui::Order::Tooltip)
        .fixed_pos(ctx.content_rect().min)
        .interactable(false)
        .show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(ctx.content_rect().size(), Sense::hover());
            ui.painter().rect(
                all,
                0.0,
                p.bg.lerp_to_gamma(p.accent, 0.25).gamma_multiply(0.93),
                Stroke::new(2.0, p.accent),
                StrokeKind::Inside,
            );
            let line = |dy: f32, text: &str, size: f32, color| {
                let at = all.center() + egui::vec2(0.0, dy);
                let font = FontId::proportional(size);
                ui.painter()
                    .text(at, Align2::CENTER_CENTER, text, font, color);
            };
            line(-12.0, "⬇  Drop to add the plugin", p.size.section, p.text);
            line(
                16.0,
                "You see what it wants before anything is installed.",
                p.size.body,
                p.text,
            );
        });
}
