//! Fjord: dark blue and still, with one light blue for what you are working on.

use egui::{Color32, Shadow};

use super::look::{
    BoardColors, Corners, Details, Font, Fonts, NoteColors, Palette, Pictures, SidebarArt,
    TextSizes, Theme, Wordmark,
};
use super::style::{Count, Label, Nav, OpenCard, OpenNumber, Statuses, Style};
use super::{hex, Ink};

/// DM Sans (SIL OFL 1.1, see `OFL.txt` beside it), every weight in one file.
const DM_SANS: &[u8] = include_bytes!("../../assets/themes/fjord/dm-sans.ttf");

const fn dm_sans(name: &'static str, weight: f32) -> Option<Font> {
    Some(Font {
        name,
        file: DM_SANS,
        weight: Some(weight),
        scale: 1.0,
    })
}

pub static FJORD: Theme = Theme {
    id: "fjord",
    name: "Fjord",
    dark: true,
    palette,
    details: [
        Details::tuned(0.78, 0.70, 0.65, 0.75),
        Details::tuned(0.57, 0.48, 0.44, 0.55),
        Details::tuned(0.37, 0.30, 0.26, 0.36),
    ],
    fonts: Fonts {
        body: dm_sans("fjord-body", 450.0),
        heading: dm_sans("fjord-heading", 700.0),
        bold: dm_sans("fjord-bold", 650.0),
        card: dm_sans("fjord-card", 560.0),
        mono: None,
    },
    pictures: Pictures {
        logo: Some(include_bytes!("../../assets/themes/fjord/logo.png")),
        wordmark: Some(Wordmark {
            png: include_bytes!("../../assets/themes/fjord/wordmark.png"),
            height: 42.0,
        }),
        sidebar: Some(SidebarArt {
            png: include_bytes!("../../assets/themes/fjord/sidebar.png"),
            above_bottom: 135.0,
        }),
    },
    name_font: Some(include_bytes!("../../assets/themes/fjord/name.ttf")),
};

fn palette(_: Color32) -> Palette {
    let accent = hex(0x76D6F4);
    let (text, muted) = (hex(0xE9F1F8), hex(0xA5B8C9));
    let (success, warning) = (hex(0x77DFB0), hex(0xFFAB83));
    let (panel, line, deep) = (hex(0x1B2A38), hex(0x304353), hex(0x101A25));
    Palette {
        bg: hex(0x101922),
        sidebar: hex(0x0D151D),
        panel,
        column: hex(0x14202C),
        line,
        text,
        bold: text,
        muted,
        chip: hex(0x213242),
        success,
        warning,
        danger: hex(0xFF8A85),
        on_fill: hex(0x10212C),
        field: deep,
        search: deep,
        outline: line,
        hover: hex(0x2B4154),
        nav_on: hex(0x203D50),
        nav_on_text: accent,
        side: hex(0x14212E),
        title_start: muted,
        high: warning,
        high_fill: hex(0x3C3030),
        note: NoteColors {
            fill: [panel; 2],
            name: [accent, hex(0xD9BDFA)],
            line: hex(0x2A3B4B),
        },
        board: BoardColors {
            columns: [hex(0x14202C); 3],
            status: [muted, accent, success],
            new_task: panel,
            card: panel,
            card_hover: hex(0x213343),
            card_line: line,
            card_selected: hex(0x1B3546),
            card_selected_line: accent,
            open_text: text,
            card_shadow: Shadow {
                offset: [0, 2],
                blur: 5,
                spread: 0,
                color: Color32::from_black_alpha(46),
            },
        },
        corner: Corners {
            nav: 8,
            main_button: 8,
            card: 12,
            column: 16,
            dialog: 14,
            tag: 5,
            pill: 8,
            ..Corners::HUBBA
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Ring,
            open_number: OpenNumber::Dot,
            count: Count::Badge,
            label: Label::Line,
            statuses: Statuses::Switch,
            nav: Nav::Outlined(hex(0x355466)),
            title_spacing: -0.5,
            coloured: true,
        },
        ink: Some(Ink {
            lightness: 0.82,
            chroma: 0.105,
            fill: 0.12,
        }),
        ..Palette::dark(accent)
    }
}
