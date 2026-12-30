//! The pictures a theme brings: its logo, its name and the still picture in the sidebar (see
//! [`theme::Pictures`]). They are decoded once, when the theme is chosen; after that each
//! costs one textured rectangle per frame, and nothing at all for a theme without them.

use eframe::egui::{self, pos2, vec2, Color32, Painter, Rect, TextureHandle, TextureOptions, Vec2};
use hubba_core::theme;

/// The most room a theme's logo takes, each way.
const LOGO_MAX: f32 = 36.0;

/// The current theme's pictures, ready to draw. `None` = hubba's own look there.
#[derive(Default)]
pub struct Pictures {
    logo: Option<TextureHandle>,
    /// With the height it is drawn at.
    wordmark: Option<(TextureHandle, f32)>,
    sidebar: Option<(TextureHandle, theme::SidebarArt)>,
}

impl Pictures {
    /// `sidebar`: the sidebar's colour, which its picture is painted on.
    pub fn load(ctx: &egui::Context, theme: &theme::Pictures, sidebar: Color32) -> Self {
        Self {
            logo: theme.logo.and_then(|png| load(ctx, "logo", png)),
            wordmark: theme
                .wordmark
                .and_then(|w| Some((load(ctx, "wordmark", w.png)?, w.height))),
            sidebar: theme
                .sidebar
                .and_then(|s| Some((load_without(ctx, "sidebar", s.png, sidebar)?, s))),
        }
    }

    /// Paint the logo over `rect`, in its own shape. False: the theme has none.
    pub fn paint_logo(&self, painter: &Painter, rect: Rect) -> bool {
        let Some(logo) = &self.logo else { return false };
        let size = logo.resolution_vec2();
        // The file is twice as big as it is drawn. A little bigger than hubba's own "h" is
        // fine: it grows from the middle, and nothing beside it moves.
        let k = 0.5_f32.min(LOGO_MAX / size.x).min(LOGO_MAX / size.y);
        paint(
            painter,
            logo,
            Rect::from_center_size(rect.center(), size * k),
        );
        true
    }

    /// How big the name beside the logo is, if the theme has a picture of it.
    pub fn wordmark_size(&self) -> Option<Vec2> {
        let (name, height) = self.wordmark.as_ref()?;
        Some(vec2(name.aspect_ratio() * height, *height))
    }

    pub fn paint_wordmark(&self, painter: &Painter, rect: Rect) {
        if let Some((name, _)) = &self.wordmark {
            paint(painter, name, rect);
        }
    }

    /// The sidebar's picture, `width` wide. A narrower sidebar shows less of it, with its
    /// motif in the middle. `free`: where the rows at the top end. In a low window the
    /// picture would lie behind them and make them hard to read, so it is gone before it
    /// gets there.
    pub fn sidebar(&self, sidebar: Rect, width: f32, free: f32) -> Option<egui::Shape> {
        let (art, how) = self.sidebar.as_ref()?;
        let height = width / art.aspect_ratio();
        let top = sidebar.bottom() - how.above_bottom - height;
        let seen = ((top - (free - ROW_GAP)) / FADE).clamp(0.0, 1.0);
        if seen <= 0.0 {
            return None;
        }
        let shown = sidebar.width().min(width);
        // Never past its own edges: that would leave an empty stripe.
        let left = (how.focus * width - shown / 2.0).clamp(0.0, width - shown);
        let rect = Rect::from_min_size(pos2(sidebar.left(), top), vec2(shown, height));
        let uv = Rect::from_min_max(pos2(left / width, 0.0), pos2((left + shown) / width, 1.0));
        let tint = Color32::WHITE.gamma_multiply(seen);
        Some(egui::Shape::image(art.id(), rect, uv, tint))
    }
}

/// The empty space under the last row, which `free` includes.
const ROW_GAP: f32 = 18.0;
/// The sidebar's picture fades away over this distance as it comes closer to the rows.
const FADE: f32 = 12.0;

fn paint(painter: &Painter, texture: &TextureHandle, rect: Rect) {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(texture.id(), rect, whole, Color32::WHITE);
}

