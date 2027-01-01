//! The picture behind the page and its frosted copy, for the themes that are drawn in glass
//! (T-260, see `hubba_core::theme::Glass`). The picture is painted or decoded when the theme
//! is chosen, and blurred once, small; drawing a frame costs nothing here.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions};
use hubba_core::theme::{Glass, GlassAmount, GlassLook, Palette};
use image::RgbImage;

use crate::art;

/// How wide a person's own picture can be as a texture. One not much wider than the window is
/// sharper (the graphics card skips pixels in one that is far too big) and takes less memory.
const WIDTHS: [u32; 3] = [640, 1280, 2560];
/// How wide the frosted copy is. It has no details left to lose.
const FROST_W: u32 = 480;
/// A theme's own picture is first painted this wide, which takes no time to speak of, and then
/// again on a thread, pixel for pixel as the window needs it.
const FIRST_W: u32 = 640;
/// How long the window has to have kept its size before that is done again.
const SETTLED: Duration = Duration::from_millis(200);

/// The textures one window (or one preview) draws a theme's glass with.
#[derive(Default)]
pub struct Backdrop {
    shown: Option<Shown>,
    /// For something small, which is drawn once and not every frame: a theme's picture is
    /// painted at once, about as big as it is needed.
    small: bool,
}

struct Shown {
    theme: &'static str,
    own: Option<PathBuf>,
    width: u32,
    picture: TextureHandle,
    aspect: f32,
    /// It is a theme's own, to be painted as big as the window is.
    sharpen: Option<Sharpen>,
    /// To blur again when a slider moves. Kept as bytes: as numbers it is four times as big.
    small: RgbImage,
    /// What the frosted copy was made for.
    amount: GlassAmount,
    frost: TextureHandle,
    /// How much of the picture is hidden: what the person chose, and more if text could not
    /// be read on a picture of their own.
    hidden: f32,
}

/// Keeps a theme's picture as sharp as the screen.
struct Sharpen {
    /// How wide the window needs it, and since when.
    needed: (u32, Instant),
    /// It is being painted, this wide. Whoever paints it stops when this is dropped.
    painting: Option<(u32, Receiver<ColorImage>, Arc<()>)>,
    /// The width it was last painted in, or failed to. 0: not painted on a thread yet.
    tried: u32,
}

impl Sharpen {
    /// Paint it on a thread when the window needs another size. Returns the picture when it is
    /// done, and its width.
    fn next(
        &mut self,
        ctx: &egui::Context,
        theme: &'static str,
        shown: u32,
        needed: u32,
    ) -> Option<(u32, ColorImage)> {
        if self.needed.0 != needed {
            self.needed = (needed, Instant::now());
            // Nobody needs that one any more. What is shown may be the right size again.
            if self.painting.take().is_some() {
                self.tried = shown;
            }
        }
        if let Some((width, picture, _)) = &self.painting {
            let (width, picture) = (*width, picture.try_recv());
            if matches!(picture, Err(TryRecvError::Empty)) {
                return None;
            }
            self.painting = None;
            // One that failed isn't tried again until the window gets another size.
            return Some((width, picture.ok()?));
        }
        if self.tried == needed {
            return None;
        }
        // Straight away the first time; while someone drags the window's edge it can wait.
        let left = SETTLED.saturating_sub(self.needed.1.elapsed());
        if self.tried != 0 && !left.is_zero() {
            ctx.request_repaint_after(left);
            return None;
        }
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let alive = Arc::new(());
        let (wanted, ctx) = (Arc::downgrade(&alive), ctx.clone());
        let work = move || {
            let picture = art::paint(theme, needed, || wanted.strong_count() > 0);
            if let Some(picture) = picture {
                let _ = send.send(color_image(&picture));
            }
            drop(send);
            ctx.request_repaint();
        };
        let started = std::thread::Builder::new()
            .name("background picture".into())
            .spawn(work);
        self.tried = needed;
        if started.is_ok() {
            self.painting = Some((needed, receive, alive));
        }
        None
    }
}

/// Which theme to draw in glass, and how.
#[derive(Clone)]
pub struct Wanted<'a> {
    pub theme: &'static str,
    pub look: &'a GlassLook,
    pub amount: GlassAmount,
    /// The person's own picture instead of the theme's.
    pub own: Option<PathBuf>,
}

/// The same theme always has the same look.
impl PartialEq for Wanted<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.theme == other.theme && self.amount == other.amount && self.own == other.own
    }
}

