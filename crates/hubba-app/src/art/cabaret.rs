//! Cabaret's picture: a velvet curtain, a moon on stage and a ribbon of gold thread.

use vello_cpu::kurbo::{Arc, BezPath, PathEl, Point, Shape};

use super::paint::{mix, segment, smooth, through, Canvas, Curve};

pub fn paint(c: &mut Canvas) {
    c.each(|x, y, _| {
        let d = (((x - 1050.0) / 1100.0).powi(2) + ((y - 560.0) / 760.0).powi(2)).sqrt();
        mix([44.0, 13.0, 24.0], [34.0, 13.0, 21.0], smooth(0.1, 1.1, d))
    });
    // Velvet: each fold is dark at its edge, swells into the light and sinks under the next.
    let (dark, lit) = ([38.0, 5.0, 17.0], [100.0, 23.0, 42.0]);
    let fold = |d: f32, peak: f32, end: f32| {
        let up = smooth(-peak * 0.6, peak, d);
        let down = 1.0 - smooth(peak, end, d);
        up * down
    };
    let curve = |p: &[(f64, f64)]| Curve::new(p.to_vec());
    let low = [
        (
            curve(&[
                (-200., 1500.),
                (400., 1604.),
                (580., 1650.),
                (720., 1656.),
                (840., 1630.),
                (1300., 1400.),
            ]),
            50.0,
            150.0,
            0.36,
        ),
        (
            curve(&[
                (-200., 1480.),
                (480., 1690.),
                (600., 1744.),
                (720., 1764.),
                (840., 1748.),
                (1300., 1560.),
            ]),
            45.0,
            190.0,
            0.42,
        ),
    ];
    for (k, peak, end, bright) in &low {
        c.right_of(k, |y, d| {
            (
                mix(dark, lit, bright * fold(d, *peak, *end)),
                smooth(380.0, 620.0, y) * (1.0 - smooth(760.0, 960.0, y)),
            )
        });
    }
    let first = curve(&[
        (-200., 1330.),
        (0., 1391.),
        (130., 1441.),
        (270., 1514.),
        (400., 1614.),
        (520., 1748.),
        (640., 1868.),
        (1300., 2500.),
    ]);
    let second = curve(&[
        (-200., 1445.),
        (0., 1505.),
        (140., 1562.),
        (290., 1662.),
        (420., 1782.),
        (520., 1890.),
        (1300., 2800.),
    ]);
    let third = curve(&[
        (-200., 1755.),
        (0., 1786.),
        (150., 1816.),
        (290., 1868.),
        (400., 1926.),
        (1300., 2600.),
    ]);
    c.right_of(&first, |_, d| {
        (mix(dark, lit, 0.86 * fold(d, 52.0, 118.0)), 1.0)
    });
    c.right_of(&second, |y, d| {
        (
            mix(dark, lit, 0.95 * fold(d, 78.0 - 0.06 * y, 200.0 - 0.18 * y)),
            1.0,
        )
    });
    c.right_of(&third, |_, d| {
        (mix(dark, lit, 0.62 * fold(d, 60.0, 190.0)), 1.0)
    });
    let swag = curve(&[
        (1300., 1300.),
        (1500., 1112.),
        (1640., 1026.),
        (1780., 936.),
        (1900., 838.),
        (2010., 672.),
        (2300., 200.),
    ]);
    c.below(&swag, |x, d| {
        (
            mix(dark, lit, 0.72 * fold(d, 46.0, 230.0)),
            smooth(1480.0, 1760.0, x),
        )
    });
    let inner = curve(&[
        (1600., 1330.),
        (1780., 1145.),
        (1920., 1002.),
        (2010., 846.),
        (2300., 300.),
    ]);
    c.below(&inner, |x, d| {
        (
            mix(dark, lit, 0.5 * fold(d, 50.0, 240.0)),
            smooth(1760.0, 1930.0, x),
        )
    });
    // The moon: a disc with a disc taken out of it
    let cover = c.cover();
    c.each(|x, y, p| {
        let out = 117.0 - (x - 1416.0).hypot(y - 718.0);
        let bite = (x - 1466.0).hypot(y - 689.0) - 107.0;
        let a = cover(out).min(cover(bite));
        if a == 0.0 {
            return p;
        }
        mix(
            p,
            mix(
                [146.0, 88.0, 58.0],
                [116.0, 66.0, 46.0],
                smooth(1300.0, 1480.0, x),
            ),
            a,
        )
    });
    let gold = [226.0, 176.0, 104.0];
    let bright = [246.0, 204.0, 140.0];
    c.draw(|pen| {
        // Light along the curtain's edges
        let down = |c: &Curve, to: f64| {
            let p = c.path(-10., to);
            let mut b = BezPath::new();
            for e in p.elements() {
                let f = |p: &Point| (p.y, p.x);
                match e {
                    PathEl::MoveTo(a) => b.move_to(f(a)),
                    PathEl::CurveTo(a, c, d) => b.curve_to(f(a), f(c), f(d)),
                    _ => {}
                }
            }
            b
        };
        pen.shaded_ink(
            (0., 0.),
            (0., 640.),
            &[
                (0.0, gold, 0.8),
                (0.4, bright, 0.95),
                (0.75, gold, 0.45),
                (1.0, gold, 0.0),
            ],
        );
        pen.line(&down(&first, 640.), 1.7);
        pen.shaded_ink(
            (0., 0.),
            (0., 480.),
            &[(0.0, gold, 0.25), (0.45, gold, 0.6), (1.0, gold, 0.0)],
        );
        pen.line(&down(&second, 480.), 1.3);
        for (x, y, r, from) in [
            (1274., 596., 20., 230.),
            (1455., 508., 26., 160.),
            (1557., 662., 20., 130.),
        ] {
            pen.shaded_ink(
                (0., from),
                (0., y),
                &[(0.0, gold, 0.0), (0.6, gold, 0.6), (1.0, bright, 0.9)],
            );
            pen.line(&segment((x, from), (x, y - r)), 1.3);
            let (v, k) = (r * 1.32, r * 0.17);
            let mut s = BezPath::new();
            s.move_to((x, y - v));
            for (a, b, to) in [
                (
                    (x + k * 0.6, y - k * 1.6),
                    (x + k * 1.6, y - k * 0.6),
                    (x + r, y),
                ),
                (
                    (x + k * 1.6, y + k * 0.6),
                    (x + k * 0.6, y + k * 1.6),
                    (x, y + v),
                ),
                (
                    (x - k * 0.6, y + k * 1.6),
                    (x - k * 1.6, y + k * 0.6),
                    (x - r, y),
                ),
                (
                    (x - k * 1.6, y - k * 0.6),
                    (x - k * 0.6, y - k * 1.6),
                    (x, y - v),
                ),
            ] {
                s.curve_to(a, b, to);
            }
            pen.fill(&s, bright, 1.0);
        }
        pen.shaded_ink(
            (1300., 600.),
            (1480., 840.),
            &[(0.0, bright, 1.0), (1.0, bright, 0.75)],
        );
        pen.line(
            &Arc::new((1416., 718.), (116.2, 116.2), 0.64, 3.98, 0.0).to_path(0.01),
            1.8,
        );
        // A ribbon of threads that turns over twice
        let a = [
            (1908., -30.),
            (1926., 220.),
            (1890., 450.),
            (1770., 680.),
            (1570., 850.),
            (1370., 922.),
            (1190., 905.),
            (1050., 945.),
            (920., 1000.),
            (780., 1070.),
            (620., 1160.),
        ];
        let b = [
            (1978., -30.),
            (1997., 250.),
            (1985., 500.),
            (1910., 740.),
            (1700., 970.),
            (1410., 1088.),
            (1210., 1035.),
            (1050., 925.),
            (860., 870.),
            (640., 960.),
            (330., 1112.),
        ];
        for i in 0..9 {
            let t = f64::from(i) / 8.0;
            // Where it turns the threads pass each other, not all through one point
            let p: Vec<_> = a
                .iter()
                .zip(&b)
                .enumerate()
                .map(|(n, (a, b))| {
                    let off = if (5..9).contains(&n) {
                        4.0 * t * (1.0 - t) * [10.0, 24.0, 30.0, 18.0][n - 5]
                    } else {
                        0.0
                    };
                    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t + off)
                })
                .collect();
            pen.shaded_ink(
                (330., 0.),
                (2000., 0.),
                &[
                    (0.0, gold, 0.0),
                    (0.3, gold, 0.42),
                    (0.55, gold, 0.72),
                    (0.85, gold, 0.9),
                    (1.0, gold, 0.75),
                ],
            );
            pen.line(&through(&p), 1.5);
        }
    });
}