/// The same, for a picture painted on `paper`: only what differs from that colour is left,
/// as see-through as it can be and still look the same on it. So it can lie on glass too.
fn load_without(
    ctx: &egui::Context,
    name: &str,
    png: &[u8],
    paper: Color32,
) -> Option<TextureHandle> {
    let mut icon = eframe::icon_data::from_png_bytes(png).ok()?;
    for pixel in icon.rgba.as_chunks_mut::<4>().0 {
        *pixel = lift_off(*pixel, paper);
    }
    let size = [icon.width as usize, icon.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    Some(ctx.load_texture(format!("theme-{name}"), image, TextureOptions::LINEAR))
}

fn lift_off([r, g, b, a]: [u8; 4], paper: Color32) -> [u8; 4] {
    /// Differences this small are the picture's own unevenness.
    const SAME: f32 = 3.0;
    let color = [r, g, b].map(f32::from);
    let paper = [paper.r(), paper.g(), paper.b()].map(f32::from);
    let mut cover = 0.0_f32;
    for (c, p) in color.into_iter().zip(paper) {
        let most = if c > p { 255.0 - p } else { p };
        if (c - p).abs() > SAME {
            cover = cover.max((c - p).abs() / most.max(1.0));
        }
    }
    if cover <= 0.0 {
        return [0; 4];
    }
    let [r, g, b] =
        std::array::from_fn(|i| (paper[i] + (color[i] - paper[i]) / cover).clamp(0.0, 255.0) as u8);
    [r, g, b, (cover * f32::from(a)).round() as u8]
}

/// `None` when the file isn't a PNG: a theme without its picture still works.
fn load(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<TextureHandle> {
    let icon = eframe::icon_data::from_png_bytes(png).ok()?;
    let size = [icon.width as usize, icon.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    Some(ctx.load_texture(format!("theme-{name}"), image, TextureOptions::LINEAR))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: &[u8] = include_bytes!("../assets/icon-32.png");

    #[test]
    fn hubbas_own_look_has_no_pictures() {
        let ctx = egui::Context::default();
        let p = Pictures::load(&ctx, &theme::Pictures::HUBBA, Color32::BLACK);
        assert!(p.logo.is_none() && p.wordmark_size().is_none() && p.sidebar.is_none());
    }

    #[test]
    fn a_theme_can_bring_its_own() {
        let ctx = egui::Context::default();
        let p = Pictures::load(
            &ctx,
            &theme::Pictures {
                logo: Some(b"not a png"),
                wordmark: Some(theme::Wordmark {
                    png: ICON,
                    height: 20.0,
                }),
                sidebar: Some(theme::SidebarArt {
                    png: ICON,
                    above_bottom: 100.0,
                    focus: 0.6,
                }),
                icon: None,
            },
            Color32::BLACK,
        );
        assert!(p.logo.is_none(), "a broken file falls back to hubba's own");
        assert_eq!(p.wordmark_size(), Some(vec2(20.0, 20.0)));
        assert!(p.sidebar.is_some());
        // 200 wide and high, so its top is at 300.
        let sidebar = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 600.0));
        assert!(p.sidebar(sidebar, 200.0, 300.0).is_some());
        assert!(
            p.sidebar(sidebar, 200.0, 300.0 + ROW_GAP).is_none(),
            "never behind the rows"
        );
        // What is seen of it across, in points of the picture.
        let seen = |wide: f32| {
            let sidebar = Rect::from_min_size(pos2(0.0, 0.0), vec2(wide, 600.0));
            let shape = p.sidebar(sidebar, 200.0, 0.0).unwrap();
            assert_eq!(
                shape.visual_bounding_rect().height(),
                200.0,
                "never smaller"
            );
            let egui::Shape::Mesh(mesh) = shape else {
                unreachable!()
            };
            assert_eq!(
                mesh.calc_bounds().size(),
                vec2(wide, 200.0),
                "never smaller"
            );
            let mut uv = Rect::NOTHING;
            for v in &mesh.vertices {
                uv.extend_with(v.uv);
            }
            ((uv.left() * 200.0).round(), (uv.right() * 200.0).round())
        };
        assert_eq!(seen(200.0), (0.0, 200.0));
        assert_eq!(seen(180.0), (20.0, 200.0), "no empty stripe");
        assert_eq!(seen(60.0), (90.0, 150.0), "120 is in the middle");
    }

    #[test]
    fn a_picture_without_its_paper_looks_the_same_on_it() {
        let paper = Color32::from_rgb(13, 21, 29);
        assert_eq!(lift_off([14, 21, 28, 255], paper), [0; 4]);
        for color in [[118, 214, 244], [20, 60, 80], [0, 0, 0], [255, 255, 255]] {
            let [r, g, b] = color;
            let [r, g, b, a] = lift_off([r, g, b, 255], paper);
            let over = Color32::from_rgba_unmultiplied(r, g, b, a);
            let seen = paper.blend(over);
            for i in 0..3 {
                assert!(seen[i].abs_diff(color[i]) <= 3, "{color:?} became {seen:?}");
            }
        }
    }
}
