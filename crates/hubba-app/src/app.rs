//! The window: sidebar with plugins, global search bar on top, selected plugin in the middle.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Area, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers, Order,
    RichText, Sense, Stroke, TextEdit,
};
use hubba_core::search::Matcher;
use hubba_core::theme::{hex, Palette};
use hubba_core::{JsonStore, Plugin, PluginContext};

const ACCENTS: [(u32, &str); 4] = [
    (0x5b6cff, "Indigo"),
    (0x0ea5a4, "Teal"),
    (0xe8734a, "Orange"),
    (0xa855f7, "Purple"),
];

/// App-wide settings, saved in `<data>/settings.json`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(default)]
struct Settings {
    dark: bool,
    accent: u32,
    last_plugin: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true,
            accent: ACCENTS[0].0,
            last_plugin: String::new(),
        }
    }
}

struct Hit {
    plugin: usize,
    item_id: String,
    title: String,
    subtitle: String,
}

pub struct HubApp {
    plugins: Vec<Box<dyn Plugin>>,
    selected: usize,
    settings: JsonStore<Settings>,
    query: String,
    hits: Vec<Hit>,
    hits_for: Option<String>,
    highlighted: usize,
    last_refresh: Instant,
    applied_palette: Option<Palette>,
}

pub fn run(ctx: PluginContext) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("hubba")
            .with_app_id("hubba")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "hubba",
        options,
        Box::new(move |_cc| Ok(Box::new(HubApp::new(ctx)))),
    )
}

impl HubApp {
    fn new(ctx: PluginContext) -> Self {
        let plugins = crate::plugins::all(&ctx);
        let settings: JsonStore<Settings> = JsonStore::open(ctx.data_dir().join("settings.json"));
        let selected = plugins
            .iter()
            .position(|p| p.id() == settings.get().last_plugin)
            .unwrap_or(0);
        Self {
            plugins,
            selected,
            settings,
            query: String::new(),
            hits: Vec::new(),
            hits_for: None,
            highlighted: 0,
            last_refresh: Instant::now(),
            applied_palette: None,
        }
    }

    fn palette(&self) -> Palette {
        let s = self.settings.get();
        if s.dark {
            Palette::dark(hex(s.accent))
        } else {
            Palette::light(hex(s.accent))
        }
    }

    fn select(&mut self, i: usize) {
        self.selected = i;
        let id = self.plugins[i].id().to_owned();
        if self.settings.get().last_plugin != id {
            self.settings.update(|s| s.last_plugin = id);
        }
    }

    fn update_hits(&mut self) {
        if self.hits_for.as_deref() == Some(self.query.as_str()) {
            return;
        }
        self.hits_for = Some(self.query.clone());
        self.highlighted = 0;
        let m = Matcher::new(&self.query);
        let mut scored: Vec<(i32, Hit)> = Vec::new();
        for (pi, p) in self.plugins.iter().enumerate() {
            // The plugin itself is findable by name ("tasks" opens the board).
            if let Some(s) = m.score_text(p.name()) {
                scored.push((
                    s + 50,
                    Hit {
                        plugin: pi,
                        item_id: String::new(),
                        title: p.name().into(),
                        subtitle: "Open plugin".into(),
                    },
                ));
            }
            for it in p.search_items() {
                if let Some(s) = m.score_item(&it) {
                    scored.push((
                        s,
                        Hit {
                            plugin: pi,
                            item_id: it.id,
                            title: it.title,
                            subtitle: it.subtitle,
                        },
                    ));
                }
            }
        }
        scored.sort_by_key(|h| std::cmp::Reverse(h.0));
        self.hits = scored.into_iter().take(12).map(|(_, h)| h).collect();
    }

