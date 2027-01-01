//! Pictures in the task detail panel: small thumbnails, paste a screenshot (Ctrl+V or
//! the button), click a thumbnail to see it full size.
//!
//! Decoding and saving pictures is slow for big screenshots, so both happen on background
//! threads; the panel shows "Adding picture…" / a grey box until they are done.
//!
//! Memory (T-74): a screenshot is ~15 MB of pixels once decoded, so thumbnails are made
//! small ([`THUMB_PX`]), the full picture is only decoded while it is shown full size, and
//! everything is let go when no task is open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use hubba_core::egui::{self, Color32, RichText, Sense, Stroke, TextureHandle};
use hubba_core::signs;
use hubba_core::theme::{self, soft, Palette, ThemedText};

use crate::images::{Images, Rings, EDGE, EDGE_SEEN, RING};
use crate::model::{Image, Task};

/// Thumbnail box (the picture keeps its shape inside it).
const THUMB: egui::Vec2 = egui::vec2(120.0, 80.0);
/// Thumbnails are decoded at most this big, in pixels: twice the box, so they stay
/// sharp on screens scaled up to 200 %.
const THUMB_PX: (u32, u32) = (240, 160);

/// A texture: the picture's id, and whether it is the full-size one.
type Key = (String, bool);

enum Tex {
    Loading,
    Ready(TextureHandle),
    Missing,
}

/// What a background thread finished.
enum Done {
    Decoded(Key, Result<egui::ColorImage, String>),
    Saved(u64, Result<Image, String>),
}

/// What the person did with a task's pictures.
pub enum Did {
    Remove(String),
    /// Drew on one: on to their answer.
    Drew,
}

pub struct Pictures {
    textures: HashMap<Key, Tex>,
    /// Which task the textures belong to (they are dropped when another task is opened).
    task: Option<u64>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    adding: usize,
    error: Option<String>,
    /// The picture shown full size.
    open: Option<String>,
    /// What is being drawn on it (T-257): the points of each line, as parts of its size.
    rings: Vec<Vec<[f32; 2]>>,
    /// "Paste picture" was pressed in this frame; what was on the clipboard comes with a
    /// later one.
    asked: Option<u64>,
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
            rings: Vec::new(),
            asked: None,
        }
    }
}

impl Pictures {
    /// Finished background work: pictures saved (to attach to their task) and decoded.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<(u64, Image)> {
        let mut added = Vec::new();
        while let Ok(done) = self.rx.try_recv() {
            match done {
                // Only if still wanted: another task may have been opened meanwhile.
                Done::Decoded(key, r) if matches!(self.textures.get(&key), Some(Tex::Loading)) => {
                    let tex = match r {
                        Ok(img) => {
                            let name = format!(
                                "task-image-{}{}",
                                key.0,
                                if key.1 { "" } else { "-thumb" }
                            );
                            Tex::Ready(ctx.load_texture(name, img, egui::TextureOptions::default()))
                        }
                        Err(_) => Tex::Missing,
                    };
                    self.textures.insert(key, tex);
                }
                Done::Decoded(..) => {}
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

    /// "Paste picture" was pressed, and there was no picture to paste. Asked every frame.
    pub fn nothing_to_paste(&mut self, ctx: &egui::Context) -> bool {
        let Some(at) = self.asked else { return false };
        if ctx.cumulative_frame_nr() <= at {
            return false;
        }
        self.asked = None;
        !picture_arrives(ctx)
    }

    #[cfg(test)]
    pub fn look_at(&mut self, id: &str) {
        self.open = Some(id.to_owned());
    }

    #[cfg(test)]
    pub fn is_shown(&self, id: &str) -> bool {
        self.open.as_deref() == Some(id)
            && matches!(
                self.textures.get(&(id.to_owned(), true)),
                Some(Tex::Ready(_))
            )
    }

    #[cfg(test)]
    pub fn drawn(&self) -> bool {
        !self.rings.is_empty()
    }

    /// A picture another device sent may have arrived: try missing ones again.
    pub fn retry_missing(&mut self) {
        self.textures.retain(|_, t| !matches!(t, Tex::Missing));
    }

    /// No task is open: let go of every picture.
    pub fn forget(&mut self) {
        if self.task.is_some() {
            self.task = None;
            self.textures.clear();
            self.open = None;
            self.error = None;
        }
    }

    /// Save a picture in the background; [`Self::poll`] hands it back.
    fn add(
        &mut self,
        ctx: &egui::Context,
        store: &Images,
        task: u64,
        save: impl FnOnce(&Images) -> Result<Image, String> + Send + 'static,
    ) {
        self.adding += 1;
        self.error = None;
        let (tx, store, ctx) = (self.tx.clone(), store.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Done::Saved(task, save(&store)));
            ctx.request_repaint();
        });
    }

