//! Fits any tag colour to a theme. People pick their own tag colours, so a theme can't have
//! a list of them: it says how light and how strong a tag's colour is, and the colour keeps
//! its hue. The sums are done in OKLab, where the same lightness looks as light in every hue.

use egui::Color32;

/// How a theme draws the user's tag colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    /// 0 = black, 1 = white.
    pub lightness: f32,
    /// How strong the colour is: 0 = grey, 0.1 = clear, 0.2 = shouting.
    pub chroma: f32,
    /// How much of the colour is behind the text, 0 to 1.
    pub fill: f32,
}

impl Ink {
    /// `color` in this theme's lightness and strength. Grey stays grey.
    pub fn fit(&self, color: Color32) -> Color32 {
        let [_, a, b] = to_oklab(color);
        let chroma = a.hypot(b);
        let k = if chroma < 0.02 {
            1.0
        } else {
            self.chroma / chroma
        };
        from_oklab([self.lightness, a * k, b * k])
    }
}

fn to_oklab(c: Color32) -> [f32; 3] {
    let [r, g, b] = [c.r(), c.g(), c.b()].map(egui::ecolor::linear_f32_from_gamma_u8);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> Color32 {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let [r, g, b] = [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_38 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
    .map(egui::ecolor::gamma_u8_from_linear_f32);
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::hex;

    #[test]
    fn a_colour_survives_the_round_trip() {
        for c in [0x5b6cff, 0xe5484d, 0xd9b72b, 0x808080, 0x000000, 0xffffff] {
            let (c, back) = (hex(c), from_oklab(to_oklab(hex(c))));
            for (a, b) in c.to_array().into_iter().zip(back.to_array()) {
                assert!(a.abs_diff(b) <= 1, "{c:?} became {back:?}");
            }
        }
    }

    #[test]
    fn fitted_colours_are_as_light_and_keep_their_hue() {
        let ink = Ink {
            lightness: 0.8,
            chroma: 0.1,
            fill: 0.12,
        };
        for c in [0xe5484d, 0xd9b72b, 0x3fb27f, 0x3e9bff, 0xa371f7] {
            let [_, a, b] = to_oklab(hex(c));
            let [l, a2, b2] = to_oklab(ink.fit(hex(c)));
            assert!((l - 0.8).abs() < 0.02, "{c:x}: {l}");
            assert!((b.atan2(a) - b2.atan2(a2)).abs() < 0.1, "{c:x} changed hue");
        }
        let grey = ink.fit(hex(0x777777));
        assert!(grey.r().abs_diff(grey.b()) <= 1);
    }
}
