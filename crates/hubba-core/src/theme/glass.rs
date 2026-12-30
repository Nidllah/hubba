//! Glass: a theme's picture behind the page, and cards, columns and panels that let its
//! colours through as if they were frosted glass (T-260).
//!
//! Nothing is blurred while hubba draws. The picture is blurred **once**, into a small
//! texture ([`Glass::frost`], made by the app), and every pane shows its own piece of that
//! one: from top to bottom a thin edge of light, a film in the theme's colour, and the
//! frosted picture. So a pane costs two rectangles more than a card without glass.
//!
//! In a plugin nothing is needed for it: [`super::card`] and [`super::group`] are glass where
//! the theme is. For a frame of your own that lies on the page, show it with [`pane`] instead
//! of `Frame::show`. What lies on *top* of the page (dialogs, menus, notices) stays solid:
//! fill it with [`Palette::panel`].

use egui::epaint::{tessellator::path, PathShape, PathStroke, RectShape, RoundedRect};
use egui::{vec2, Color32, CornerRadius, Frame, InnerResponse, Rect, Shape, Ui};

use super::look::{Details, Palette};
use super::style::{ColumnHead, SideEdge};

/// What a theme brings to be drawn in glass.
#[derive(Clone, Copy, Debug)]
pub struct GlassLook {
    /// The picture behind the page: a JPEG, 2560x1440.
    pub picture: &'static [u8],
    /// The same, 320x180, for the theme's tile in Settings.
    pub small: &'static [u8],
    /// The film on a card.
    pub card: Color32,
    /// The film on the sidebar and, in a dark theme, on the columns and the task panel.
    pub side: Color32,
    /// The film on the open task's card, and how much it covers when the glass is all
    /// frosted and all clear.
    pub open: Color32,
    pub open_cover: [f32; 2],
    /// How much lighter than the picture the glass is when it is all clear.
    pub lift: f32,
}

/// How a person wants a theme's glass. From 0 to 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlassAmount {
    /// How much of the picture shows: hidden to full.
    pub background: u8,
    /// Frosted to clear.
    pub glass: u8,
}

impl Default for GlassAmount {
    fn default() -> Self {
        Self {
            background: 100,
            glass: 65,
        }
    }
}

/// The glass there is to draw with, in [`Palette::glass`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub picture: egui::TextureId,
    pub frost: egui::TextureId,
    /// Where on the screen both of them are: they cover the window, and stick out on two
    /// sides of it.
    pub area: Rect,
    /// Painted over the picture, for who wants less of it.
    pub veil: Color32,
}

impl Glass {
    /// Where a picture this wide for its height lies, to cover the window.
    pub fn cover(window: Rect, aspect: f32) -> Rect {
        let width = window.width().max(window.height() * aspect);
        Rect::from_center_size(window.center(), vec2(width, width / aspect))
    }

    fn uv(&self, rect: Rect) -> Rect {
        let part = |at: egui::Pos2| ((at - self.area.min) / self.area.size()).to_pos2();
        Rect::from_min_max(part(rect.min), part(rect.max))
    }

    fn frosted(&self, rect: Rect, corner: impl Into<CornerRadius>) -> Shape {
        RectShape::filled(rect, corner, Color32::WHITE)
            .with_texture(self.frost, self.uv(rect))
            .into()
    }
}

/// `from` at 0 and `to` at 1.
fn mix(from: f32, to: f32, at: f32) -> f32 {
    from + (to - from) * at
}