    /// The picture as a thumbnail, or full size. Decoded in the background the first time.
    fn texture(
        &mut self,
        ctx: &egui::Context,
        store: &Images,
        id: &str,
        full: bool,
    ) -> Option<&TextureHandle> {
        let key = (id.to_owned(), full);
        if !self.textures.contains_key(&key) {
            self.textures.insert(key.clone(), Tex::Loading);
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            let path = store.path(id);
            // The graphics card can't take more: a screenshot of a whole long web page
            // would crash hubba.
            let side = ctx.input(|i| i.max_texture_side) as u32;
            std::thread::spawn(move || {
                let fit = if key.1 { (side, side) } else { THUMB_PX };
                let r = path
                    .ok_or_else(|| "bad id".to_owned())
                    .and_then(|p| crate::images::decode(&p, fit))
                    .map(|(w, h, px)| {
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px)
                    });
                let _ = tx.send(Done::Decoded(key, r));
                ctx.request_repaint();
            });
        }
        match self.textures.get(&(id.to_owned(), full)) {
            Some(Tex::Ready(t)) => Some(t),
            _ => None,
        }
    }

    /// The "Pictures" section of the detail panel.
    pub fn section(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        store: &Images,
        task: &Task,
    ) -> Option<Did> {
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
            self.add(&ctx, store, task.id, move |store| save_pasted(store, &img));
        }
        // Picture files dropped anywhere on the page while this task is open.
        for path in dropped(&ctx) {
            self.add(&ctx, store, task.id, move |store| save_file(store, &path));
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
                        self.rings.clear();
                    }
                    r.on_hover_text("Click to see it full size. Right-click to remove.")
                        .context_menu(|ui| {
                            if ui.button("Remove picture").clicked() {
                                change = Some(Did::Remove(img.id.clone()));
                                ui.close();
                            }
                        });
                }
            });
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            let paste = theme::quiet(ui, p.detail.panel, |ui| {
                ui.button(RichText::new(format!("{} Paste picture", signs::CLIPBOARD)).button(p))
            });
            if paste
                .on_hover_text("Adds the picture on your clipboard, e.g. a screenshot")
                .clicked()
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                self.asked = Some(ctx.cumulative_frame_nr());
                ctx.request_repaint();
            }
            let hint = if self.adding > 0 {
                "Adding picture…"
            } else {
                "or press Ctrl+V, or drop a picture here"
            };
            let hint = RichText::new(hint)
                .size(p.size.small)
                .color(soft(p.muted, p.detail.panel));
            ui.add(egui::Label::new(hint).wrap());
        });
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).size(p.size.small).color(p.warning));
        }

        if let Some(id) = self.open.clone() {
            if let Some(c) = self.viewer(&ctx, p, store, task, &id) {
                change = Some(c);
            }
        }
        // The full-size picture is only kept while it is shown.
        let open = self.open.clone();
        self.textures
            .retain(|(id, full), _| !*full || open.as_ref() == Some(id));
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
        let tex = self.texture(ui.ctx(), store, &img.id, false).cloned();
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::ZoomIn);
        let radius = p.corner.small;
        match tex {
            Some(t) => {
                egui::Image::from_texture(&t)
                    .corner_radius(radius)
                    .paint_at(ui, rect);
            }
            None => {
                ui.painter().rect_filled(rect, radius, p.column);
                let text = match self.textures.get(&(img.id.clone(), false)) {
                    Some(Tex::Missing) => "Not here yet",
                    _ => "…",
                };
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(p.size.label),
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

    /// The picture full size, over the whole window. Click, Esc or ✕ closes it. Dragging
    /// draws on it, to show an AI what is meant (T-257).
    fn viewer(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        store: &Images,
        task: &Task,
        id: &str,
    ) -> Option<Did> {
        /// How thick the line is.
        const LINE: f32 = 4.0;
        let mut change = None;
        let mut keep = None;
        let mut close = false;
        let screen = ctx.content_rect();
        let tex = self.texture(ctx, store, id, true).cloned();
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
                                .sense(Sense::click_and_drag()),
                        );
                        draw_on(&r, &mut self.rings);
                        let [red, green, blue] = RING;
                        let line = Stroke::new(LINE, Color32::from_rgb(red, green, blue));
                        show_rings(ui.painter(), r.rect, &self.rings, line);
                        let drawn = !self.rings.is_empty();
                        keep = drawn.then_some(LINE / r.rect.width().max(1.0));
                        let cursor = if drawn || r.dragged() {
                            egui::CursorIcon::Crosshair
                        } else {
                            egui::CursorIcon::ZoomOut
                        };
                        // What is drawn isn't lost by a click beside it.
                        if r.on_hover_cursor(cursor).clicked() && !drawn {
                            close = true;
                        }
                    }
                    None => {
                        ui.label(RichText::new("Loading…").color(Color32::WHITE));
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(thick) = keep {
                        let text = if task.waiting().is_some() {
                            "Answer with this"
                        } else {
                            "Save on the task"
                        };
                        if theme::main_button(ui, p, text).clicked() {
                            let rings = Rings {
                                lines: std::mem::take(&mut self.rings),
                                thick,
                            };
                            let of = id.to_owned();
                            self.add(ctx, store, task.id, move |s| s.save_ringed(&of, &rings));
                            change = Some(Did::Drew);
                            close = true;
                        }
                        if ui.button("Draw again").clicked() {
                            self.rings.clear();
                        }
                        return;
                    }
                    if ui.button("✕ Close").clicked() {
                        close = true;
                    }
                    if ui
                        .button(RichText::new("Remove picture").color(p.danger))
                        .clicked()
                    {
                        change = Some(Did::Remove(id.to_owned()));
                        close = true;
                    }
                    if tex.is_some() {
                        let hint = RichText::new("Draw on the picture to show what you mean");
                        ui.label(hint.size(p.size.note).color(Color32::from_white_alpha(190)));
                    }
                });
            });
        if close {
            self.open = None;
        } else if modal.should_close() {
            // Esc takes away what was drawn first, and then the picture. A click beside the
            // picture leaves the drawing alone.
            if self.rings.is_empty() {
                self.open = None;
            } else if !modal.backdrop_response.clicked() {
                self.rings.clear();
            }
        }
        change
    }
}

