//! What the pictures are painted with. Everything is in units of a page of 2000 x 1125,
//! whatever size the picture gets.

use vello_cpu::kurbo::{Affine, BezPath, Cap, Circle, Point, Shape, Stroke};
use vello_cpu::peniko::color::{AlphaColor, Srgb};
use vello_cpu::peniko::{ColorStop, ColorStops, Gradient};
use vello_cpu::{Pixmap, RenderContext, Resources};

/// Red, green and blue from 0 to 255, with room between the steps.
pub type Rgb = [f32; 3];
type Spot = (f64, f64);

const PAGE: (f64, f64) = (2000.0, 1125.0);
/// How far outside the page a curve is still known.
const OUTSIDE: f64 = 200.0;

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// 0 up to `from`, 1 after `to`, and no corners between them.
pub fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A line without bumps through points in order of x (a natural cubic spline).
pub struct Curve {
    points: Vec<Spot>,
    bend: Vec<f64>,
}

impl Curve {
    pub fn new(points: Vec<Spot>) -> Self {
        let n = points.len();
        let (mut c, mut d) = (vec![0.0; n], vec![0.0; n]);
        for i in 1..n - 1 {
            let [(x0, y0), (x1, y1), (x2, y2)] = [points[i - 1], points[i], points[i + 1]];
            let (before, after) = (x1 - x0, x2 - x1);
            let turn = 6.0 * ((y2 - y1) / after - (y1 - y0) / before);
            let share = 2.0 * (before + after) - before * c[i - 1];
            c[i] = after / share;
            d[i] = (turn - before * d[i - 1]) / share;
        }
        let mut bend = vec![0.0; n];
        for i in (1..n - 1).rev() {
            bend[i] = d[i] - c[i] * bend[i + 1];
        }
        Self { points, bend }
    }

    /// Part of the way from this curve to one with as many points.
    pub fn towards(&self, other: &Self, t: f64) -> Self {
        let part = |a: f64, b: f64| a + (b - a) * t;
        let both = self.points.iter().zip(&other.points);
        Self::new(
            both.map(|(a, b)| (part(a.0, b.0), part(a.1, b.1)))
                .collect(),
        )
    }

    pub fn y(&self, x: f64) -> f64 {
        let after = self.points.partition_point(|p| p.0 <= x);
        let i = after.clamp(1, self.points.len() - 1);
        let ((x0, y0), (x1, y1)) = (self.points[i - 1], self.points[i]);
        let h = x1 - x0;
        let (a, b) = ((x1 - x) / h, (x - x0) / h);
        let bent = (a * a * a - a) * self.bend[i - 1] + (b * b * b - b) * self.bend[i];
        a * y0 + b * y1 + bent * h * h / 6.0
    }

    fn slope(&self, x: f64) -> f64 {
        const STEP: f64 = 0.001;
        (self.y(x + STEP) - self.y(x - STEP)) / (2.0 * STEP)
    }

    pub fn path(&self, from: f64, to: f64) -> BezPath {
        let parts = ((to - from) / 40.0).ceil().max(1.0) as usize;
        joined(parts, |i| {
            let x = from + (to - from) * i / parts as f64;
            let step = (to - from) / parts as f64;
            ((x, self.y(x)), (step, self.slope(x) * step))
        })
    }

    pub fn edge(&self) -> Edge {
        let all = 0..(PAGE.0 + 2.0 * OUTSIDE) as usize + 2;
        let at = |i: usize| {
            let x = i as f64 - OUTSIDE;
            (self.y(x) as f32, self.slope(x).hypot(1.0).recip() as f32)
        };
        Edge(all.map(at).collect())
    }
}

/// A path of `parts` pieces. `at` says where piece number `i` starts, and which way and how
/// far it goes.
fn joined(parts: usize, at: impl Fn(f64) -> (Spot, Spot)) -> BezPath {
    let mut path = BezPath::new();
    let (mut start, mut way) = at(0.0);
    path.move_to(start);
    for i in 1..=parts {
        let (end, on) = at(i as f64);
        path.curve_to(
            (start.0 + way.0 / 3.0, start.1 + way.1 / 3.0),
            (end.0 - on.0 / 3.0, end.1 - on.1 / 3.0),
            end,
        );
        (start, way) = (end, on);
    }
    path
}

/// A line without corners through points anywhere on the page.
pub fn through(points: &[Spot]) -> BezPath {
    const EACH: usize = 4;
    let axis = |of: fn(&Spot) -> f64| {
        let numbered = points.iter().enumerate().map(|(i, p)| (i as f64, of(p)));
        Curve::new(numbered.collect())
    };
    let (x, y) = (axis(|p| p.0), axis(|p| p.1));
    joined((points.len() - 1) * EACH, |i| {
        let (at, step) = (i / EACH as f64, 1.0 / EACH as f64);
        ((x.y(at), y.y(at)), (x.slope(at) * step, y.slope(at) * step))
    })
}

