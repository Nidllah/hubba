//! Sorbet: light, round and friendly, with a colour for every column.

use egui::{Color32, CornerRadius, Shadow};

use super::look::{
    AppIcon, BoardColors, Corners, Details, Font, Fonts, NoteColors, Palette, Pictures, SidebarArt,
    TextSizes, Theme, Wordmark,
};
use super::style::{
    Author, Count, Label, Nav, Note, OpenCard, OpenNumber, Search, SideEdge, Statuses, Style, Tag,
};
use super::{hex, GlassLook, Ink};

/// Nunito (SIL OFL 1.1, see `OFL.txt` beside it), every weight in one file.
const NUNITO: &[u8] = include_bytes!("../../assets/themes/sorbet/nunito.ttf");

const fn nunito(name: &'static str, weight: f32) -> Font {
    Font::new(name, NUNITO).weight(weight)
}

pub static SORBET: Theme = Theme {
    id: "sorbet",
    name: "Sorbet",
    dark: false,
    palette,
    details: [
        Details::tuned(0.88, 0.86, 0.90, 0.93),
        Details::tuned(0.70, 0.64, 0.66, 0.74),
        Details::tuned(0.50, 0.43, 0.40, 0.52),
    ],
    fonts: Fonts {
        body: Some(nunito("sorbet-body", 550.0)),
        heading: Some(nunito("sorbet-heading", 850.0)),
        bold: Some(nunito("sorbet-bold", 800.0)),
        card: Some(nunito("sorbet-card", 750.0)),
        italic: None,
        label: Some(nunito("sorbet-label", 700.0)),
        mono: None,
    },
    pictures: Pictures {
        logo: Some(include_bytes!("../../assets/themes/sorbet/logo.png")),
        wordmark: Some(Wordmark {
            png: include_bytes!("../../assets/themes/sorbet/wordmark.png"),
            height: 42.0,
        }),
        sidebar: Some(SidebarArt {
            png: include_bytes!("../../assets/themes/sorbet/sidebar.png"),
            above_bottom: 134.0,
            // The sun.
            focus: 0.69,
        }),
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/sorbet/icon.png"),
            small: include_bytes!("../../assets/themes/sorbet/icon-small.png"),
        }),
    },
    glass: Some(GlassLook {
        picture: include_bytes!("../../assets/themes/sorbet/background.jpg"),
        small: include_bytes!("../../assets/themes/sorbet/background-small.jpg"),
        card: hex(0xFFFFFF),
        side: hex(0xE8F0FF),
        open: hex(0xFFFFFF),
        open_cover: [0.98, 0.6],
        lift: 1.0,
    }),
    name_font: Some(include_bytes!("../../assets/themes/sorbet/name.ttf")),
};

fn palette(_: Color32) -> Palette {
    let accent = hex(0x3156CC);
    let (text, muted) = (hex(0x202E52), hex(0x536485));
    let (success, warning) = (hex(0x187454), hex(0xB33924));
    let line = hex(0xCBD8EE);
    let soft = hex(0xF3F6FE);
    let white = Color32::WHITE;
    Palette {
        bg: hex(0xF7F8FD),
        sidebar: hex(0xE4EDFF),
        panel: white,
        column: hex(0xEEF3FE),
        line,
        text,
        bold: text,
        muted,
        chip: hex(0xEBF0FD),
        button: hex(0xEBF0FD),
        accent,
        success,
        warning,
        danger: hex(0xC62F2F),
        on_fill: white,
        field: hex(0xF1F4FC),
        search: white,
        label: muted,
        nav_text: muted,
        hover: hex(0xDCE5FB),
        nav_on: accent,
        nav_on_text: white,
        side: white,
        title_start: muted,
        high: warning,
        high_fill: hex(0xFFE8D9),
        note: NoteColors {
            fill: [soft, hex(0xFFF3EA)],
            name: [accent, hex(0xAB5021)],
            line: Color32::TRANSPARENT,
            edge: [accent, hex(0xAB5021)],
        },
        shadow: Color32::from_black_alpha(36),
        board: BoardColors {
            columns: [hex(0xFCEBE2), hex(0xE7EFFE), hex(0xDFF4EC)],
            line: Color32::TRANSPARENT,
            status: [hex(0xB3532B), accent, success],
            new_task: hex(0xEBF0FD),
            card: white,
            card_hover: hex(0xFAFBFF),
            card_line: white,
            card_done: Color32::from_white_alpha(178),
            card_selected: white,
            card_selected_line: accent,
            card_selected_hover: hex(0xF6F8FF),
            open_text: text,
            card_shadow: Shadow {
                offset: [0, 3],
                blur: 7,
                spread: 0,
                color: Color32::from_rgba_unmultiplied_const(0x29, 0x4F, 0xA5, 26),
            },
        },
        corner: Corners {
            tick: 5,
            small: 10,
            nav: 19,
            sign: 14,
            button: CornerRadius::same(15),
            choices: CornerRadius::same(15),
            search: 18,
            main_button: 15,
            choice: 16,
            menu: 16,
            card: 20,
            note: CornerRadius {
                nw: 5,
                ne: 17,
                sw: 17,
                se: 17,
            },
            column: 26,
            dialog: 22,
            ..Corners::HUBBA
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Ring(2.5),
            open_number: OpenNumber::Label,
            count: Count::Light,
            label: Label::Spaced,
            statuses: Statuses::Switch(4),
            nav: Nav::Raised(Color32::from_rgba_unmultiplied_const(0x31, 0x56, 0xCC, 48)),
            tag: Tag::Fill,
            note: Note::Box,
            author: Author::Bold,
            search: Search::Raised(Color32::from_rgba_unmultiplied_const(0x16, 0x28, 0x58, 30)),
            side: SideEdge::Round(25),
            title_spacing: -0.4,
            coloured: true,
            ..Style::PLAIN
        },
        ink: Some(Ink {
            lightness: 0.46,
            chroma: 0.14,
            fill: 0.11,
        }),
        ..Palette::light(accent)
    }
}
