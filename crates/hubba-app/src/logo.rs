//! The hubba logo, painted from the same shapes as `assets/icon.svg` so it stays sharp at
//! any size and needs no image loader (T-58).

use std::f32::consts::PI;

use eframe::egui::{
    self, epaint::PathShape, pos2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke,
};

/// The logo's indigo, as in icon.svg.
const INDIGO: Color32 = Color32::from_rgb(0x5b, 0x6c, 0xff);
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

/// The logo filling `rect` (a square). In the dark theme it is the app icon: an indigo h on
/// a dark tile, which `edge` outlines so it doesn't vanish on the sidebar. In the light
/// theme, where that black tile looks out of place, it is a white h on an indigo tile.
pub fn paint_mark(painter: &Painter, rect: Rect, dark: bool, edge: Color32) {
    let (fill, letter) = if dark {
        (TILE, INDIGO)
    } else {
        (INDIGO, Color32::WHITE)
    };
    let s = rect.width() / 100.0;
    let p = |x: f32, y: f32| pos2(rect.min.x + x * s, rect.min.y + y * s);
    let tile = Rect::from_min_max(p(4.0, 4.0), p(96.0, 96.0));
    let radius = CornerRadius::same((24.0 * s).round() as u8);
    painter.rect_filled(tile, radius, fill);
    if dark {
        painter.rect_stroke(
            tile,
            radius,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
    }
    let w = 15.0 * s;
    stroke(painter, vec![p(34.0, 23.0), p(34.0, 77.0)], w, letter);
    let mut shoulder = arc(p(50.0, 53.0), 16.0 * s, PI, 2.0 * PI);
    shoulder.push(p(66.0, 77.0));
    stroke(painter, shoulder, w, letter);
}