impl Backdrop {
    /// For something that is drawn once, like a preview.
    pub fn small() -> Self {
        Self {
            shown: None,
            small: true,
        }
    }

    /// `p` in glass over `window`, which has `scale` pixels per point. Loads and blurs only
    /// what changed since last time.
    pub fn dress(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        wanted: &Wanted,
        window: Rect,
        scale: f32,
    ) -> Palette {
        let pixels = window.size() * scale;
        let needed = pixels.x.max(pixels.y * 16.0 / 9.0).ceil() as u32;
        let largest = ctx.input(|i| i.max_texture_side) as u32;
        let needed = needed.clamp(1, largest);
        let fits = WIDTHS.into_iter().filter(|w| *w <= largest);
        let width = fits
            .clone()
            .find(|w| *w >= needed)
            .or(fits.max())
            .unwrap_or(WIDTHS[0]);
        let same = |s: &Shown| {
            let as_wide = s.sharpen.is_some() || s.width == width;
            s.theme == wanted.theme && s.own == wanted.own && as_wide
        };
        if !self.shown.as_ref().is_some_and(same) {
            self.shown = load(ctx, p, wanted, width, self.small);
        }
        let Some(shown) = &mut self.shown else {
            return *p;
        };
        if shown.amount != wanted.amount {
            shown.amount = wanted.amount;
            let (frost, hidden) = Pixels::from(&shown.small).frost(p, wanted);
            shown.frost.set(frost, TextureOptions::LINEAR);
            shown.hidden = hidden;
        }
        let mut area = Glass::cover(window, shown.aspect);
        if let Some(sharpen) = &mut shown.sharpen {
            if let Some((width, picture)) = sharpen.next(ctx, wanted.theme, shown.width, needed) {
                shown.picture.set(picture, TextureOptions::LINEAR);
                shown.width = width;
            }
            // Each of its pixels on one of the screen's, or thin lines get blurry.
            let start = (area.min.to_vec2() * scale).round() / scale;
            let size = egui::vec2(needed as f32, art::height(needed) as f32) / scale;
            area = Rect::from_min_size(start.to_pos2(), size);
        }
        let glass = Glass {
            picture: shown.picture.id(),
            frost: shown.frost.id(),
            area,
            veil: p.bg.gamma_multiply(shown.hidden),
        };
        p.in_glass(wanted.look, wanted.amount, glass)
    }

    /// Free the textures, for a theme without glass.
    pub fn clear(&mut self) {
        self.shown = None;
    }
}

fn color_image(picture: &RgbImage) -> ColorImage {
    let size = [picture.width() as usize, picture.height() as usize];
    ColorImage::from_rgb(size, picture)
}

fn load(
    ctx: &egui::Context,
    p: &Palette,
    wanted: &Wanted,
    width: u32,
    small: bool,
) -> Option<Shown> {
    let own = wanted.own.as_deref();
    let own = own
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| image::load_from_memory(&bytes).ok())
        .map(image::DynamicImage::into_rgb8);
    let sharpen = (own.is_none() && !small).then(|| Sharpen {
        needed: (0, Instant::now()),
        painting: None,
        tried: 0,
    });
    let width = if sharpen.is_some() { FIRST_W } else { width };
    let picture = match own {
        Some(own) => narrower(&own, width).unwrap_or(own),
        // Also when their own is gone or broken: better than none.
        None => art::paint(wanted.theme, width, || true)?,
    };
    let aspect = picture.width() as f32 / picture.height() as f32;
    let small = narrower(&picture, FROST_W).unwrap_or_else(|| picture.clone());
    let (frost, hidden) = Pixels::from(&small).frost(p, wanted);
    Some(Shown {
        theme: wanted.theme,
        own: wanted.own.clone(),
        width,
        picture: ctx.load_texture("background", color_image(&picture), TextureOptions::LINEAR),
        aspect,
        sharpen,
        small,
        amount: wanted.amount,
        frost: ctx.load_texture("frost", frost, TextureOptions::LINEAR),
        hidden,
    })
}

