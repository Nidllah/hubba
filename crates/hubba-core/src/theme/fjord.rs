//! Fjord: dark blue and still, with one light blue for what you are working on.

use egui::{Color32, CornerRadius, Shadow};

use super::look::{
    AppIcon, BoardColors, Corners, Details, Font, Fonts, NoteColors, Palette, Pictures, SidebarArt,
    TextSizes, Theme, Wordmark,
};
use super::style::{Author, Count, Label, Nav, OpenCard, OpenNumber, Statuses, Style};
use super::{hex, GlassLook, Ink};

/// DM Sans (SIL OFL 1.1, see `OFL.txt` beside it), every weight in one file.
const DM_SANS: &[u8] = include_bytes!("../../assets/themes/fjord/dm-sans.ttf");

const fn dm_sans(name: &'static str, weight: f32) -> Font {
    Font::new(name, DM_SANS).weight(weight)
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
        body: Some(dm_sans("fjord-body", 450.0)),
        heading: Some(dm_sans("fjord-heading", 700.0)),
        bold: Some(dm_sans("fjord-bold", 650.0)),
        card: Some(dm_sans("fjord-card", 560.0)),
        ..Fonts::HUBBA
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
            // The ring.
            focus: 0.58,
        }),
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/fjord/icon.png"),
            small: include_bytes!("../../assets/themes/fjord/icon-small.png"),
        }),
    },
    glass: Some(GlassLook {
        picture: include_bytes!("../../assets/themes/fjord/background.jpg"),
        small: include_bytes!("../../assets/themes/fjord/background-small.jpg"),
        card: hex(0x1E3A52),
        side: hex(0x0D1E2C),
        open: hex(0x46AAD7),
        open_cover: [0.42, 0.26],
        lift: 2.0,
    }),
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
        button: hex(0x213242),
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
        label: muted,
        nav_text: muted,
        title_start: muted,
        high: warning,
        high_fill: hex(0x3C3030),
        note: NoteColors {
            fill: [panel; 2],
            name: [accent, success],
            line: hex(0x2A3B4B),
            edge: [accent, success],
        },
        board: BoardColors {
            columns: [hex(0x14202C); 3],
            line,
            status: [muted, accent, success],
            new_task: panel,
            card: panel,
            card_hover: hex(0x213343),
            card_line: line,
            card_done: panel,
            card_selected: hex(0x1B3546),
            card_selected_hover: hex(0x20405A),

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
            tag: CornerRadius::same(5),
            note: CornerRadius::same(12),
            pill: CornerRadius::same(8),
            ..Corners::HUBBA
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Ring(2.0),
            open_number: OpenNumber::Dot,
            count: Count::Badge,
            label: Label::Line,
            statuses: Statuses::Switch(4),
            nav: Nav::Outlined(hex(0x355466)),
            title_spacing: -0.5,
            coloured: true,
            author: Author::Bold,
            ..Style::PLAIN
        },
        ink: Some(Ink {
            lightness: 0.82,
            chroma: 0.105,
            fill: 0.12,
        }),
        ..Palette::dark(accent)
    }
}
