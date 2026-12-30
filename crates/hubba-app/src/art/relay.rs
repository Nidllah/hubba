//! Relay's picture: a dish that listens to a satellite, at the edge of a planet.

use vello_cpu::kurbo::{Affine, Arc, BezPath, Point, Rect, RoundedRect, Shape};

use super::paint::{mix, plus, ring, segment, smooth, through, Canvas, Curve, Pen};

pub fn paint(c: &mut Canvas) {
    c.each(|x, y, _| {
        mix(
            [13.0, 17.0, 14.0],
            [18.0, 24.0, 17.0],
            smooth(500.0, 1700.0, x) * smooth(0.0, 900.0, y),
        )
    });
    // The edge of a far planet, lit from behind, and the ground
    let limb = Curve::new(vec![
        (-200., 1140.),
        (470., 985.),
        (900., 925.),
        (1300., 818.),
        (1600., 682.),
        (1850., 492.),
        (2000., 345.),
        (2250., 40.),
    ]);
    let ground = Curve::new(vec![
        (-200., 880.),
        (100., 924.),
        (470., 985.),
        (900., 1019.),
        (1250., 1014.),
        (1600., 958.),
        (2000., 864.),
        (2250., 800.),
    ]);
    let glow = [96.0, 108.0, 46.0];
    let (a, b) = (limb.edge(), ground.edge());
    let light = |d: f32, up: f32, down: f32| {
        let r = if d < 0.0 { -d / up } else { d / down };
        0.62 * (-r * 3.2).exp() + 0.38 * (-r * r * 1.4).exp()
    };
    c.each(|x, y, p| {
        let p = mix(
            p,
            glow,
            0.50 * smooth(900.0, 2000.0, x) * light(a.depth(x, y), 150.0, 120.0),
        );
        let g = b.depth(x, y);
        let on = smooth(60.0, 700.0, x) * (1.0 - 0.45 * smooth(1100.0, 2000.0, x));
        mix(p, glow, 0.62 * on * light(g, 85.0, 26.0))
    });
    let (grey, green, pale) = (
        [148.0, 156.0, 118.0],
        [212.0, 240.0, 92.0],
        [186.0, 196.0, 136.0],
    );
    c.draw(|pen| {
        for i in 0..23 {
            for j in 0..16 {
                let (x, y) = (386.0 + 72.3 * f64::from(i), 44.0 + 71.3 * f64::from(j));
                pen.fill(
                    &ring((x, y), 1.7),
                    grey,
                    0.12 + 0.24 * smooth(386.0, 900.0, x as f32),
                );
            }
        }
        let fade = |pen: &mut Pen, to: f32| {
            pen.shaded_ink(
                (0., 0.),
                (2000., 0.),
                &[
                    (0.0, grey, 0.0),
                    (0.3, grey, to * 0.7),
                    (0.6, grey, to),
                    (1.0, grey, to),
                ],
            );
        };
        fade(pen, 0.42);
        pen.line(
            &Curve::new(vec![
                (470., 985.),
                (900., 925.),
                (1300., 818.),
                (1600., 682.),
            ])
            .path(470., 1290.),
            1.1,
        );
        pen.shaded_ink(
            (1300., 0.),
            (2000., 0.),
            &[(0.0, grey, 0.0), (1.0, grey, 0.45)],
        );
        pen.line(
            &Curve::new(vec![
                (1200., 975.),
                (1500., 890.),
                (1780., 770.),
                (2030., 612.),
            ])
            .path(1300., 2010.),
            1.1,
        );
        fade(pen, 0.62);
        pen.dashes(
            &through(&[
                (470., 985.),
                (620., 790.),
                (830., 590.),
                (1180., 405.),
                (1500., 358.),
                (1760., 380.),
                (2020., 434.),
            ]),
            1.5,
        );
        pen.dashes(
            &through(&[
                (-10., 1056.),
                (420., 972.),
                (830., 812.),
                (1200., 645.),
                (1420., 520.),
                (1594., 400.),
            ]),
            1.5,
        );
        pen.ink(grey, 0.8);
        pen.dashes(&segment((1656., 333.), (1950., -6.)), 1.5);

        // The dish, drawn as if it pointed straight up and then turned
        let turn = Affine::translate((1379.5, 678.0)) * Affine::rotate(34.87_f64.to_radians());
        let mut bowl = BezPath::new();
        bowl.move_to((-215., 0.));
        bowl.curve_to((-150., 200.), (150., 200.), (215., 0.));
        bowl.close_path();
        let bowl = turn * bowl;
        pen.fill(&bowl, [24.0, 30.0, 20.0], 1.0);
        pen.inside(&bowl, |pen| {
            pen.ink([112.0, 118.0, 92.0], 0.75);
            for v in [52.0, 102.0] {
                pen.line(&(turn * segment((-215., v), (215., v))), 1.9);
            }
            for k in [-0.62, -0.2, 0.2, 0.62] {
                let mut m = BezPath::new();
                m.move_to((215. * k, 0.));
                m.curve_to((215. * k * 1.02, 70.), (215. * k * 0.62, 128.), (0., 151.));
                pen.line(&(turn * m), 1.9);
            }
        });
        pen.ink([160.0, 168.0, 130.0], 1.0);
        pen.line(&bowl, 3.4);
        pen.ink([196.0, 206.0, 146.0], 1.0);
        let feed = (1455., 580.);
        for to in [-184.0, -80.0, 80.0, 184.0] {
            let p = turn * Point::new(to, 0.0);
            pen.line(&segment(feed, (p.x, p.y)), 2.4);
        }
        let feed_box = Affine::translate(feed)
            * Affine::rotate(34.87_f64.to_radians())
            * RoundedRect::from_rect(Rect::new(-20., -14., 20., 14.), 5.0).to_path(0.01);
        pen.fill(&feed_box, [176.0, 200.0, 84.0], 1.0);
        // The tower
        pen.ink([172.0, 180.0, 136.0], 1.0);
        for (a, b) in [
            ((1290., 806.), (1247., 957.)),
            ((1330., 816.), (1375., 957.)),
            ((1276., 857.), (1368., 951.)),
            ((1342., 857.), (1254., 951.)),
            ((1220., 958.), (1400., 958.)),
            ((1214., 970.), (1406., 970.)),
        ] {
            pen.line(&segment(a, b), 2.2);
        }
        pen.fill(&ring((1307., 794.), 25.), [18.0, 23.0, 16.0], 1.0);
        pen.ink([160.0, 168.0, 130.0], 1.0);
        pen.line(&ring((1307., 794.), 25.), 2.2);
        pen.fill(&ring((1307., 794.), 7.5), [186.0, 200.0, 110.0], 1.0);
        // The signal
        let (dx, dy) = (0.649, -0.761);
        for (r, a) in [(62.0, 1.0), (104.0, 0.85), (146.0, 0.45)] {
            pen.ink(green, a);
            let mid = f64::atan2(dy, dx);
            pen.line(
                &Arc::new((1455., 580.), (r, r), mid - 0.62, 1.24, 0.0).to_path(0.01),
                3.0,
            );
        }
        pen.ink(green, 1.0);
        pen.dashes(
            &segment(
                (1455. + dx * 26., 580. + dy * 26.),
                (1627. - dx * 44., 377. - dy * 44.),
            ),
            2.2,
        );
        pen.fill(&ring((1627., 377.), 40.), [17.0, 22.0, 16.0], 0.95);
        pen.ink(green, 0.5);
        pen.line(&ring((1627., 377.), 40.), 2.0);
        pen.fill(&ring((1627., 377.), 11.), [222.0, 246.0, 104.0], 1.0);

        pen.ink(pale, 0.95);
        pen.line(&plus((1183., 330.), 15.), 2.0);
        pen.line(&plus((1728., 728.), 13.), 2.0);
        pen.line(&plus((1350., 217.), 6.5), 1.8);
    });
}
