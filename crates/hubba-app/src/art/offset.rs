//! Offset's picture: a sun printed twice, a dot and four lines.

use super::paint::{mix, paper, smooth, Canvas};

pub fn paint(c: &mut Canvas) {
    let cover = c.cover();
    c.each(|x, y, _| {
        let g = paper(x, y);
        let paper = [247.0, 245.0, 241.0];
        // A pale disc printed out of focus, and a sharp one over it
        let d = ((x - 1270.0) / 1030.0).hypot((y - 1090.0) / 905.0);
        let p = mix(
            paper,
            mix(
                [249.0, 238.0, 212.0],
                [252.0, 234.0, 178.0],
                smooth(300.0, 1125.0, y),
            ),
            1.0 - smooth(0.93, 1.035, d),
        );
        let p = mix(
            p,
            mix(
                [254.0, 218.0, 88.0],
                [255.0, 212.0, 58.0],
                smooth(900.0, 2000.0, x),
            ),
            cover(1494.0 - (x - 2030.0).hypot(y - 1709.0)),
        );
        let p = mix(
            p,
            [36.0, 60.0, 190.0],
            cover(36.0 - (x - 1374.0).hypot(y - 894.0)),
        );
        let mut line = 0.0_f32;
        for at in [1005.0, 1026.5, 1048.0, 1069.5] {
            line = line.max(cover(2.6 - (y - at as f32).abs()));
        }
        mix(p, [28.0, 28.0, 32.0], line.min(cover(x - 1000.0))).map(|v| v + g * 2.4)
    });
}
