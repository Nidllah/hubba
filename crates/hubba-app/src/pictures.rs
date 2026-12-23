//! The pictures a theme brings: its logo, its name and the still picture in the sidebar (see
//! [`theme::Pictures`]). They are decoded once, when the theme is chosen; after that each
//! costs one textured rectangle per frame, and nothing at all for a theme without them.

use eframe::egui::{self, pos2, vec2, Color32, Painter, Rect, TextureHandle, TextureOptions, Vec2};
use hubba_core::theme;

/// The current theme's pictures, ready to draw. `None` = hubba's own look there.
#[derive(Default)]
pub struct Pictures {
    logo: Option<TextureHandle>,
    /// With the height it is drawn at.
    wordmark: Option<(TextureHandle, f32)>,
    /// With the space under it.
    sidebar: Option<(TextureHandle, f32)>,
}

impl Pictures {
    pub fn load(ctx: &egui::Context, theme: &theme::Pictures) -> Self {
        Self {
            logo: theme.logo.and_then(|png| load(ctx, "logo", png)),
            wordmark: theme
                .wordmark
                .and_then(|w| Some((load(ctx, "wordmark", w.png)?, w.height))),
            sidebar: theme
                .sidebar
                .and_then(|s| Some((load(ctx, "sidebar", s.png)?, s.above_bottom))),
        }
    }

    /// Paint the logo inside `rect`, in its own shape. False: the theme has none.
    pub fn paint_logo(&self, painter: &Painter, rect: Rect) -> bool {
        let Some(logo) = &self.logo else { return false };
        let size = logo.resolution_vec2();
        let k = (rect.width() / size.x).min(rect.height() / size.y);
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

    /// Paint the sidebar's picture `width` wide. A sidebar narrower than that (icons only)
    /// shows the left part of it.
    pub fn paint_sidebar(&self, painter: &Painter, sidebar: Rect, width: f32) {
        if let Some((art, above_bottom)) = &self.sidebar {
            let height = width / art.aspect_ratio();
            let top = sidebar.bottom() - above_bottom - height;
            let rect = Rect::from_min_size(pos2(sidebar.left(), top), vec2(width, height));
            paint(&painter.with_clip_rect(sidebar), art, rect);
        }
    }
}

fn paint(painter: &Painter, texture: &TextureHandle, rect: Rect) {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(texture.id(), rect, whole, Color32::WHITE);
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
        let p = Pictures::load(&ctx, &theme::Pictures::HUBBA);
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
                }),
            },
        );
        assert!(p.logo.is_none(), "a broken file falls back to hubba's own");
        assert_eq!(p.wordmark_size(), Some(vec2(20.0, 20.0)));
        assert!(p.sidebar.is_some());
    }
}