/// The mouse draws on the picture `r`: a line for each time it is pressed.
fn draw_on(r: &egui::Response, rings: &mut Vec<Vec<[f32; 2]>>) {
    /// Closer points than this (on the screen) make no difference.
    const STEP: f32 = 2.0;
    let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged()) else {
        return;
    };
    let part = |at: egui::Pos2| {
        let part = (at - r.rect.min) / r.rect.size();
        [part.x.clamp(0.0, 1.0), part.y.clamp(0.0, 1.0)]
    };
    if r.drag_started() {
        // From where it was pressed: a drag only counts as one a few points later.
        let from = r.ctx.input(|i| i.pointer.press_origin()).unwrap_or(at);
        rings.push(vec![part(from)]);
    }
    let Some(line) = rings.last_mut() else { return };
    let mut add = |at: egui::Pos2| {
        let last = line.last().map(|l| on_screen(r.rect, *l));
        if last.is_none_or(|l| l.distance(at) >= STEP) {
            line.push(part(at));
        }
    };
    // All the ways the mouse took since the last frame, or a fast ring gets corners.
    r.ctx.input(|i| {
        for e in &i.events {
            if let egui::Event::PointerMoved(at) = e {
                add(*at);
            }
        }
    });
    add(at);
}

fn on_screen(picture: egui::Rect, [x, y]: [f32; 2]) -> egui::Pos2 {
    picture.min + egui::vec2(x, y) * picture.size()
}

