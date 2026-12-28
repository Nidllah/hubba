//! The desktop's themes, for the app to draw with: the same colours, corners, text sizes,
//! fonts and pictures (`hubba_core::theme`), under the names the app uses.
//!
//! The app never writes a colour, a corner or a text size of its own (`Look.kt`), so a
//! theme that is added to the desktop's ([`theme::THEMES`]) is in the app as well.

use hubba_core::egui::Color32;
use hubba_core::serde_json::{json, Map, Value};
use hubba_core::theme::{self, Font, Palette, Strength, Theme};

/// The desktop's themes, without hubba's own two: those are too plain for a phone.
fn themes() -> impl Iterator<Item = &'static Theme> {
    theme::THEMES.iter().copied().filter(|t| !t.is_hubbas_own())
}

fn find(id: &str) -> Option<&'static Theme> {
    themes().find(|t| t.id == id)
}

/// The themes to choose from, as JSON.
pub fn all() -> String {
    let all = themes().map(|t| json!({ "id": t.id, "name": t.name, "dark": t.dark }));
    Value::from_iter(all).to_string()
}

/// As Android writes them: 0xAARRGGBB.
fn color(c: Color32) -> Value {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    json!(u32::from_be_bytes([a, r, g, b]).cast_signed())
}

/// The fonts, by what they are for.
fn fonts(t: &Theme) -> [(&'static str, Option<Font>); 4] {
    let f = &t.fonts;
    [
        ("body", f.body),
        ("card", f.card.or(f.bold).or(f.body)),
        ("bold", f.bold.or(f.body)),
        ("heading", f.heading.or(f.bold).or(f.body)),
    ]
}

pub fn palette(id: &str) -> Option<Palette> {
    // (The accent is only for hubba's own two themes.)
    Some(find(id)?.palette(Color32::WHITE, Strength::Medium))
}

/// The theme as JSON.
pub fn describe(id: &str) -> Option<String> {
    let (t, p) = (find(id)?, palette(id)?);
    let fonts: Map<String, Value> = fonts(t)
        .into_iter()
        .filter_map(|(name, f)| {
            let f = f?;
            Some((name.into(), json!({"weight": f.weight, "scale": f.scale})))
        })
        .collect();
    let side = p.side_tab(p.column);
    let look = json!({
        "id": t.id,
        "name": t.name,
        "dark": t.dark,
        "color": {
            "page": color(p.bg),
            "bar": color(p.sidebar),
            "card": color(p.panel),
            "lifted": color(p.bg.lerp_to_gamma(p.panel, 0.5)),
            "line": color(p.line),
            "unfilled": color(p.unfilled()),
            "text": color(p.text),
            "muted": color(p.muted),
            "button": color(p.button),
            "pressed": color(p.hover),
            "accent": color(p.accent),
            "on_accent": color(p.on_accent(true)),
            "good": color(p.success),
            "warning": color(p.warning),
            // (Some themes write it on a label of that colour. The app has none.)
            "high": color(if p.style.loud_high { p.high_fill } else { p.high }),
            "danger": color(p.danger),
            "on_danger": color(p.on_fill),
            "field": color(p.field_on_panel()),
            // A few choices beside each other, and the chosen one.
            "choices": color(p.column),
            "chosen": color(p.nav_on),
            "on_chosen": color(p.nav_on_text),
            // A greyer one beside the usual one.
            "side": color(side.text),
            "side_chosen": color(side.chosen),
            "on_side_chosen": color(side.on_chosen),
            // The edge and the name of a note: written by an AI, or by the person.
            "note_ai": color(p.note.edge[0]),
            "note_mine": color(p.note.edge[1]),
        },
        "corner": {
            // As big as a dialog on a computer: a card is as wide as the whole phone.
            "card": p.corner.dialog,
            "button": p.corner.main_button,
            "sheet": p.corner.dialog.saturating_add(8),
        },
        "size": {
            "body": p.size.item,
            "title": p.size.group,
            "small": p.size.note,
            "caption": p.size.small,
            "sheet": p.size.dialog,
            "page": p.size.task,
            "code": p.size.code,
        },
        "font": fonts,
        "wordmark_height": t.pictures.wordmark.map(|w| w.height),
    });
    Some(look.to_string())
}

/// `wordmark`, `logo`, `icon`, or `font/` and one of the names in the JSON.
pub fn file(id: &str, name: &str) -> Option<&'static [u8]> {
    let t = find(id)?;
    match name {
        "wordmark" => t.pictures.wordmark.map(|w| w.png),
        "logo" => t.pictures.logo,
        "icon" => t.pictures.icon.map(|i| i.large),
        _ => {
            let font = name.strip_prefix("font/")?;
            let (_, f) = fonts(t).into_iter().find(|(n, _)| *n == font)?;
            f.map(|f| f.file)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much two colours differ, from 1 to 21, as WCAG counts it.
    fn contrast(look: &Value, a: &str, b: &str) -> f64 {
        let light = |name: &str| {
            let argb = look["color"][name].as_i64().unwrap();
            let part = |shift: u32| {
                let c = f64::from((argb >> shift & 0xff) as u8) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_theme_can_be_read_on_the_phone() {
        for t in themes() {
            let look: Value = hubba_core::serde_json::from_str(&describe(t.id).unwrap()).unwrap();
            let check = |ink, on, least| {
                let c = contrast(&look, ink, on);
                assert!(c >= least, "{}: {ink} on {on} is only {c:.1}", t.id);
            };
            for on in ["page", "card", "lifted"] {
                check("text", on, 7.0);
                for ink in ["muted", "accent", "good", "warning", "high"] {
                    check(ink, on, 3.0);
                }
            }
            for (ink, on) in [
                ("text", "button"),
                ("text", "field"),
                ("on_accent", "accent"),
                ("on_danger", "danger"),
                ("on_chosen", "chosen"),
                ("muted", "choices"),
                ("text", "choices"),
                ("side", "choices"),
                ("on_side_chosen", "side_chosen"),
                ("accent", "bar"),
                ("muted", "bar"),
            ] {
                check(ink, on, 3.0);
            }
            check("accent", "unfilled", 1.5);
        }
    }

    /// What Android shows before the app is drawn can't come from here.
    #[test]
    fn android_knows_every_theme() {
        let xml = include_str!("../../app/src/main/res/values/themes.xml");
        let kotlin = include_str!("../../app/src/main/kotlin/io/github/nidllah/hubba/Themes.kt");
        for t in themes() {
            let [r, g, b, _] = palette(t.id).unwrap().bg.to_array();
            let (id, name) = (t.id, t.name);
            for (text, part) in [
                (
                    xml,
                    format!(r##"<color name="{id}">#{r:02X}{g:02X}{b:02X}</color>"##),
                ),
                (
                    xml,
                    format!(
                        r#"<style name="{name}" parent="App"><item name="android:windowBackground">@color/{id}</item></style>"#
                    ),
                ),
                (kotlin, format!(r#""{id}" -> R.style.{name}"#)),
            ] {
                assert!(text.contains(&part), "missing: {part}");
            }
        }
    }

    #[test]
    fn every_theme_has_what_the_app_draws_with() {
        for t in themes() {
            let look: Value = hubba_core::serde_json::from_str(&describe(t.id).unwrap()).unwrap();
            assert_eq!(look["id"], t.id);
            for font in look["font"].as_object().unwrap().keys() {
                assert!(file(t.id, &format!("font/{font}")).is_some());
            }
        }
        assert!(describe("no such theme").is_none() && file("fjord", "nothing").is_none());
        let fjord: Value = hubba_core::serde_json::from_str(&describe("fjord").unwrap()).unwrap();
        assert_eq!(fjord["color"]["accent"], 0xff76_d6f4_u32.cast_signed());
    }
}
