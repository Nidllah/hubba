//! "Laptop is controlling this computer  [Stop]": a small bar at the top of the screen
//! for as long as another device has the mouse here (T-146).
//!
//! It must show over every program, also while hubba sits hidden in the tray, and it
//! must never take the keyboard focus: it appears exactly when someone starts typing
//! here from another device, and a bar that took the focus would swallow their keys.
//! egui's own extra windows can't promise either (a hidden main window paints nothing,
//! and showing a window again activates it on Windows), and each one costs a GPU surface.
//! So the bar is a plain system window that never activates (Windows: a layered
//! `WS_EX_NOACTIVATE` tool window, [`win`]; Linux: an override-redirect X window, which
//! also covers the Steam Deck, where hubba runs through Xwayland, [`x11`]), and the
//! picture in it is drawn here on the CPU: a few thousand pixels, with egui's own font.
//!
//! The bar's thread lives as long as the service and sleeps until it's told to show or
//! hide. On macOS other devices can't control the computer, so there is no bar.

// macOS has no bar: the drawing below is only used elsewhere.
#![cfg_attr(any(target_os = "macos", target_os = "android"), allow(dead_code))]

use hubba_core::egui::epaint::text::{FontDefinitions, Fonts, TextOptions};
use hubba_core::egui::{pos2, vec2, Color32, FontId, Pos2, Rect, Vec2};

#[cfg(windows)]
mod win;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod x11;

/// The bar, as the service sees it.
pub struct Bar {
    #[cfg(windows)]
    inner: win::Bar,
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    inner: x11::Bar,
}

/// Called when the person presses "Stop".
pub type OnStop = Box<dyn Fn() + Send>;

impl Bar {
    /// `None` where there is no bar (macOS, a phone, no display).
    pub fn start(on_stop: OnStop) -> Option<Self> {
        #[cfg(windows)]
        {
            Some(Self {
                inner: win::Bar::start(on_stop)?,
            })
        }
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
        {
            Some(Self {
                inner: x11::Bar::start(on_stop)?,
            })
        }
        #[cfg(any(target_os = "macos", target_os = "android"))]
        {
            let _ = on_stop;
            None
        }
    }

    /// Show the bar for this device (by name), or hide it (`None`).
    #[cfg_attr(
        any(target_os = "macos", target_os = "android"),
        allow(clippy::unused_self)
    )]
    pub fn show(&self, device: Option<&str>) {
        #[cfg(any(
            windows,
            all(unix, not(any(target_os = "macos", target_os = "android")))
        ))]
        self.inner.show(device.map(str::to_owned));
        #[cfg(any(target_os = "macos", target_os = "android"))]
        let _ = device;
    }
}

/// The bar's picture: premultiplied B, G, R, A per pixel, rows top to bottom (what both
/// Windows' layered windows and X's 32-bit images take).
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
    /// Where the "Stop" button is, in the picture's pixels.
    pub stop: Rect,
}

/// Draws the bar's picture (keeps egui's fonts between drawings).
pub struct Painter {
    fonts: Fonts,
}

// hubba's dark theme (theme::Palette::dark), so the bar looks like hubba.
const BG: Color32 = Color32::from_rgb(0x17, 0x18, 0x1d);
const BUTTON: Color32 = Color32::from_rgb(0x26, 0x27, 0x2e);
const BUTTON_HOVER: Color32 = Color32::from_rgb(0x33, 0x34, 0x3d);
const ACCENT: Color32 = Color32::from_rgb(0x63, 0x66, 0xf1);
const DOT: Color32 = Color32::from_rgb(0x8b, 0x8c, 0xf8);
const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe7, 0xea);

/// Sizes in points (times the screen's scale for pixels).
const HEIGHT: f32 = 38.0;
const PAD: f32 = 16.0;
const DOT_SIZE: f32 = 8.0;
const GAP: f32 = 10.0;
const BUTTON_H: f32 = 26.0;
const BUTTON_PAD: f32 = 13.0;
/// The space between the button and the bar's right end (the bar is round there).
const BUTTON_END: f32 = 6.0;