/// A curve looked up for every unit of x, to ask about each pixel: its y, and how much
/// shorter the way to it is than straight up or down.
pub struct Edge(Vec<(f32, f32)>);

impl Edge {
    /// How far below the curve a spot is, about.
    pub fn depth(&self, x: f32, y: f32) -> f32 {
        let at = (x + OUTSIDE as f32).clamp(0.0, (self.0.len() - 2) as f32);
        let i = at as usize;
        let (here, next) = (self.0[i], self.0[i + 1]);
        (y - here.0 - (next.0 - here.0) * (at - i as f32)) * here.1
    }
}

/// Uneven like a wash of water colour: between 0 and 1, with about one hill to a unit.
pub fn cloud(x: f32, y: f32) -> f32 {
    let height = |x: i32, y: i32| {
        let mixed = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
        let n = mixed.cast_unsigned();
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        ((n ^ (n >> 16)) & 0xFFFF) as f32 / 65_535.0
    };
    let soft = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let part = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (left, top) = (x.floor(), y.floor());
    let (u, v) = (soft(x - left), soft(y - top));
    let (i, j) = (left as i32, top as i32);
    let above = part(height(i, j), height(i + 1, j), u);
    let below = part(height(i, j + 1), height(i + 1, j + 1), u);
    part(above, below, v)
}

/// The fine grain of printed paper, about -1 to 1.
pub fn paper(x: f32, y: f32) -> f32 {
    cloud(x / 2.6, y / 2.2) + cloud(x / 5.0 + 50.0, y / 4.0) - 1.0
}

/// Some rows of a picture while they are being painted. In floats, so that soft shades don't
/// turn into steps. Used again for the next rows: a picture takes a few big pieces of memory
/// and not hundreds, which would stay behind as holes.
pub struct Canvas {
    size: (u32, u32),
    /// The first row.
    start: u32,
    /// Pixels to a unit of the page, and where the page starts.
    scale: f64,
    left: f64,
    top: f64,
    pixels: Vec<Rgb>,
    pen: Option<(Pen, Pixmap)>,
}

impl Canvas {
    /// For a picture of this size, `rows` at a time.
    pub fn new((width, height): (u32, u32), rows: u32) -> Self {
        let (w, h) = (f64::from(width), f64::from(height));
        let scale = (w / PAGE.0).max(h / PAGE.1);
        Self {
            size: (width, height),
            start: 0,
            scale,
            left: (w - PAGE.0 * scale) / 2.0,
            top: 0.0,
            pixels: vec![[0.0; 3]; (width * rows) as usize],
            pen: None,
        }
    }

    /// Go to the rows from `start` on.
    pub fn go_to(&mut self, start: u32) {
        let height = f64::from(self.size.1);
        self.start = start;
        self.top = (height - PAGE.1 * self.scale) / 2.0 - f64::from(start);
        self.pixels.fill([0.0; 3]);
    }

