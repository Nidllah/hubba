//! The symbol font bundled with hubba.
//!
//! egui's own fonts cover letters but not the small symbols hubba uses as icons
//! (`⏷ ✕ ⧉ ⚠ ⏻ …`). Without a font of our own, egui falls back to the system fonts:
//! Linux usually has them, Windows often doesn't, and the icon shows up as a square.
//! `assets/fonts/hubba-symbols.ttf` is a 7 KB subset of Noto Sans Symbols 2,
//! Noto Sans Math and Noto Sans Symbols (SIL OFL 1.1, see `assets/fonts/OFL.txt`)
//! with exactly the symbols below, so every icon looks the same on every computer.
//!
//! Pictures like 🔒 📁 🗑 (U+1F000 and up) are left to the system's colour emoji font.
//! Using a new symbol in the UI? The `every_ui_symbol_has_a_glyph` test fails until it
//! is in the font; `assets/fonts/README.md` says how to rebuild it.

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{FontData, FontFamily};

/// The bundled symbol font (a TrueType file).
pub const SYMBOLS_TTF: &[u8] = include_bytes!("../assets/fonts/hubba-symbols.ttf");

/// The letters of the "hubba" name in the sidebar: Nunito ExtraBold (SIL OFL 1.1, see
/// `assets/fonts/OFL-Nunito.txt`), cut down to the letters h, u, b, a (T-58).
pub const WORDMARK_TTF: &[u8] = include_bytes!("../assets/fonts/hubba-wordmark.ttf");

/// The font family for the "hubba" name. It has only the letters h, u, b and a.
pub fn wordmark() -> FontFamily {
    FontFamily::Name("hubba-wordmark".into())
}

/// Add the symbol font to `ctx`, after egui's own fonts and before the system fonts.
/// Call once per window, when it is created.
pub fn install(ctx: &egui::Context) {
    let families = [FontFamily::Proportional, FontFamily::Monospace]
        .into_iter()
        .map(|family| InsertFontFamily {
            family,
            priority: FontPriority::Lowest,
        })
        .collect();
    ctx.add_font(FontInsert::new(
        "hubba-symbols",
        FontData::from_static(SYMBOLS_TTF),
        families,
    ));
    ctx.add_font(FontInsert::new(
        "hubba-wordmark",
        FontData::from_static(WORDMARK_TTF),
        vec![InsertFontFamily {
            family: wordmark(),
            priority: FontPriority::Highest,
        }],
    ));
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
                for (n, line) in text.lines().enumerate() {
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    for c in line.chars().filter(|c| !c.is_ascii()) {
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
    fn symbol_font_has_the_dropdown_arrow() {
        assert!(has_glyph(SYMBOLS_TTF, '⏷'));
        assert!(has_glyph(SYMBOLS_TTF, '✕'));
        assert!(has_glyph(SYMBOLS_TTF, '⧉'));
    }
}