/// The picture scaled down to `width` (`None`: it is no wider), each pixel the average of the ones it covers. `image`
/// can do this too, but takes several times as long, and hubba's first frame waits for it.
fn narrower(picture: &RgbImage, width: u32) -> Option<RgbImage> {
    let (w, h) = picture.dimensions();
    if w <= width {
        return None;
    }
    let height = (u64::from(h) * u64::from(width) / u64::from(w)).max(1) as u32;
    let across = shares(w, width);
    let down = shares(h, height);
    let line_len = w as usize * 3;
    let mut out = Vec::with_capacity((width * height * 3) as usize);
    // Rows are added up first: that is long runs of the same simple sum, which the processor
    // does many of at once.
    let mut sum = vec![0.0_f32; line_len];
    for (top, parts) in &down {
        sum.fill(0.0);
        let rows = picture.as_raw()[top * line_len..].chunks_exact(line_len);
        for (row, part) in rows.zip(parts) {
            for (sum, from) in sum.iter_mut().zip(row) {
                *sum += f32::from(*from) * part;
            }
        }
        for (left, parts) in &across {
            let mut color = [0.5_f32; 3];
            for (from, part) in sum[left * 3..].as_chunks::<3>().0.iter().zip(parts) {
                (0..3).for_each(|i| color[i] += from[i] * part);
            }
            out.extend(color.map(|c| c as u8));
        }
    }
    RgbImage::from_raw(width, height, out)
}

/// For each of `to` pixels in a row of `from`: the first one it covers, and how much of it is
/// that one and those after it.
fn shares(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let step = f64::from(from) / f64::from(to);
    (0..to)
        .map(|i| {
            let (start, end) = (f64::from(i) * step, f64::from(i + 1) * step);
            let first = start.floor() as u32;
            let last = (end - 1e-6).ceil().min(f64::from(from)) as u32;
            let part = |x: u32| {
                let inside = end.min(f64::from(x + 1)) - start.max(f64::from(x));
                (inside / step) as f32
            };
            (first as usize, (first..last).map(part).collect())
        })
        .collect()
}

/// A small picture to do sums on, row by row.
struct Pixels {
    width: usize,
    colors: Vec<[f32; 3]>,
}

impl From<&RgbImage> for Pixels {
    fn from(image: &RgbImage) -> Self {
        Self {
            width: image.width() as usize,
            colors: image.pixels().map(|p| p.0.map(f32::from)).collect(),
        }
    }
}

impl Pixels {
    fn height(&self) -> usize {
        self.colors.len() / self.width
    }

    /// The frosted copy, and how much of the picture is to be hidden (0 to 1).
    fn frost(self, p: &Palette, wanted: &Wanted) -> (ColorImage, f32) {
        let amount = wanted.amount;
        // Three soft steps each way are as good as the real thing (a bell curve).
        let radius = GlassLook::blur(amount) * self.width as f32 / 1.7;
        let soft = self.blurred(radius, 3);
        let see = f32::from(amount.background.min(100)) / 100.0;
        let too_much = match &wanted.own {
            Some(_) => soft.unreadable(p),
            None => 0.0,
        };
        let hidden = 1.0 - see * (1.0 - too_much);
        let behind = [p.bg.r(), p.bg.g(), p.bg.b()].map(f32::from);
        let (lift, color) = wanted.look.light(p.dark, amount);
        let mut noise = 0x9E37_79B9_u32;
        let pixels = soft.colors.iter().map(|c| {
            let c: [f32; 3] = std::array::from_fn(|i| c[i] + (behind[i] - c[i]) * hidden);
            let grey = luma(c);
            // A little noise, or slow changes of colour would show as steps.
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let grain = (noise >> 24) as f32 / 256.0;
            let [r, g, b] = c.map(|c| ((grey + (c - grey) * color) * lift + grain) as u8);
            Color32::from_rgb(r, g, b)
        });
        let image = ColorImage::new([soft.width, soft.height()], pixels.collect());
        (image, hidden)
    }

    /// Every pixel becomes the average of those within `radius` of it, each way, and
    /// that so many `times`.
    fn blurred(mut self, radius: f32, times: usize) -> Self {
        let mut turned = Self {
            width: self.height(),
            colors: vec![[0.0; 3]; self.colors.len()],
        };
        for _ in 0..times {
            self.along_rows(radius, &mut turned);
            turned.along_rows(radius, &mut self);
        }
        self
    }

