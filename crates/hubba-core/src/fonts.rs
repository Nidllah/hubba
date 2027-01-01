//! The fonts: hubba's bundled symbols, and those a theme brings.
//!
//! egui's own fonts cover letters but not the small symbols hubba uses as icons
//! (`⏷ ✕ ⧉ ⚠ ⏻ …`). Without a font of our own, egui falls back to the system fonts:
//! Linux usually has them, Windows often doesn't, and the icon shows up as a square.
//! `assets/fonts/hubba-symbols.ttf` is a 7 KB subset of Noto Sans Symbols 2,
//! Noto Sans Math and Noto Sans Symbols (SIL OFL 1.1, see `assets/fonts/OFL.txt`)
//! with exactly the symbols below, so every icon looks the same on every computer.
//!
//! For a lock, a folder and the like, use [`crate::signs`], not an emoji: emojis are left to
//! the system's font, which draws them in full colour. Only people and the AI write those.
//! Using a new symbol in the UI? The `every_ui_symbol_has_a_glyph` test fails until it
//! is in the font; `assets/fonts/README.md` says how to rebuild it.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

use crate::theme::{Font, Fonts, Theme, THEMES};

/// The bundled symbol font (a TrueType file).
pub const SYMBOLS_TTF: &[u8] = include_bytes!("../assets/fonts/hubba-symbols.ttf");

/// The letters of the "hubba" name in the sidebar: Nunito ExtraBold (SIL OFL 1.1, see
/// `assets/fonts/OFL-Nunito.txt`), cut down to the letters h, u, b, a (T-58).
pub const WORDMARK_TTF: &[u8] = include_bytes!("../assets/fonts/hubba-wordmark.ttf");

/// The font family for the "hubba" name. It has only the letters h, u, b and a.
pub fn wordmark() -> FontFamily {
    FontFamily::Name("hubba-wordmark".into())
}

/// The font family for titles. Use it through [`crate::theme::ThemedText::title`].
pub(crate) fn heading() -> FontFamily {
    FontFamily::Name("hubba-heading".into())
}

/// The font family for bold text. Use it through [`crate::theme::ThemedText::bold`].
pub(crate) fn bold() -> FontFamily {
    FontFamily::Name("hubba-bold".into())
}

/// The font family for the titles of cards. Use it through
/// [`crate::theme::ThemedText::card_title`].
pub(crate) fn card() -> FontFamily {
    FontFamily::Name("hubba-card".into())
}

/// The font family for text with a voice of its own. Use it through
/// [`crate::theme::ThemedText::italic`].
pub(crate) fn italic() -> FontFamily {
    FontFamily::Name("hubba-italic".into())
}

/// The font family for buttons, tags and the sidebar. Use it through
/// [`crate::theme::Palette::label_font`]; buttons have it by themselves.
pub(crate) fn label() -> FontFamily {
    FontFamily::Name("hubba-label".into())
}

/// The font family for one theme's name in Settings. It has only those letters.
pub fn theme_name(theme: &Theme) -> FontFamily {
    match theme.name_font {
        Some(_) => FontFamily::Name(theme.id.into()),
        None => bold(),
    }
}

/// Give `ctx` the fonts of a theme. Call it when a window is created ([`Fonts::HUBBA`]) and
/// when the theme changes; the new fonts are there from the next frame.
pub fn install(ctx: &egui::Context, theme: &Fonts) {
    ctx.set_fonts(definitions(theme));
}

/// The theme's fonts first, then egui's own letters, then hubba's symbols (and after those
/// the system's fonts). Every family always exists, whatever the theme: egui panics on text
/// in a family it doesn't know.
fn definitions(theme: &Fonts) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let mut add = |name: &str, data: FontData| {
        defs.font_data.insert(name.to_owned(), Arc::new(data));
        name.to_owned()
    };
    let symbols = add("hubba-symbols", FontData::from_static(SYMBOLS_TTF));
    let hubba = add("hubba-wordmark", FontData::from_static(WORDMARK_TTF));
    let mut own = |font: Option<Font>| font.map(|f| add(f.name, data(&f)));
    let (body, heading_font, bold_font) = (own(theme.body), own(theme.heading), own(theme.bold));
    let (card_font, mono) = (own(theme.card), own(theme.mono));
    let (italic_font, label_font) = (own(theme.italic), own(theme.label));

    for (family, first) in [
        (FontFamily::Proportional, body),
        (FontFamily::Monospace, mono),
    ] {
        let list = defs.families.entry(family).or_default();
        list.splice(0..0, first);
        list.push(symbols.clone());
    }
    // Letters a heading or bold font lacks come from the body text's fonts.
    let text = defs.families[&FontFamily::Proportional].clone();
    for (family, first) in [
        (heading(), heading_font),
        (bold(), bold_font),
        (card(), card_font),
        (italic(), italic_font),
        (label(), label_font),
    ] {
        let list = first.into_iter().chain(text.iter().cloned()).collect();
        defs.families.insert(family, list);
    }
    defs.families.insert(wordmark(), vec![hubba]);
    for theme in THEMES {
        if let Some(file) = theme.name_font {
            let font = Arc::new(FontData::from_static(file));
            defs.font_data.insert(theme.id.to_owned(), font);
            defs.families
                .insert(theme_name(theme), vec![theme.id.to_owned()]);
        }
    }
    defs
}