/// The same as [`Rings`] draws on the copy.
fn show_rings(painter: &egui::Painter, picture: egui::Rect, rings: &[Vec<[f32; 2]>], line: Stroke) {
    let edge = Color32::WHITE.gamma_multiply(EDGE_SEEN);
    for stroke in [Stroke::new(line.width * EDGE, edge), line] {
        for ring in rings {
            let points: Vec<_> = ring.iter().map(|p| on_screen(picture, *p)).collect();
            let ends = [points.first(), points.last()];
            for end in ends
                .into_iter()
                .flatten()
                .filter(|_| stroke.color.is_opaque())
            {
                painter.circle_filled(*end, stroke.width / 2.0, stroke.color);
            }
            painter.add(egui::Shape::line(points, stroke));
        }
    }
}

/// Files dropped on the window in this frame.
fn dropped(ctx: &egui::Context) -> Vec<PathBuf> {
    ctx.input(|i| {
        let files = i.raw.dropped_files.iter();
        files.map(|f| f.path().to_path_buf()).collect()
    })
}

/// Is a picture being pasted, or a file dropped, in this frame?
pub fn picture_arrives(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        !i.raw.dropped_files.is_empty()
            || i.events
                .iter()
                .any(|e| matches!(e, egui::Event::PasteImage(_)))
    })
}

fn save_pasted(store: &Images, img: &egui::ColorImage) -> Result<Image, String> {
    let [w, h] = img.resolution();
    let rgba: Vec<u8> = img.pixels().iter().flat_map(Color32::to_array).collect();
    store.save_rgba(w as u32, h as u32, rgba)
}

/// Biggest picture file read: far above any photo, so a dropped film is refused at once.
const MAX_FILE: u64 = 64 * 1024 * 1024;

fn save_file(store: &Images, path: &Path) -> Result<Image, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let unknown = || format!("{name} isn't a PNG or JPEG picture");
    let meta = std::fs::metadata(path).map_err(|e| format!("Can't read {name}: {e}"))?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(unknown());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Can't read {name}: {e}"))?;
    store.save_encoded(&bytes).map_err(|_| unknown())
}

/// While files are dragged over the window: `panel` (the open task) shows that they can
/// be dropped, like a card on the Devices page.
pub fn drop_hint(ui: &egui::Ui, p: &Palette, panel: egui::Rect) {
    if ui.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let painter = ui.painter();
    let radius = p.corner.card;
    painter.rect(
        panel,
        radius,
        p.bg.lerp_to_gamma(p.accent, 0.25).gamma_multiply(0.93),
        Stroke::new(2.0, p.accent),
        egui::StrokeKind::Inside,
    );
    painter.text(
        panel.center(),
        egui::Align2::CENTER_CENTER,
        "⬇  Drop to add the picture",
        egui::FontId::proportional(p.size.group),
        p.text,
    );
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
    fn dropped_files_must_be_pictures() {
        let dir = std::env::temp_dir().join(format!("hubba-drop-{}", std::process::id()));
        let store = crate::images::Images::new(dir.join("images"));
        let png = store.save_rgba(3, 2, vec![200; 24]).unwrap();
        let from = store.path(&png.id).unwrap();
        assert_eq!(super::save_file(&store, &from).unwrap().id, png.id);
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hello").unwrap();
        let e = super::save_file(&store, &text).unwrap_err();
        assert_eq!(e, "notes.txt isn't a PNG or JPEG picture");
        assert!(super::save_file(&store, &dir).is_err(), "a folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Clicking such a picture closed hubba: no graphics card takes a side that long.
    #[test]
    fn a_very_tall_picture_can_be_shown_full_size() {
        let dir = std::env::temp_dir().join(format!("hubba-tall-{}", std::process::id()));
        let store = crate::images::Images::new(&dir);
        let img = store.save_rgba(4, 5000, vec![200; 4 * 4 * 5000]).unwrap();
        let ctx = hubba_core::egui::Context::default();
        let most = ctx.input(|i| i.max_texture_side);
        assert!(most < 5000);
        let mut pics = super::Pictures::default();
        let shown = loop {
            pics.poll(&ctx);
            if let Some(t) = pics.texture(&ctx, &store, &img.id, true) {
                break t.resolution();
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert_eq!(shown[1], most);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