impl Painter {
    pub fn new() -> Self {
        Self {
            fonts: Fonts::new(TextOptions::default(), FontDefinitions::default()),
        }
    }

    /// The bar for `device` at `scale` pixels per point. `rounded`: the corners may be
    /// see-through (a compositor shows the alpha); otherwise the bar is a plain box.
    pub fn draw(&mut self, device: &str, scale: f32, stop_hover: bool, rounded: bool) -> Picture {
        let scale = scale.clamp(0.5, 4.0);
        let mut fonts = self.fonts.with_pixels_per_point(scale);
        let label = fonts.layout_no_wrap(
            format!("{device} is controlling this computer"),
            FontId::proportional(14.0),
            TEXT,
        );
        let stop = fonts.layout_no_wrap("Stop".into(), FontId::proportional(13.0), TEXT);
        let atlas = fonts.image();

        let button_w = stop.size().x + 2.0 * BUTTON_PAD;
        let width = PAD + DOT_SIZE + GAP + label.size().x + GAP + 2.0 + button_w + BUTTON_END;
        let w = (width * scale).ceil() as u32;
        let h = (HEIGHT * scale).ceil() as u32;
        let mut pic = Canvas::new(w, h);
        let px = |v: f32| v * scale;

        let whole = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32));
        // Without see-through corners (no compositor), a plain box: round corners would
        // show black.
        let radius = if rounded { whole.height() / 2.0 } else { 0.0 };
        pic.round_rect(whole, radius, ACCENT);
        pic.round_rect(whole.shrink(px(1.0).max(1.0)), radius - px(1.0), BG);

        let mid = whole.center().y;
        let dot = Rect::from_center_size(
            pos2(px(PAD + DOT_SIZE / 2.0), mid),
            Vec2::splat(px(DOT_SIZE)),
        );
        pic.round_rect(dot, dot.width() / 2.0, DOT);

        let text_x = px(PAD + DOT_SIZE + GAP);
        pic.text(
            &label,
            &atlas,
            pos2(text_x, mid - px(label.size().y) / 2.0),
            scale,
        );

        let button = Rect::from_min_size(
            pos2(
                whole.right() - px(BUTTON_END + button_w),
                mid - px(BUTTON_H) / 2.0,
            ),
            vec2(px(button_w), px(BUTTON_H)),
        );
        if stop_hover {
            pic.round_rect(button, button.height() / 2.0, ACCENT);
            pic.round_rect(
                button.shrink(px(1.0)),
                button.height() / 2.0 - px(1.0),
                BUTTON_HOVER,
            );
        } else {
            pic.round_rect(button, button.height() / 2.0, BUTTON);
        }
        let at = button.center() - vec2(px(stop.size().x), px(stop.size().y)) / 2.0;
        pic.text(&stop, &atlas, at, scale);

        Picture {
            w,
            h,
            bgra: pic.bgra,
            stop: button,
        }
    }
}