    fn open_hit(&mut self, i: usize) {
        let Some(hit) = self.hits.get(i) else { return };
        let (plugin, item) = (hit.plugin, hit.item_id.clone());
        self.select(plugin);
        if !item.is_empty() {
            self.plugins[plugin].open_item(&item);
        }
        self.query.clear();
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(8), p.accent);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "h",
                egui::FontId::proportional(16.0),
                Color32::WHITE,
            );
            ui.label(RichText::new("hubba").size(17.0).strong());
        });
        ui.add_space(18.0);
        ui.label(RichText::new("PLUGINS").size(11.0).strong().color(p.muted));
        ui.add_space(2.0);

        let mut clicked = None;
        for (i, plugin) in self.plugins.iter().enumerate() {
            let on = i == self.selected;
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), Sense::click());
            let bg = if on {
                p.chip
            } else if resp.hovered() {
                p.chip.gamma_multiply(0.6)
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
            let fg = if on { p.text } else { p.muted };
            let left = rect.left_center() + egui::vec2(12.0, 0.0);
            ui.painter().text(
                left,
                egui::Align2::LEFT_CENTER,
                plugin.icon(),
                egui::FontId::proportional(16.0),
                fg,
            );
            ui.painter().text(
                left + egui::vec2(26.0, 0.0),
                egui::Align2::LEFT_CENTER,
                plugin.name(),
                egui::FontId::proportional(14.0),
                fg,
            );
            if let Some(b) = plugin.badge() {
                ui.painter().text(
                    rect.right_center() - egui::vec2(12.0, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    b,
                    egui::FontId::proportional(12.0),
                    p.muted,
                );
            }
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                clicked = Some(i);
            }
        }
        if let Some(i) = clicked {
            self.select(i);
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let dark = self.settings.get().dark;
                if ui
                    .button(if dark { "☀ Light" } else { "🌙 Dark" })
                    .on_hover_text("Switch theme")
                    .clicked()
                {
                    self.settings.update(|s| s.dark = !dark);
                }
                for (c, name) in ACCENTS {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                    let on = self.settings.get().accent == c;
                    ui.painter()
                        .circle_filled(r.center(), if on { 8.0 } else { 6.0 }, hex(c));
                    if on {
                        ui.painter()
                            .circle_stroke(r.center(), 9.5, Stroke::new(1.5, p.text));
                    }
                    if resp.on_hover_text(name).clicked() {
                        self.settings.update(|s| s.accent = c);
                    }
                }
            });
        });
    }

    fn search_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let search_id = Id::unique("hubba-global-search");
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            ui.memory_mut(|m| m.request_focus(search_id));
        }
        let focused = ui.memory(|m| m.has_focus(search_id));
        if focused && !self.hits.is_empty() {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                self.highlighted = (self.highlighted + 1).min(self.hits.len() - 1);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                self.highlighted = self.highlighted.saturating_sub(1);
            }
        }

        let shortcut = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl K"
        };
        let resp = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(search_id)
                .hint_text(format!("Search everything…   ({shortcut})"))
                .desired_width(ui.available_width().min(560.0))
                .margin(Margin::symmetric(12, 9)),
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.query.clear();
        }
        self.update_hits();

        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.hits.is_empty() {
            self.open_hit(self.highlighted);
            return;
        }
        if self.query.trim().is_empty() {
            return;
        }

        // Results drop-down under the search box.
        let mut open = None;
        Area::new(Id::unique("hubba-search-results"))
            .order(Order::Foreground)
            .fixed_pos(resp.rect.left_bottom() + egui::vec2(0.0, 6.0))
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style())
                    .fill(p.panel)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(resp.rect.width());
                        if self.hits.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("  Nothing found").color(p.muted));
                            ui.add_space(4.0);
                        }
                        for (i, h) in self.hits.iter().enumerate() {
                            let (rect, r) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 40.0),
                                Sense::click(),
                            );
                            if i == self.highlighted || r.hovered() {
                                ui.painter()
                                    .rect_filled(rect, CornerRadius::same(8), p.chip);
                            }
                            let left = rect.left_center() + egui::vec2(10.0, 0.0);
                            ui.painter().text(
                                left,
                                egui::Align2::LEFT_CENTER,
                                self.plugins[h.plugin].icon(),
                                egui::FontId::proportional(14.0),
                                p.muted,
                            );
                            ui.painter().text(
                                left + egui::vec2(24.0, 0.0),
                                egui::Align2::LEFT_CENTER,
                                &h.title,
                                egui::FontId::proportional(14.0),
                                p.text,
                            );
                            let sub = format!("{} · {}", self.plugins[h.plugin].name(), h.subtitle);
                            ui.painter().text(
                                rect.right_center() - egui::vec2(10.0, 0.0),
                                egui::Align2::RIGHT_CENTER,
                                sub,
                                egui::FontId::proportional(12.0),
                                p.muted,
                            );
                            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                open = Some(i);
                            }
                        }
                    });
            });
        if let Some(i) = open {
            self.open_hit(i);
        }
    }
}

impl eframe::App for HubApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let p = self.palette();
        if self.applied_palette != Some(p) {
            p.apply(ui.ctx());
            self.applied_palette = Some(p);
        }

        // Pick up changes made outside the window (agents via MCP, future sync).
        if self.last_refresh.elapsed() >= Duration::from_secs(1) {
            for plugin in &mut self.plugins {
                plugin.refresh();
            }
            self.settings.reload_if_changed();
            self.hits_for = None;
            self.last_refresh = Instant::now();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        egui::Panel::left("hubba-sidebar")
            .resizable(false)
            .exact_size(232.0)
            .frame(
                Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(Margin::same(14))
                    .stroke(Stroke::new(1.0, p.line)),
            )
            .show(ui, |ui| self.sidebar(ui, &p));

        egui::Panel::top("hubba-topbar")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::symmetric(24, 14))
                    .stroke(Stroke::new(1.0, p.line)),
            )
            .show(ui, |ui| ui.horizontal(|ui| self.search_bar(ui, &p)));

        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(p.bg))
            .show(ui, |ui| {
                if let Some(plugin) = self.plugins.get_mut(self.selected) {
                    plugin.ui(ui);
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label("No plugins yet. See AGENTS.md to add one.")
                    });
                }
            });
    }
}
