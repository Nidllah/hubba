//! The desktop's themes, for the app to draw with: the same colours, corners, text sizes,
//! fonts and pictures (`hubba_core::theme`), under the names the app uses.
//!
//! The app never writes a colour, a corner or a text size of its own (`Look.kt`), so a
//! theme that is added to [`THEMES`] works in all of it.

use hubba_core::egui::Color32;
use hubba_core::serde_json::{json, Map, Value};
use hubba_core::theme::{Font, Palette, Strength, Theme, FJORD};

/// The themes that are in the app. Each brings its fonts and pictures along.
static THEMES: [&Theme; 1] = [&FJORD];

fn find(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id).copied()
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
    // (The accent is for hubba's own two themes, where the person picks it.)
    Some(find(id)?.palette(Color32::from_rgb(0x4c, 0x8d, 0xff), Strength::Medium))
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
            "text": color(p.text),
            "muted": color(p.muted),
            "button": color(p.button),
            "pressed": color(p.hover),
            "accent": color(p.accent),
            "on_accent": color(p.on_accent(true)),
            "good": color(p.success),
            "warning": color(p.warning),
            "high": color(p.high),
            "danger": color(p.danger),
            "on_danger": color(p.on_fill),
            "field": color(p.field_on_panel()),
            // A few choices beside each other, and the chosen one.
            "choices": color(p.column),
            "chosen": color(p.nav_on),
            "on_chosen": color(p.nav_on_text),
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

    #[test]
    fn every_theme_has_what_the_app_draws_with() {
        for t in THEMES {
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