    /// Blurs along the rows and turns the picture a quarter, so that a second time blurs along
    /// the columns and turns it back. `turned` is as big and on its side.
    fn along_rows(&self, radius: f32, turned: &mut Self) {
        let (w, h) = (self.width, self.height());
        let whole = radius.floor() as isize;
        // The outermost pixels count only in part, so the radius can be any number.
        let part = radius - whole as f32;
        let sum_of = 1.0 / (2.0 * radius + 1.0);
        debug_assert_eq!((turned.width, turned.height()), (h, w));
        for (y, row) in self.colors.chunks_exact(w).enumerate() {
            let at = |x: isize| row[x.clamp(0, w as isize - 1) as usize];
            let mut sum = [0.0; 3];
            for x in -whole..=whole {
                let c = at(x);
                (0..3).for_each(|i| sum[i] += c[i]);
            }
            for x in 0..w as isize {
                let (a, b) = (at(x - whole - 1), at(x + whole + 1));
                turned.colors[x as usize * h + y] =
                    std::array::from_fn(|i| (sum[i] + (a[i] + b[i]) * part) * sum_of);
                let gone = at(x - whole);
                (0..3).for_each(|i| sum[i] += b[i] - gone[i]);
            }
        }
    }

    /// How much of the picture has to be hidden for text to be read on it: in a dark theme its
    /// brightest parts are the trouble, in a light one the darkest.
    fn unreadable(&self, p: &Palette) -> f32 {
        /// As far as the themes' own pictures go.
        const LIMITS: [f32; 2] = [150.0, 50.0];
        let mut grey: Vec<f32> = self.colors.iter().map(|c| luma(*c)).collect();
        let place = grey.len() * if p.dark { 95 } else { 5 } / 100;
        let (_, worst, _) = grey.select_nth_unstable_by(place, f32::total_cmp);
        let limit = LIMITS[usize::from(p.dark)];
        let paper = luma([p.bg.r(), p.bg.g(), p.bg.b()].map(f32::from));
        if (*worst > limit) == p.dark {
            ((*worst - limit) / (*worst - paper)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubba_core::theme::{self, Strength, Theme};

    fn wanted(theme: &'static Theme, glass: u8) -> Wanted<'static> {
        Wanted {
            theme: theme.id,
            look: theme.glass.as_ref().unwrap(),
            amount: GlassAmount {
                glass,
                ..GlassAmount::default()
            },
            own: None,
        }
    }

    fn one_color(grey: f32) -> Pixels {
        Pixels {
            width: 40,
            colors: vec![[grey; 3]; 40 * 20],
        }
    }

    #[test]
    fn blurring_keeps_the_shape_and_the_brightness() {
        let mut dot = one_color(0.0);
        dot.colors[40 * 10 + 20] = [255.0; 3];
        let soft = dot.blurred(2.5, 1);
        assert_eq!((soft.width, soft.height()), (40, 20));
        let total: f32 = soft.colors.iter().map(|c| c[0]).sum();
        assert!((total - 255.0).abs() < 0.1, "{total}");
        // Spread evenly around the dot, up to 2.5 pixels away.
        let at = |x: usize, y: usize| soft.colors[40 * y + x][0];
        assert!((at(20, 10) - 255.0 / 36.0).abs() < 0.01);
        assert!((at(17, 10) - at(23, 10)).abs() < 0.01 && at(17, 10) > 0.0);
        assert!((at(20, 7) - at(17, 10)).abs() < 0.01);
        assert!(at(16, 10).abs() < 0.01);
    }

    #[test]
    fn a_smaller_picture_is_the_average_of_the_bigger() {
        let big = RgbImage::from_fn(40, 20, |x, _| image::Rgb([(x * 6) as u8, 100, 255]));
        let small = narrower(&big, 15).unwrap();
        assert_eq!(small.dimensions(), (15, 7));
        for (x, _, pixel) in small.enumerate_pixels() {
            // The middle of what it covers, on a slope of 6 for each pixel.
            let wanted = (x as f32 + 0.5) * 40.0 / 15.0 * 6.0 - 3.0;
            assert!((f32::from(pixel[0]) - wanted).abs() < 2.0, "{x}: {pixel:?}");
            assert_eq!((pixel[1], pixel[2]), (100, 255));
        }
    }

    #[test]
    fn an_own_picture_never_makes_text_unreadable() {
        let p = theme::FJORD.palette(Color32::WHITE, Strength::Medium);
        assert!(one_color(20.0).unreadable(&p) <= 0.0);
        let hidden = one_color(255.0).unreadable(&p);
        assert!(hidden > 0.8 && hidden < 1.0, "a white picture: {hidden}");
        let p = theme::FOLIO.palette(Color32::WHITE, Strength::Medium);
        assert!(one_color(240.0).unreadable(&p) <= 0.0);
        assert!(one_color(0.0).unreadable(&p) > 0.5, "a black one");
    }

    #[test]
    #[cfg_attr(miri, ignore)] // paints whole pictures
    fn every_theme_with_glass_can_be_drawn() {
        let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(601.0, 500.0));
        for theme in theme::THEMES.iter().filter(|t| t.glass.is_some()) {
            let ctx = egui::Context::default();
            let plain = theme.palette(Color32::WHITE, Strength::Medium);
            let mut backdrop = Backdrop::default();
            let p = backdrop.dress(&ctx, &plain, &wanted(theme, 65), window, 1.0);
            let glass = p.glass.expect(theme.id);
            assert_eq!(glass.veil, Color32::TRANSPARENT, "{}", theme.id);
            // Another strength keeps the textures: they are only filled again.
            let p = backdrop.dress(&ctx, &plain, &wanted(theme, 10), window, 1.0);
            let again = p.glass.unwrap();
            assert_eq!((again.picture, again.frost), (glass.picture, glass.frost));
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // paints whole pictures
    fn a_themes_picture_gets_as_sharp_as_the_window() {
        let ctx = egui::Context::default();
        let plain = theme::FJORD.palette(Color32::WHITE, Strength::Medium);
        let mut backdrop = Backdrop::default();
        let mut width_for = |size: egui::Vec2, scale: f32, wanted_width: u32| {
            let window = Rect::from_min_size(egui::Pos2::ZERO, size);
            let start = Instant::now();
            loop {
                let look = wanted(&theme::FJORD, 65);
                let p = backdrop.dress(&ctx, &plain, &look, window, scale);
                let shown = backdrop.shown.as_ref().unwrap();
                if shown.width == wanted_width {
                    let area = p.glass.unwrap().area;
                    assert!(area.expand(0.51 / scale).contains_rect(window), "{area:?}");
                    let pixels = area.size() * scale;
                    let texture = shown.picture.resolution_vec2();
                    assert!((pixels - texture).length() < 0.01, "{pixels:?} {texture:?}");
                    let corner = area.min.to_vec2() * scale;
                    assert!((corner - corner.round()).length() < 0.01, "{corner:?}");
                    return;
                }
                assert!(start.elapsed().as_secs() < 60, "{} wide", shown.width);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        width_for(egui::vec2(801.0, 450.0), 1.0, 801);
        // Moved to a screen with more pixels, and then made higher than it is wide.
        width_for(egui::vec2(800.0, 450.0), 1.5, 1200);
        width_for(egui::vec2(400.0, 603.0), 1.0, 1072);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // paints whole pictures
    fn a_picture_for_a_size_the_window_left_is_dropped() {
        let ctx = egui::Context::default();
        let plain = theme::FJORD.palette(Color32::WHITE, Strength::Medium);
        let mut backdrop = Backdrop::default();
        // Draws until `done`, and returns how wide the picture and the one being painted are.
        let mut until = |width: f32, done: &dyn Fn(u32, Option<u32>) -> bool| {
            let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 450.0));
            let start = Instant::now();
            loop {
                backdrop.dress(&ctx, &plain, &wanted(&theme::FJORD, 65), window, 1.0);
                let shown = backdrop.shown.as_ref().unwrap();
                let painting = &shown.sharpen.as_ref().unwrap().painting;
                let painting = painting.as_ref().map(|(width, ..)| *width);
                if done(shown.width, painting) {
                    return (shown.width, painting);
                }
                assert!(start.elapsed().as_secs() < 60, "{} wide", shown.width);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let first = until(801.0, &|_, _| true);
        assert_eq!(first, (FIRST_W, Some(801)), "at once the first time");
        // Left before it was done: only the last size is painted.
        assert_eq!(until(900.0, &|_, _| true), (FIRST_W, None));
        until(801.0, &|shown, _| shown == 801);
        // Another size, and back before that one is done: nothing to paint.
        until(1200.0, &|_, painting| painting == Some(1200));
        let later = Instant::now() + SETTLED * 2;
        let back = until(801.0, &|shown, painting| {
            assert_eq!((shown, painting), (801, None));
            Instant::now() > later
        });
        assert_eq!(back, (801, None));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // paints whole pictures
    fn a_preview_is_painted_at_once() {
        let ctx = egui::Context::default();
        let plain = theme::FJORD.palette(Color32::WHITE, Strength::Medium);
        let mut backdrop = Backdrop::small();
        let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 500.0));
        backdrop.dress(&ctx, &plain, &wanted(&theme::FJORD, 65), window, 1.0);
        let shown = backdrop.shown.as_ref().unwrap();
        assert_eq!((shown.width, shown.sharpen.is_some()), (1280, false));
    }
}
