//! Pictures in the task detail panel: small thumbnails, paste a screenshot (Ctrl+V or
//! the button), click a thumbnail to see it full size.
//!
//! Decoding and saving pictures is slow for big screenshots, so both happen on background
//! threads; the panel shows "Adding picture…" / a grey box until they are done.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use hubba_core::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, TextureHandle};
use hubba_core::theme::Palette;

use crate::images::Images;
use crate::model::{Image, Task};

/// Thumbnail box (the picture keeps its shape inside it).
const THUMB: egui::Vec2 = egui::vec2(120.0, 80.0);

enum Tex {
    Loading,
    Ready(TextureHandle),
    Missing,
}

/// What a background thread finished.
enum Done {
    Decoded(String, Result<egui::ColorImage, String>),
    Saved(u64, Result<Image, String>),
}

pub struct Pictures {
    textures: HashMap<String, Tex>,
    /// Which task the textures belong to (they are dropped when another task is opened).
    task: Option<u64>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    adding: usize,
    error: Option<String>,
    /// The picture shown full size.
    open: Option<String>,
}

impl Default for Pictures {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            textures: HashMap::new(),
            task: None,
            tx,
            rx,
            adding: 0,
            error: None,
            open: None,
        }
    }
}

impl Pictures {
    /// Finished background work: pictures saved (to attach to their task) and decoded.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<(u64, Image)> {
        let mut added = Vec::new();
        while let Ok(done) = self.rx.try_recv() {
            match done {
                Done::Decoded(id, Ok(img)) => {
                    let tex = ctx.load_texture(format!("task-image-{id}"), img, Default::default());
                    self.textures.insert(id, Tex::Ready(tex));
                }
                Done::Decoded(id, Err(_)) => {
                    self.textures.insert(id, Tex::Missing);
                }
                Done::Saved(task, Ok(img)) => {
                    self.adding = self.adding.saturating_sub(1);
                    added.push((task, img));
                }
                Done::Saved(_, Err(e)) => {
                    self.adding = self.adding.saturating_sub(1);
                    self.error = Some(e);
                }
            }
        }
        added
    }

    /// A picture another device sent may have arrived: try missing ones again.
    pub fn retry_missing(&mut self) {
        self.textures.retain(|_, t| !matches!(t, Tex::Missing));
    }

    /// Save a pasted picture in the background; [`Self::poll`] hands it back.
    fn add(&mut self, ctx: &egui::Context, store: &Images, task: u64, img: Arc<egui::ColorImage>) {
        self.adding += 1;
        self.error = None;
        let (tx, store, ctx) = (self.tx.clone(), store.clone(), ctx.clone());
        std::thread::spawn(move || {
            let [w, h] = img.resolution();
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
            let r = store.save_rgba(w as u32, h as u32, rgba);
            let _ = tx.send(Done::Saved(task, r));
            ctx.request_repaint();
        });
    }

    fn texture(&mut self, ctx: &egui::Context, store: &Images, id: &str) -> Option<&TextureHandle> {
        if !self.textures.contains_key(id) {
            self.textures.insert(id.to_owned(), Tex::Loading);
            let (tx, ctx, id) = (self.tx.clone(), ctx.clone(), id.to_owned());
            let path = store.path(&id);
            std::thread::spawn(move || {
                let r = path
                    .ok_or_else(|| "bad id".to_owned())
                    .and_then(|p| crate::images::decode(&p))
                    .map(|(w, h, px)| {
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px)
                    });
                let _ = tx.send(Done::Decoded(id, r));
                ctx.request_repaint();
            });
        }
        match self.textures.get(id) {
            Some(Tex::Ready(t)) => Some(t),
            _ => None,
        }
    }

    /// The "Pictures" section of the detail panel. Returns a picture the person removed.
    pub fn section(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        store: &Images,
        task: &Task,
    ) -> Option<String> {
        if self.task != Some(task.id) {
            self.task = Some(task.id);
            self.textures.clear();
            self.open = None;
            self.error = None;
        }
        let ctx = ui.ctx().clone();
        // A screenshot pasted anywhere while this task is open (text goes to text fields).
        let pasted: Vec<Arc<egui::ColorImage>> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::PasteImage(img) => Some(img.clone()),
                    _ => None,
                })
                .collect()
        });
        for img in pasted {
            self.add(&ctx, store, task.id, img);
        }

        let mut change = None;
        let pics: Vec<Image> = task.images().cloned().collect();
        if !pics.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for img in &pics {
                    let r = self.thumbnail(ui, p, store, img);
                    if r.clicked() {
                        self.open = Some(img.id.clone());
                    }
                    r.on_hover_text("Click to see it full size. Right-click to remove.")
                        .context_menu(|ui| {
                            if ui.button("Remove picture").clicked() {
                                change = Some(img.id.clone());
                                ui.close();
                            }
                        });
                }
            });
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            if ui
                .button("📋 Paste picture")
                .on_hover_text("Adds the picture on your clipboard, e.g. a screenshot")
                .clicked()
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            let hint = if self.adding > 0 {
                "Adding picture…"
            } else {
                "or press Ctrl+V"
            };
            ui.label(RichText::new(hint).size(12.0).color(p.muted));
        });
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).size(12.0).color(p.warning));
        }

        if let Some(id) = self.open.clone() {
            if let Some(c) = self.viewer(&ctx, p, store, &id) {
                change = Some(c);
            }
        }
        change
    }

    fn thumbnail(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        store: &Images,
        img: &Image,
    ) -> egui::Response {
        let size = fit(egui::vec2(img.w as f32, img.h as f32), THUMB);
        let tex = self.texture(ui.ctx(), store, &img.id).cloned();
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::ZoomIn);
        let radius = CornerRadius::same(6);
        match tex {
            Some(t) => {
                egui::Image::from_texture(&t)
                    .corner_radius(radius)
                    .paint_at(ui, rect);
            }
            None => {
                ui.painter().rect_filled(rect, radius, p.column);
                let text = match self.textures.get(&img.id) {
                    Some(Tex::Missing) => "Not here yet",
                    _ => "…",
                };
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(11.0),
                    p.muted,
                );
            }
        }
        let stroke = if resp.hovered() { p.accent } else { p.line };
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, stroke),
            egui::StrokeKind::Outside,
        );
        resp
    }

    /// The picture full size, over the whole window. Click, Esc or ✕ closes it.
    fn viewer(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        store: &Images,
        id: &str,
    ) -> Option<String> {
        let mut change = None;
        let mut close = false;
        let screen = ctx.content_rect();
        let tex = self.texture(ctx, store, id).cloned();
        let modal = egui::Modal::new(egui::Id::unique("task-image-viewer"))
            .backdrop_color(Color32::from_black_alpha(200))
            .frame(egui::Frame::new())
            .show(ctx, |ui| {
                let room = screen.size() - egui::vec2(80.0, 120.0);
                match &tex {
                    Some(t) => {
                        // Never bigger than the picture itself (stays sharp), never bigger
                        // than the window.
                        let full = t.resolution_vec2() / ctx.pixels_per_point();
                        let size = fit(full, room.min(full));
                        let r = ui.add(
                            egui::Image::from_texture(t)
                                .fit_to_exact_size(size)
                                .sense(Sense::click()),
                        );
                        if r.on_hover_cursor(egui::CursorIcon::ZoomOut).clicked() {
                            close = true;
                        }
                    }
                    None => {
                        ui.label(RichText::new("Loading…").color(Color32::WHITE));
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("✕ Close").clicked() {
                        close = true;
                    }
                    if ui
                        .button(RichText::new("Remove picture").color(p.warning))
                        .clicked()
                    {
                        change = Some(id.to_owned());
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.open = None;
        }
        change
    }
}

/// `size` scaled down (keeping its shape) to fit inside `room`.
fn fit(size: egui::Vec2, room: egui::Vec2) -> egui::Vec2 {
    if size.x <= 0.0 || size.y <= 0.0 {
        return room;
    }
    let s = (room.x / size.x).min(room.y / size.y).min(1.0);
    size * s
}

#[cfg(test)]
mod tests {
    #[test]
    fn fit_keeps_the_shape() {
        let f = super::fit(egui_vec(1920.0, 1080.0), egui_vec(120.0, 80.0));
        assert!((f.x - 120.0).abs() < 0.01 && (f.y - 67.5).abs() < 0.01);
        // Small pictures are not blown up.
        assert_eq!(
            super::fit(egui_vec(50.0, 40.0), egui_vec(120.0, 80.0)),
            egui_vec(50.0, 40.0)
        );
    }

    fn egui_vec(x: f32, y: f32) -> hubba_core::egui::Vec2 {
        hubba_core::egui::vec2(x, y)
    }
}