/// Premultiplied BGRA pixels, drawn over ("source over").
struct Canvas {
    w: u32,
    h: u32,
    bgra: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Self {
            w,
            h,
            bgra: vec![0; (w * h * 4) as usize],
        }
    }

    /// Put `color` at pixel (x, y) with `cover` (0 to 1) of it showing.
    fn blend(&mut self, x: u32, y: u32, color: Color32, cover: f32) {
        if x >= self.w || y >= self.h || cover <= 0.0 {
            return;
        }
        let a = (f32::from(color.a()) / 255.0) * cover.min(1.0);
        let i = ((y * self.w + x) * 4) as usize;
        let src = [color.b(), color.g(), color.r()];
        for (c, s) in src.into_iter().enumerate() {
            let d = f32::from(self.bgra[i + c]);
            self.bgra[i + c] = (f32::from(s) * a + d * (1.0 - a)).round() as u8;
        }
        let d = f32::from(self.bgra[i + 3]);
        self.bgra[i + 3] = (255.0 * a + d * (1.0 - a)).round() as u8;
    }

    /// A filled rectangle with round corners, smooth at the edges.
    fn round_rect(&mut self, r: Rect, radius: f32, color: Color32) {
        let radius = radius.clamp(0.0, r.width().min(r.height()) / 2.0);
        let (x0, y0) = (
            r.left().floor().max(0.0) as u32,
            r.top().floor().max(0.0) as u32,
        );
        let (x1, y1) = (r.right().ceil() as u32, r.bottom().ceil() as u32);
        let half = r.size() / 2.0 - Vec2::splat(radius);
        for y in y0..y1.min(self.h) {
            for x in x0..x1.min(self.w) {
                // Distance from the pixel's middle to the shape's edge (negative inside).
                let p = pos2(x as f32 + 0.5, y as f32 + 0.5) - r.center();
                let q = vec2(p.x.abs() - half.x, p.y.abs() - half.y);
                let outside = vec2(q.x.max(0.0), q.y.max(0.0)).length();
                let d = outside + q.x.max(q.y).min(0.0) - radius;
                self.blend(x, y, color, 0.5 - d);
            }
        }
    }

    /// Text laid out by egui, its top-left corner at `at` (pixels).
    fn text(
        &mut self,
        galley: &hubba_core::egui::Galley,
        atlas: &hubba_core::egui::ColorImage,
        at: Pos2,
        scale: f32,
    ) {
        let at = at.round();
        for row in &galley.rows {
            for g in &row.glyphs {
                let uv = g.uv_rect;
                if uv.is_nothing() {
                    continue;
                }
                let top_left = (row.pos + g.pos.to_vec2() + uv.offset) * scale;
                let (dx, dy) = ((at.x + top_left.x).round(), (at.y + top_left.y).round());
                for v in uv.min[1]..uv.max[1] {
                    for u in uv.min[0]..uv.max[0] {
                        let Some(texel) = atlas
                            .pixels()
                            .get(v as usize * atlas.resolution()[0] + u as usize)
                        else {
                            continue;
                        };
                        let x = dx + f32::from(u - uv.min[0]);
                        let y = dy + f32::from(v - uv.min[1]);
                        if x >= 0.0 && y >= 0.0 {
                            self.blend(x as u32, y as u32, TEXT, f32::from(texel.a()) / 255.0);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_has_the_text_and_a_stop_button_inside() {
        let mut p = Painter::new();
        let small = p.draw("Laptop", 1.0, false, true);
        assert_eq!(small.bgra.len(), (small.w * small.h * 4) as usize);
        assert_eq!(small.h, 38);
        // Inside the picture, at its right end.
        let whole = Rect::from_min_size(Pos2::ZERO, vec2(small.w as f32, small.h as f32));
        assert!(whole.contains_rect(small.stop));
        assert!(small.stop.left() > small.w as f32 * 0.6);
        // Some text pixels were drawn (light ones on the dark bar).
        let light = small
            .bgra
            .chunks(4)
            .filter(|p| p[0] > 0xc0 && p[3] > 0xc0)
            .count();
        assert!(light > 50, "{light}");
        // The rounded ends are see-through, the middle isn't.
        assert_eq!(small.bgra[3], 0);
        let mid = ((small.h / 2 * small.w + small.w / 3) * 4 + 3) as usize;
        assert_eq!(small.bgra[mid], 255);

        // A longer name makes it wider; a bigger scale, bigger.
        let long = p.draw("A computer with a long name", 1.0, false, true);
        assert!(long.w > small.w);
        let big = p.draw("Laptop", 2.0, true, false);
        assert_eq!(big.h, 76);
        assert!(big.w >= small.w * 2 - 2);
        // Without see-through corners it's a solid box.
        assert_eq!(big.bgra[3], 255);
    }
}