    /// Change every pixel, given where on the page it is.
    pub fn each(&mut self, change: impl Fn(f32, f32, Rgb) -> Rgb) {
        let (scale, left, top) = (self.scale as f32, self.left as f32, self.top as f32);
        for (y, row) in self
            .pixels
            .chunks_exact_mut(self.size.0 as usize)
            .enumerate()
        {
            let y = (y as f32 + 0.5 - top) / scale;
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = change((x as f32 + 0.5 - left) / scale, y, *pixel);
            }
        }
    }

    /// How much of a pixel is inside something, when its middle is `depth` inside it.
    pub fn cover(&self) -> impl Fn(f32) -> f32 + use<> {
        let scale = self.scale as f32;
        move |depth| (depth * scale + 0.5).clamp(0.0, 1.0)
    }

    /// Colour what is below a curve. `shade` gets x and how far below it is, and gives the
    /// colour and how much that covers.
    pub fn below(&mut self, curve: &Curve, shade: impl Fn(f32, f32) -> (Rgb, f32)) {
        let (edge, cover) = (curve.edge(), self.cover());
        self.each(|x, y, under| {
            let depth = edge.depth(x, y);
            let inside = cover(depth);
            if inside <= 0.0 {
                return under;
            }
            let (color, much) = shade(x, depth.max(0.0));
            mix(under, color, much * inside)
        });
    }

    /// The same for what is right of a curve that runs down the page: its points are (y, x),
    /// and `shade` gets y.
    pub fn right_of(&mut self, curve: &Curve, shade: impl Fn(f32, f32) -> (Rgb, f32)) {
        let (edge, cover) = (curve.edge(), self.cover());
        self.each(|x, y, under| {
            let depth = edge.depth(y, x);
            let inside = cover(depth);
            if inside <= 0.0 {
                return under;
            }
            let (color, much) = shade(y, depth.max(0.0));
            mix(under, color, much * inside)
        });
    }

    /// Draw lines and shapes on top.
    pub fn draw(&mut self, draw: impl FnOnce(&mut Pen)) {
        let page = Affine::translate((self.left, self.top)) * Affine::scale(self.scale);
        // No picture is anywhere near 65 535 pixels wide.
        let (w, h) = (
            self.size.0 as u16,
            (self.pixels.len() as u32 / self.size.0) as u16,
        );
        let (pen, drawn) = self
            .pen
            .get_or_insert_with(|| (Pen(RenderContext::new(w, h)), Pixmap::new(w, h)));
        pen.0.reset();
        pen.0.set_transform(page);
        draw(pen);
        pen.0.flush();
        pen.0.render(&mut *drawn, &mut Resources::default());
        for (under, over) in self.pixels.iter_mut().zip(drawn.data()) {
            if over.a > 0 {
                let left = 1.0 - f32::from(over.a) / 255.0;
                let over = [over.r, over.g, over.b].map(f32::from);
                *under = std::array::from_fn(|i| under[i] * left + over[i]);
            }
        }
    }

    /// Put the rows in `bytes`: red, green, blue, red… A little noise hides the steps between
    /// two shades.
    pub fn finish(&self, bytes: &mut [u8]) {
        let mut noise = 0x9E37_79B9_u32 ^ (self.start + 1).wrapping_mul(0x85EB_CA6B);
        let mut half = || {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            (noise >> 24) as f32 / 256.0
        };
        for (to, pixel) in bytes.as_chunks_mut::<3>().0.iter_mut().zip(&self.pixels) {
            let grain = half() + half() - 0.5;
            to.copy_from_slice(&pixel.map(|c| (c + grain).clamp(0.0, 255.0) as u8));
        }
    }
}

/// Draws lines and shapes with sharp edges.
pub struct Pen(RenderContext);

fn color(c: Rgb, cover: f32) -> AlphaColor<Srgb> {
    let [r, g, b] = c.map(|c| c / 255.0);
    AlphaColor::new([r, g, b, cover])
}

impl Pen {
    pub fn ink(&mut self, c: Rgb, cover: f32) {
        self.0.set_paint(color(c, cover));
    }

    /// Ink that changes on the way between two spots: where (0 to 1), colour, cover.
    pub fn shaded_ink(&mut self, from: Spot, to: Spot, stops: &[(f32, Rgb, f32)]) {
        let stop = |(at, c, cover): &(f32, Rgb, f32)| ColorStop::from((*at, color(*c, *cover)));
        let stops: Vec<ColorStop> = stops.iter().map(stop).collect();
        let shades = Gradient::new_linear(Point::from(from), Point::from(to));
        self.0
            .set_paint(shades.with_stops(ColorStops::from(stops.as_slice())));
    }

    pub fn fill(&mut self, path: &BezPath, c: Rgb, cover: f32) {
        self.ink(c, cover);
        self.0.fill_path(path);
    }

    pub fn line(&mut self, path: &BezPath, width: f64) {
        self.0.set_stroke(Stroke::new(width).with_caps(Cap::Round));
        self.0.stroke_path(path);
    }

    pub fn dashes(&mut self, path: &BezPath, width: f64) {
        let stroke = Stroke::new(width).with_caps(Cap::Round);
        self.0.set_stroke(stroke.with_dashes(0.0, [8.5, 9.5]));
        self.0.stroke_path(path);
    }

    /// Draw only inside `path`.
    pub fn inside(&mut self, path: &BezPath, draw: impl FnOnce(&mut Self)) {
        self.0.push_clip_path(path);
        draw(self);
        self.0.pop_clip();
    }
}

pub fn segment(from: Spot, to: Spot) -> BezPath {
    let mut path = BezPath::new();
    path.move_to(from);
    path.line_to(to);
    path
}

pub fn plus((x, y): Spot, reach: f64) -> BezPath {
    let mut path = segment((x - reach, y), (x + reach, y));
    path.extend(segment((x, y - reach), (x, y + reach)));
    path
}

pub fn ring(middle: Spot, radius: f64) -> BezPath {
    Circle::new(middle, radius).to_path(0.01)
}
