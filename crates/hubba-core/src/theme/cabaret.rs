//! Cabaret: a theatre at night. Wine red and warm gold, and cards like tickets.

use egui::{Color32, CornerRadius, Shadow};

use super::look::{
    AppIcon, BoardColors, Corners, Details, Font, Fonts, NoteColors, Palette, Pictures, SidebarArt,
    TextSizes, Theme, Wordmark,
};
use super::style::{
    Author, ColumnHead, Count, Label, Nav, Note, OpenCard, OpenNumber, Search, SideEdge, Statuses,
    Style, Tag, TitleStart,
};
use super::{hex, GlassLook, Ink};

/// Outfit and Fraunces (SIL OFL 1.1, see the licences beside them). The Fraunces files hold
/// one weight each, cut from the original ones.
const OUTFIT: &[u8] = include_bytes!("../../assets/themes/cabaret/outfit.ttf");
const FRAUNCES: &[u8] = include_bytes!("../../assets/themes/cabaret/fraunces.ttf");
const ITALIC: &[u8] = include_bytes!("../../assets/themes/cabaret/fraunces-italic.ttf");

const fn outfit(name: &'static str, weight: f32) -> Font {
    Font::new(name, OUTFIT).weight(weight)
}

pub static CABARET: Theme = Theme {
    id: "cabaret",
    name: "Cabaret",
    dark: true,
    palette,
    details: [
        Details::tuned(0.69, 0.68, 0.63, 0.72),
        Details::tuned(0.51, 0.47, 0.42, 0.53),
        Details::tuned(0.33, 0.29, 0.25, 0.34),
    ],
    fonts: Fonts {
        body: Some(outfit("cabaret-body", 400.0)),
        heading: Some(Font::new("cabaret-heading", FRAUNCES)),
        bold: Some(outfit("cabaret-bold", 600.0)),
        card: Some(Font::new("cabaret-card", FRAUNCES)),
        italic: Some(Font::new("cabaret-italic", ITALIC)),
        label: Some(outfit("cabaret-label", 480.0)),
        mono: None,
    },
    pictures: Pictures {
        logo: Some(include_bytes!("../../assets/themes/cabaret/logo.png")),
        wordmark: Some(Wordmark {
            png: include_bytes!("../../assets/themes/cabaret/wordmark.png"),
            height: 42.0,
        }),
        sidebar: Some(SidebarArt {
            png: include_bytes!("../../assets/themes/cabaret/sidebar.png"),
            above_bottom: 161.0,
            // The moon.
            focus: 0.42,
        }),
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/cabaret/icon.png"),
            small: include_bytes!("../../assets/themes/cabaret/icon-small.png"),
        }),
    },
    glass: Some(GlassLook {
        picture: include_bytes!("../../assets/themes/cabaret/background.jpg"),
        small: include_bytes!("../../assets/themes/cabaret/background-small.jpg"),
        card: hex(0x5C303A),
        side: hex(0x341821),
        open: hex(0xC48C54),
        open_cover: [0.42, 0.26],
        lift: 1.7,
    }),
    name_font: Some(include_bytes!("../../assets/themes/cabaret/name.ttf")),
};

fn palette(_: Color32) -> Palette {
    let accent = hex(0xF3C78D);
    let (text, muted) = (hex(0xFFEFE0), hex(0xD2B7B0));
    let (success, warning) = (hex(0x9BD8B0), hex(0xFF9D90));
    let (bg, panel, line) = (hex(0x21191D), hex(0x35292D), hex(0x5C4145));
    let column = hex(0x291F24);
    Palette {
        bg,
        sidebar: hex(0x301C23),
        panel,
        column,
        line,
        text,
        bold: text,
        muted,
        chip: hex(0x402D32),
        button: hex(0x402D32),
        accent,
        success,
        warning,
        danger: hex(0xFF7F78),
        on_fill: hex(0x341E19),
        field: hex(0x231A1E),
        search: hex(0x2C2226),
        label: hex(0xEAC391),
        nav_text: muted,
        outline: line,
        hover: hex(0x523A40),
        nav_on: hex(0x492C31),
        nav_on_text: accent,
        side: hex(0x2A1D22),
        title_start: accent,
        high: warning,
        note: NoteColors {
            fill: [hex(0x39282E); 2],
            name: [accent; 2],
            line,
            edge: [accent, success],
        },
        board: BoardColors {
            columns: [column; 3],
            line: Color32::TRANSPARENT,
            status: [muted, accent, success],
            new_task: panel,
            card: panel,
            card_hover: hex(0x403136),
            card_line: line,
            card_done: panel,
            card_selected: hex(0x4A342E),
            card_selected_line: accent,
            card_selected_hover: hex(0x553D35),
            open_text: text,
            card_shadow: Shadow {
                offset: [0, 3],
                blur: 6,
                spread: 0,
                color: Color32::from_black_alpha(56),
            },
        },
        corner: Corners {
            small: 5,
            nav: 4,
            sign: 5,
            button: CornerRadius::same(6),
            choices: CornerRadius::same(17),
            search: 18,
            main_button: 6,
            choice: 6,
            menu: 8,
            card: 8,
            note: CornerRadius::same(6),
            column: 9,
            dialog: 10,
            pill: CornerRadius::same(6),
            ..Corners::HUBBA
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Double,
            open_number: OpenNumber::Diamond,
            count: Count::Italic,
            label: Label::Diamond,
            statuses: Statuses::Row(9),
            nav: Nav::Diamond(hex(0x906750)),
            tag: Tag::Outline,
            column: ColumnHead::Band {
                fill: hex(0x302226),
                line: hex(0x71524B),
            },
            column_title: Some(17.0),
            column_pad: 10,
            note: Note::Box,
            author: Author::Italic,
            search: Search::Outline(hex(0x64494A)),
            side: SideEdge::Double(hex(0x846359)),
            tear_line: Some(hex(0x84635B)),
            title_start: TitleStart::Italic,
            title_spacing: -0.3,
            coloured: true,
            ..Style::PLAIN
        },
        ink: Some(Ink {
            lightness: 0.82,
            chroma: 0.1,
            fill: 0.14,
        }),
        ..Palette::dark(accent)
    }
}
