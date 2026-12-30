//! What a theme looks like while hubba is drawn in another one (T-192): an example board
//! ([`ExampleBoard`]), a bit smaller than for real.
//!
//! A theme has its own fonts, and egui has one set for the whole window. So the board is
//! drawn in a small egui of its own, with that theme's fonts, and its triangles are copied
//! into the window. That happens only when something about it changed; other frames show the
//! same triangles again.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use eframe::egui::{self, epaint, pos2, Rect, Stroke, StrokeKind, TextureId, Vec2};
use egui_system_font_provider::SystemFontProvider;
use hubba_core::theme::{self, Palette, Theme};
use hubba_tasks::ExampleBoard;

use crate::glass::{Backdrop, Wanted};

/// How big things are in it, compared to the real board: in a narrow and a wide place.
const SCALE: [f32; 2] = [0.55, 0.7];
const WIDE: f32 = 380.0;
/// Until sizes that depend on the pass before have settled.
const PASSES: usize = 3;

/// The example board in one theme. Everything it uses is freed when it is dropped.
pub struct ThemePreview {
    /// The small egui.
    ctx: egui::Context,
    board: ExampleBoard,
    /// Its picture, no bigger than the preview.
    backdrop: Backdrop,
    theme: &'static str,
    drawn: Option<Drawn>,
    textures: Textures,
}

struct Drawn {
    /// Before it was dressed in glass, and that glass.
    palette: Palette,
    glass: Option<Wanted<'static>>,
    size: Vec2,
    pixels_per_point: f32,
    /// What to paint and the part of it that shows, from the picture's top left corner.
    meshes: Vec<(Rect, epaint::Mesh)>,
}

/// The small egui's textures (its letters), kept in the window's egui.
struct Textures {
    window: Arc<epaint::mutex::RwLock<epaint::TextureManager>>,
    ids: HashMap<TextureId, TextureId>,
}

impl Textures {
    fn take(&mut self, mut delta: egui::TexturesDelta) {
        let mut window = self.window.write();
        for (id, changes) in std::mem::take(&mut delta.set) {
            for change in changes {
                if let Some(id) = self.ids.get(&id) {
                    window.set(*id, change);
                } else {
                    let new = window.alloc("theme-preview".into(), change.image, change.options);
                    self.ids.insert(id, new);
                }
            }
        }
        for id in std::mem::take(&mut delta.free) {
            if let Some(id) = self.ids.remove(&id) {
                window.free(id);
            }
        }
    }
}

impl Drop for Textures {
    fn drop(&mut self) {
        let mut window = self.window.write();
        for id in self.ids.values() {
            window.free(*id);
        }
    }
}

/// For characters like 💬, which the window's egui gets from the system's fonts too. One for
/// every preview: it reads which fonts there are the first time it is asked.
fn system_fonts() -> Arc<SystemFontProvider> {
    static FONTS: OnceLock<Arc<SystemFontProvider>> = OnceLock::new();
    FONTS
        .get_or_init(|| Arc::new(SystemFontProvider::new()))
        .clone()
}

/// Start finding the system's fonts, in the background. Without this the first preview
/// waits for it.
pub fn prepare() {
    system_fonts();
}

impl ThemePreview {
    pub fn new(window: &egui::Context, theme: &Theme) -> Self {
        let ctx = egui::Context::default();
        hubba_core::fonts::install(&ctx, &theme.fonts);
        ctx.add_font_provider(system_fonts());
        Self {
            ctx,
            board: ExampleBoard::default(),
            backdrop: Backdrop::default(),
            theme: theme.id,
            drawn: None,
            textures: Textures {
                window: window.tex_manager(),
                ids: HashMap::new(),
            },
        }
    }

    /// The [`Theme::id`] it was made for: another theme needs a new one, with its fonts.
    pub fn theme(&self) -> &'static str {
        self.theme
    }

    /// Show it, `size` big. `look`: the theme's palette, and the glass to draw it in; `p`: the
    /// window's, for the frame.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        look: (&Palette, Option<Wanted<'static>>),
        size: Vec2,
    ) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, "Preview of the task board")
        });
        if !ui.is_rect_visible(rect) {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let same = |d: &Drawn| {
            d.palette == *look.0
                && d.glass == look.1
                && d.size == size
                && (d.pixels_per_point - ppp).abs() < 0.001
        };
        if !self.drawn.as_ref().is_some_and(same) {
            let largest = ui.input(|i| i.raw.max_texture_side);
            self.draw(look, size, ppp, largest);
        }
        // On a whole pixel, or the letters get blurry.
        let min = pos2((rect.left() * ppp).round(), (rect.top() * ppp).round()) / ppp;
        let painter = ui.painter_at(rect);
        for (clip, mesh) in self.drawn.iter().flat_map(|d| &d.meshes) {
            let mut mesh = mesh.clone();
            mesh.translate(min.to_vec2());
            let seen = clip.translate(min.to_vec2()).intersect(painter.clip_rect());
            painter.with_clip_rect(seen).add(mesh);
        }
        // Round corners: what sticks out is painted over in what is behind it.
        let radius = f32::from(p.corner.card);
        ui.painter().add(theme::round_off(p, rect, radius, p.sheet));
        let line = Stroke::new(1.0, p.line);
        ui.painter()
            .rect_stroke(rect, p.corner.card, line, StrokeKind::Inside);
    }

    fn draw(
        &mut self,
        (plain, glass): (&Palette, Option<Wanted<'static>>),
        size: Vec2,
        ppp: f32,
        max_texture_side: Option<usize>,
    ) {
        let scale = SCALE[usize::from(size.x >= WIDE)];
        let small = ppp * scale;
        let page = Rect::from_min_size(egui::Pos2::ZERO, size / scale);
        let look = match &glass {
            Some(wanted) => self.backdrop.dress(&self.ctx, plain, wanted, page, small),
            None => *plain,
        };
        let mut shapes = Vec::new();
        for pass in 0..PASSES {
            let mut input = egui::RawInput {
                screen_rect: Some(page),
                max_texture_side,
                // Long enough apart for anything that moves to have stopped.
                time: Some(pass as f64 * 2.0),
                ..Default::default()
            };
            let viewport = input.viewports.entry(input.viewport_id).or_default();
            viewport.native_pixels_per_point = Some(small);
            let out = self.ctx.run_ui(input, |ui| {
                look.apply(ui.ctx());
                ui.painter().add(look.page(page));
                self.board.show(ui, &look);
            });
            self.textures.take(out.textures_delta);
            shapes = out.shapes;
        }
        let to_window = |r: Rect| Rect::from_min_max(r.min * scale, r.max * scale);
        let meshes = self.ctx.tessellate(shapes, small).into_iter();
        let meshes = meshes.filter_map(|part| {
            let epaint::Primitive::Mesh(mut mesh) = part.primitive else {
                return None;
            };
            for v in &mut mesh.vertices {
                v.pos *= scale;
            }
            mesh.texture_id = *self.textures.ids.get(&mesh.texture_id)?;
            Some((to_window(part.clip_rect), mesh))
        });
        self.drawn = Some(Drawn {
            palette: *plain,
            glass,
            size,
            pixels_per_point: ppp,
            meshes: meshes.collect(),
        });
    }
}
