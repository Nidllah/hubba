//! The hubba logo, painted from the same shapes as `assets/icon.svg` so it stays sharp at
//! any size and needs no image loader. The wordmark "hubba" is drawn with the same round
//! strokes as the logo's h (T-58).

use std::f32::consts::PI;

use eframe::egui::{
    self, epaint::PathShape, pos2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke,
};

/// The logo's indigo, as in icon.svg.
pub const INDIGO: Color32 = Color32::from_rgb(0x5b, 0x6c, 0xff);
const TILE: Color32 = Color32::from_rgb(0x14, 0x17, 0x1d);

/// Points along a circle arc from angle `from` to `to` (radians, y points down).
fn arc(c: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    let n = 16;
    (0..=n)
        .map(|i| {
            let t = from + (to - from) * i as f32 / n as f32;
            pos2(c.x + r * t.cos(), c.y + r * t.sin())
        })
        .collect()
}

/// An open stroke with round ends, like SVG's `stroke-linecap="round"`.
fn stroke(painter: &Painter, pts: Vec<Pos2>, width: f32, color: Color32) {
    for end in [pts[0], pts[pts.len() - 1]] {
        painter.circle_filled(end, width / 2.0, color);
    }
    painter.add(PathShape::line(pts, Stroke::new(width, color)));
}

fn ring(painter: &Painter, c: Pos2, r: f32, width: f32, color: Color32) {
    painter.circle_stroke(c, r, Stroke::new(width, color));
}

/// The app icon (indigo h on a dark rounded tile) filling `rect` (a square).
/// `edge` outlines the tile so it doesn't vanish on a dark sidebar.
pub fn paint_mark(painter: &Painter, rect: Rect, edge: Color32) {
    let s = rect.width() / 100.0;
    let p = |x: f32, y: f32| pos2(rect.min.x + x * s, rect.min.y + y * s);
    let tile = Rect::from_min_max(p(4.0, 4.0), p(96.0, 96.0));
    let radius = CornerRadius::same((24.0 * s).round() as u8);
    painter.rect_filled(tile, radius, TILE);
    painter.rect_stroke(
        tile,
        radius,
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    let w = 15.0 * s;
    stroke(painter, vec![p(34.0, 23.0), p(34.0, 77.0)], w, INDIGO);
    let mut shoulder = arc(p(50.0, 53.0), 16.0 * s, PI, 2.0 * PI);
    shoulder.push(p(66.0, 77.0));
    stroke(painter, shoulder, w, INDIGO);
}

/// Width of the wordmark for a given letter height.
pub fn wordmark_width(height: f32) -> f32 {
    // Five letters of 16 units with 7 units between them, plus the stroke overhang.
    (5.0 * 16.0 + 4.0 * 7.0 + 5.5) * height / 30.0
}

/// "hubba" in the logo's round strokes. `height` is the ascender height (h, b), the
/// left edge of the first stroke sits at `left`, the baseline at `baseline`.
pub fn paint_wordmark(painter: &Painter, left: f32, baseline: f32, height: f32, color: Color32) {
    // Letter units: ascender at y=2, x-height at 13, baseline at 32 (30 units tall).
    let s = height / 30.0;
    let w = 5.5 * s;
    let x0 = left + w / 2.0;
    let p = |x: f32, y: f32| pos2(x0 + x * s, baseline + (y - 32.0) * s);
    let r = 8.0 * s;
    let mut x = 0.0;
    // h
    stroke(painter, vec![p(x, 2.0), p(x, 32.0)], w, color);
    let mut h = arc(p(x + 8.0, 21.0), r, PI, 2.0 * PI);
    h.push(p(x + 16.0, 32.0));
    stroke(painter, h, w, color);
    x += 23.0;
    // u
    let mut u = vec![p(x, 13.0)];
    u.extend(arc(p(x + 8.0, 24.0), r, PI, 0.0));
    stroke(painter, u, w, color);
    stroke(
        painter,
        vec![p(x + 16.0, 13.0), p(x + 16.0, 32.0)],
        w,
        color,
    );
    x += 23.0;
    // b b: the stem stops at the bowl's middle so no round end pokes out below it
    for _ in 0..2 {
        stroke(painter, vec![p(x, 2.0), p(x, 24.0)], w, color);
        ring(painter, p(x + 8.0, 24.0), r, w, color);
        x += 23.0;
    }
    // a
    stroke(
        painter,
        vec![p(x + 16.0, 13.0), p(x + 16.0, 32.0)],
        w,
        color,
    );
    ring(painter, p(x + 8.0, 21.0), r, w, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordmark_width_scales_with_height() {
        assert!((wordmark_width(30.0) - 113.5).abs() < 0.01);
        assert!((wordmark_width(15.0) * 2.0 - wordmark_width(30.0)).abs() < 0.01);
    }
}