fn data(font: &Font) -> FontData {
    let mut data = FontData::from_static(font.file);
    data.tweak.scale = font.scale;
    if let Some(weight) = font.weight {
        data.tweak.coords.push(b"wght", weight);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::Path;

    fn has_glyph(font: &[u8], c: char) -> bool {
        ttf_parser::Face::parse(font, 0)
            .expect("valid font")
            .glyph_index(c)
            .is_some()
    }

    /// Every non-ASCII character in the source files, with the first place it appears.
    /// Comment lines are skipped (they are never drawn).
    fn characters_in(dir: &Path, found: &mut BTreeMap<char, String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target") {
                    characters_in(&path, found);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let mut tests = false;
                for (n, line) in text.lines().enumerate() {
                    // What a test writes is never drawn in the window.
                    tests |= line.starts_with("mod tests {") || line.contains(") mod tests {");
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    for c in line.chars().filter(|c| !c.is_ascii()) {
                        if tests && c as u32 >= 0x1F000 {
                            continue;
                        }
                        found
                            .entry(c)
                            .or_insert_with(|| format!("{}:{}", path.display(), n + 1));
                    }
                }
            }
        }
    }

    /// A symbol that only the system fonts have turns into a square on some computers
    /// (T-48: the "⏷" arrows on Windows). Every character the UI uses must be in
    /// egui's own text font or in hubba's symbol font.
    #[test]
    #[cfg_attr(miri, ignore)] // reads all source code: far too slow in the interpreter
    fn every_ui_symbol_has_a_glyph() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut found = BTreeMap::new();
        for dir in ["crates", "plugins"] {
            characters_in(&root.join(dir), &mut found);
        }
        assert!(
            found.contains_key(&'⏷'),
            "the scan should see the UI's symbols"
        );
        let ubuntu = epaint_default_fonts::UBUNTU_LIGHT;
        let missing: Vec<String> = found
            .iter()
            .filter(|(c, _)| (**c as u32) < 0x1F000) // colour emoji come from the system
            .filter(|(c, _)| !has_glyph(ubuntu, **c) && !has_glyph(SYMBOLS_TTF, **c))
            .map(|(c, at)| format!("{c} (U+{:04X}) at {at}", *c as u32))
            .collect();
        assert!(
            missing.is_empty(),
            "these characters have no glyph in hubba's fonts and may show as squares; \
             add them to assets/fonts/hubba-symbols.ttf (see assets/fonts/README.md):\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn every_sign_is_in_the_symbol_font() {
        for sign in crate::signs::ALL {
            let c = sign.chars().next().unwrap();
            assert!(has_glyph(SYMBOLS_TTF, c), "U+{:04X}", c as u32);
            for theme in &THEMES {
                let fonts = &theme.fonts;
                let own = [&fonts.body, &fonts.label, &fonts.heading, &fonts.bold];
                for font in own.into_iter().flatten() {
                    assert!(!has_glyph(font.file, c), "{} has its own", font.name);
                }
            }
        }
    }

    /// An emoji is drawn in full colour on Windows and macOS, among signs that are thin
    /// lines. The plugins' own texts must use [`crate::signs`].
    #[test]
    fn the_plugins_draw_signs_and_not_emojis() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
        let mut found = BTreeMap::new();
        characters_in(&root, &mut found);
        let emojis: Vec<_> = (found.iter())
            .filter(|(c, _)| (**c as u32) >= 0x1F000)
            .collect();
        assert!(emojis.is_empty(), "use hubba_core::signs: {emojis:?}");
    }

    /// Every family a theme can change is known to egui, with the theme's font first and
    /// hubba's symbols still behind it.
    #[test]
    fn a_theme_can_bring_fonts() {
        let font = |name| Font {
            name,
            file: WORDMARK_TTF,
            weight: Some(700.0),
            scale: 1.1,
        };
        let first = |defs: &FontDefinitions, family| defs.families[&family][0].clone();
        let plain = definitions(&Fonts::HUBBA);
        assert_eq!(first(&plain, wordmark()), "hubba-wordmark");
        assert_eq!(
            plain.families[&heading()],
            plain.families[&FontFamily::Proportional],
            "without a heading font, titles look like other text"
        );
        let own = definitions(&Fonts {
            body: Some(font("t-body")),
            heading: Some(font("t-heading")),
            bold: None,
            card: None,
            italic: None,
            label: None,
            mono: Some(font("t-mono")),
        });
        assert_eq!(first(&own, FontFamily::Proportional), "t-body");
        assert_eq!(first(&own, heading()), "t-heading");
        assert_eq!(first(&own, bold()), "t-body");
        assert_eq!(first(&own, FontFamily::Monospace), "t-mono");
        assert_eq!(first(&own, wordmark()), "hubba-wordmark");
        for family in [FontFamily::Proportional, heading(), bold(), card()] {
            assert!(own.families[&family].contains(&"hubba-symbols".to_owned()));
        }
    }

    /// A theme's name in Settings is written in a font with only the letters it needs.
    #[test]
    fn every_theme_can_write_its_name() {
        for theme in THEMES {
            let Some(font) = theme.name_font else {
                continue;
            };
            for c in theme.name.chars() {
                assert!(has_glyph(font, c), "{}: no {c:?}", theme.name);
            }
        }
    }

    #[test]
    fn symbol_font_has_the_dropdown_arrow() {
        assert!(has_glyph(SYMBOLS_TTF, '⏷'));
        assert!(has_glyph(SYMBOLS_TTF, '✕'));
        assert!(has_glyph(SYMBOLS_TTF, '⧉'));
    }
}