fn film(color: Color32, cover: f32) -> Color32 {
    let alpha = (cover.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn white(cover: f32) -> Color32 {
    film(Color32::WHITE, cover)
}

impl GlassLook {
    /// How much lighter and how much stronger in colour the frosted picture is than the
    /// picture itself.
    pub fn light(&self, dark: bool, amount: GlassAmount) -> (f32, f32) {
        let clear = f32::from(amount.glass.min(100)) / 100.0;
        if dark {
            (mix(1.05, self.lift, clear), mix(1.0, 1.15, clear))
        } else {
            (1.0, mix(1.05, 1.35, clear))
        }
    }

    /// How far the picture is blurred, as a part of its width.
    pub fn blur(amount: GlassAmount) -> f32 {
        let clear = f32::from(amount.glass.min(100)) / 100.0;
        mix(44.0, 9.0, clear) / 1600.0
    }
}

impl Palette {
    /// The same look in glass: what lies on the page gets a see-through colour, and a little
    /// less is toned down, since a picture behind grey text makes it harder to read.
    pub fn in_glass(self, look: &GlassLook, amount: GlassAmount, glass: Glass) -> Self {
        let clear = f32::from(amount.glass.min(100)) / 100.0;
        let cover = |frosted, clearest| mix(frosted, clearest, clear);
        let mut p = self;
        p.glass = Some(glass);
        p.detail = louder(self.detail);

        let open = cover(look.open_cover[0], look.open_cover[1]);
        p.board.card_selected = film(look.open, open);
        p.board.card_selected_hover = film(look.open, open + 0.1);
        if self.dark {
            let card = cover(0.93, 0.26);
            p.sheet = film(look.card, card);
            p.board.card = p.sheet;
            p.board.card_done = p.sheet;
            let lighter = look.card.lerp_to_gamma(Color32::WHITE, 0.14);
            p.board.card_hover = film(lighter, card + 0.12);
            p.board.columns = [film(look.side, cover(0.55, 0.06)); 3];
            p.column = film(look.side, cover(0.75, 0.3));
            p.side = film(look.side, cover(0.9, 0.34));
            p.sidebar_film = film(look.side, cover(0.92, 0.3));
            let field = Color32::from_black_alpha(66);
            (p.field, p.search) = (field, field);
            p.board.new_task = field;
            // Covers more than a card does: a button can lie on the picture itself.
            p.button = film(look.card.lerp_to_gamma(Color32::WHITE, 0.1), 0.62);
            p.hover = film(look.card.lerp_to_gamma(Color32::WHITE, 0.25), 0.8);
            p.chip = white(0.08);
            p.note.fill = [white(0.075); 2];
            p.line = white(0.17);
            if self.outline != Color32::TRANSPARENT {
                p.outline = white(0.14);
            }
            p.muted = self.muted.lerp_to_gamma(self.text, 0.15);
        } else {
            let card = cover(0.95, 0.34);
            p.sheet = film(look.card, card);
            p.board.card = p.sheet;
            p.board.card_done = p.sheet;
            p.board.card_hover = film(look.card, card + 0.2);
            p.board.columns = [film(look.card, cover(0.5, 0.08)); 3];
            p.column = film(self.column, cover(0.8, 0.45));
            p.side = film(look.card, cover(0.92, 0.46));
            p.sidebar_film = film(look.side, cover(0.94, 0.42));
            let field = white(0.5);
            (p.field, p.search, p.board.new_task) = (field, field, field);
            p.button = self.button.gamma_multiply(0.75);
            p.chip = self.chip.gamma_multiply(0.7);
            p.hover = self.hover.gamma_multiply(0.85);
            p.note.fill = self.note.fill.map(|c| c.gamma_multiply(0.65));
            p.muted = self.muted.lerp_to_gamma(self.text, 0.2);
        }
        if self.label == self.muted {
            p.label = p.muted;
        }
        if self.style.done_unboxed {
            p.board.card_done = Color32::TRANSPARENT;
        }
        // The edge of light instead of a line, except where lines are what the theme is about.
        if self.style.hard_shadow.is_none() {
            p.sheet_line = Color32::TRANSPARENT;
            p.board.card_line = Color32::TRANSPARENT;
            p.board.line = Color32::TRANSPARENT;
        }
        let band = if self.dark { white(0.05) } else { white(0.3) };
        p.style.column = match self.style.column {
            ColumnHead::Bar { line, .. } => ColumnHead::Bar { fill: band, line },
            ColumnHead::Band { line, .. } => ColumnHead::Band { fill: band, line },
            other => other,
        };
        if let SideEdge::Book(fill) = self.style.side {
            p.style.side = SideEdge::Book(fill.gamma_multiply(0.55));
        }
        p
    }

    /// The film on the sidebar, drawn over its frosted glass.
    pub fn sidebar_fill(&self) -> Color32 {
        self.sidebar_film
    }

    /// A pane that lies on the page: `frame`'s shadow, fill and line around `rect`, on frosted
    /// glass if the theme is drawn in that. `rect` is the frame without its outer margin.
    pub fn pane(&self, frame: &Frame, rect: Rect) -> Shape {
        let own = RectShape::new(
            rect,
            frame.corner_radius,
            frame.fill,
            frame.stroke,
            egui::StrokeKind::Inside,
        );
        let Some(glass) = self.glass.filter(|_| frame.fill != Color32::TRANSPARENT) else {
            return with_shadow(frame, rect, None, own.into());
        };
        let frost = Some(glass.frosted(rect, frame.corner_radius));
        if frame.stroke.color == Color32::TRANSPARENT {
            let edge = light_edge(rect, frame.corner_radius, self.dark);
            return with_shadow(frame, rect, frost, Shape::Vec(vec![own.into(), edge]));
        }
        with_shadow(frame, rect, frost, own.into())
    }

    /// Frosted glass and nothing else, behind something that brings its own film (a field on
    /// the page). Nothing in a theme without glass.
    pub fn frost(&self, rect: Rect, corner: impl Into<CornerRadius>) -> Shape {
        self.glass
            .map_or(Shape::Noop, |glass| glass.frosted(rect, corner))
    }

    /// Frosted glass with a film over it and nothing else, for a panel along the window's edge.
    pub fn panel_back(&self, rect: Rect, corner: CornerRadius, fill: Color32) -> Shape {
        self.pane(
            &Frame::new()
                .fill(fill)
                .corner_radius(corner)
                .stroke((1.0, fill)),
            rect,
        )
    }

    /// Makes what is drawn already disappear into a pane with this `fill`, more and more from
    /// the top of `rect` to its bottom.
    pub fn fade(&self, rect: Rect, fill: Color32) -> Shape {
        let cover = fade_mesh(rect, fill, None);
        match self.glass {
            None => cover,
            Some(glass) => {
                let frost = fade_mesh(rect, Color32::WHITE, Some((glass.frost, glass.uv(rect))));
                Shape::Vec(vec![frost, cover])
            }
        }
    }

    /// What is behind the whole page: the picture, or one colour. Paint it before the panels.
    pub fn page(&self, window: Rect) -> Shape {
        let Some(glass) = self.glass else {
            return Shape::rect_filled(window, 0, self.bg);
        };
        let picture = Shape::image(glass.picture, window, glass.uv(window), Color32::WHITE);
        if glass.veil == Color32::TRANSPARENT {
            return picture;
        }
        Shape::Vec(vec![picture, Shape::rect_filled(window, 0, glass.veil)])
    }

    /// The picture out of focus and a little covered, for a page that has text lying loose on
    /// it: over the sharp picture it could end up on any line. Nothing in a theme without
    /// glass.
    pub fn calm_page(&self, rect: Rect) -> Shape {
        self.glass.map_or(Shape::Noop, |glass| {
            Shape::Vec(vec![
                glass.frosted(rect, 0),
                Shape::rect_filled(rect, 0, film(self.bg, 0.45)),
            ])
        })
    }

    /// Something sunk into a card: the page's own colour, or darker (lighter) glass.
    pub fn well(&self) -> Color32 {
        if self.glass.is_some() {
            self.field
        } else {
            self.bg
        }
    }

    /// The fill of the page and the bar at the top: nothing where [`Self::page`] is a picture.
    pub fn page_fill(&self) -> Color32 {
        if self.glass.is_some() {
            Color32::TRANSPARENT
        } else {
            self.bg
        }
    }
}

fn with_shadow(frame: &Frame, rect: Rect, frost: Option<Shape>, top: Shape) -> Shape {
    let shadow = (frame.shadow != egui::Shadow::NONE)
        .then(|| Shape::from(frame.shadow.as_shape(rect, frame.corner_radius)));
    if shadow.is_none() && frost.is_none() {
        return top;
    }
    Shape::Vec(shadow.into_iter().chain(frost).chain([top]).collect())
}

/// Nothing at the top, `color` at the bottom.
fn fade_mesh(rect: Rect, color: Color32, texture: Option<(egui::TextureId, Rect)>) -> Shape {
    let (id, uv) = texture.unwrap_or_else(|| {
        let white = egui::epaint::WHITE_UV;
        (egui::TextureId::default(), Rect::from_min_max(white, white))
    });
    let mut mesh = egui::Mesh::with_texture(id);
    let clear = Color32::TRANSPARENT;
    for (pos, uv, color) in [
        (rect.left_top(), uv.left_top(), clear),
        (rect.right_top(), uv.right_top(), clear),
        (rect.right_bottom(), uv.right_bottom(), color),
        (rect.left_bottom(), uv.left_bottom(), color),
    ] {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    Shape::mesh(mesh)
}

/// Light in the edge of the glass: it comes from the top left, and a little of it from the
/// other side.
fn light_edge(rect: Rect, corner: CornerRadius, dark: bool) -> Shape {
    let mut points = Vec::new();
    path::rounded_rectangle(&mut points, RoundedRect::new(rect, corner).shrink(0.5));
    let shades = if dark {
        [0.46, 0.11, 0.26]
    } else {
        [1.0, 0.5, 0.9]
    };
    let color = move |_: Rect, at: egui::Pos2| {
        let across = (at.x - rect.left()) / rect.width().max(1.0);
        let down = (at.y - rect.top()) / rect.height().max(1.0);
        let t = 0.3 * across + 0.7 * down;
        white(if t < 0.5 {
            mix(shades[0], shades[1], t * 2.0)
        } else {
            mix(shades[1], shades[2], t * 2.0 - 1.0)
        })
    };
    PathShape::closed_line(points, PathStroke::new_uv(1.0, color)).into()
}

fn louder(d: Details) -> Details {
    let up = |x: f32| x + (1.0 - x) * 0.3;
    Details {
        tags: up(d.tags),
        numbers: up(d.numbers),
        tools: up(d.tools),
        counts: up(d.counts),
        labels: up(d.labels),
        priority: up(d.priority),
        nav: up(d.nav),
        panel: up(d.panel),
    }
}

/// Like `frame.show(ui, add)`, for a frame that lies on the page: glass if the theme is.
pub fn pane<R>(
    ui: &mut Ui,
    p: &Palette,
    frame: Frame,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    if p.glass.is_none() {
        return frame.show(ui, add);
    }
    let back = Back::new(ui, frame);
    let inner = back.frame().show(ui, add);
    back.paint(ui, p, inner.response.rect);
    inner
}

/// The same in two steps, where the contents decide what the frame looks like.
pub struct Back {
    at: egui::layers::ShapeIdx,
    frame: Frame,
}

impl Back {
    pub fn new(ui: &Ui, frame: Frame) -> Self {
        Self {
            at: ui.painter().add(Shape::Noop),
            frame,
        }
    }

    /// A frame that takes the same room and draws nothing.
    pub fn frame(&self) -> Frame {
        self.frame
            .fill(Color32::TRANSPARENT)
            .stroke((self.frame.stroke.width, Color32::TRANSPARENT))
            .shadow(egui::Shadow::NONE)
    }

    /// Another line around it than it began with.
    pub fn stroke(&mut self, stroke: impl Into<egui::Stroke>) {
        self.frame = self.frame.stroke(stroke);
    }

    /// `outer`: the frame with its outer margin.
    pub fn paint(self, ui: &Ui, p: &Palette, outer: Rect) {
        let rect = outer - self.frame.outer_margin;
        if ui.is_rect_visible(rect.expand(40.0)) {
            ui.painter().set(self.at, p.pane(&self.frame, rect));
        }
    }
}

/// Hides the corners of a picture drawn on a pane: everything in `rect` outside its round
/// corners is painted over with that pane.
pub fn round_off(p: &Palette, rect: Rect, radius: f32, pane: Color32) -> Shape {
    let mut shapes = Vec::new();
    for (corner, dx, dy) in [
        (rect.left_top(), 1.0, 1.0),
        (rect.right_top(), -1.0, 1.0),
        (rect.left_bottom(), 1.0, -1.0),
        (rect.right_bottom(), -1.0, -1.0),
    ] {
        // A fan from the corner to the arc.
        let center = corner + vec2(dx, dy) * radius;
        let arc: Vec<_> = (0..=10u8)
            .map(|i| {
                let a = f32::from(i) / 10.0 * std::f32::consts::FRAC_PI_2;
                center - vec2(dx * a.cos(), dy * a.sin()) * radius
            })
            .collect();
        let mut fan = |texture, uv: &dyn Fn(egui::Pos2) -> egui::Pos2, color| {
            let mut mesh = egui::Mesh::with_texture(texture);
            for &pos in std::iter::once(&corner).chain(&arc) {
                let uv = uv(pos);
                mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
            }
            for i in 1..arc.len() as u32 {
                mesh.add_triangle(0, i, i + 1);
            }
            shapes.push(Shape::mesh(mesh));
        };
        if let Some(glass) = p.glass {
            let uv = |at| glass.uv(Rect::from_min_max(at, at)).min;
            fan(glass.frost, &uv, Color32::WHITE);
        }
        let plain = |_| egui::epaint::WHITE_UV;
        fan(egui::TextureId::default(), &plain, pane);
    }
    Shape::Vec(shapes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{hex, Strength, THEMES};
    use egui::pos2;

    fn glass() -> Glass {
        Glass {
            picture: egui::TextureId::User(1),
            frost: egui::TextureId::User(2),
            area: Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0)),
            veil: Color32::TRANSPARENT,
        }
    }

    #[test]
    fn the_picture_covers_the_window_and_keeps_its_shape() {
        for size in [
            vec2(1600.0, 900.0),
            vec2(900.0, 1200.0),
            vec2(3000.0, 700.0),
        ] {
            let window = Rect::from_min_size(pos2(0.0, 0.0), size);
            let area = Glass::cover(window, 16.0 / 9.0);
            assert!(area.expand(0.01).contains_rect(window), "{area:?}");
            assert!((area.aspect_ratio() - 16.0 / 9.0).abs() < 0.001);
        }
    }

    #[test]
    fn a_pane_shows_the_piece_of_the_picture_behind_it() {
        let uv = glass().uv(Rect::from_min_max(pos2(400.0, 0.0), pos2(800.0, 450.0)));
        assert_eq!(uv, Rect::from_min_max(pos2(0.25, 0.0), pos2(0.5, 0.5)));
    }

    /// Dialogs and menus lie on top of anything, so what they are filled with must cover it.
    #[test]
    fn what_lies_on_top_of_the_page_stays_solid() {
        for theme in THEMES {
            let plain = theme.palette(hex(0x5b6cff), Strength::Medium);
            let Some(look) = &theme.glass else {
                assert!(theme.is_hubbas_own(), "{} has no picture", theme.id);
                continue;
            };
            let p = plain.in_glass(look, GlassAmount::default(), glass());
            assert_eq!(
                (p.panel, p.bg, p.sidebar),
                (plain.panel, plain.bg, plain.sidebar)
            );
            assert!(p.panel.is_opaque() && p.bg.is_opaque() && p.sidebar.is_opaque());
            assert!(!p.sheet.is_opaque() && !p.side.is_opaque());
            // Clearer glass covers less.
            let clear = GlassAmount {
                glass: 100,
                ..GlassAmount::default()
            };
            let clearer = plain.in_glass(look, clear, glass());
            assert!(clearer.sheet.a() < p.sheet.a(), "{}", theme.id);
        }
    }

    #[test]
    fn a_theme_without_glass_draws_one_rectangle() {
        let p = Palette::dark(hex(0x5b6cff));
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 50.0));
        assert!(matches!(
            p.pane(&Frame::new().fill(p.panel), rect),
            Shape::Rect(_)
        ));
        let lit = Palette {
            glass: Some(glass()),
            ..p
        };
        assert!(matches!(
            lit.pane(&Frame::new().fill(p.panel), rect),
            Shape::Vec(_)
        ));
    }
}
