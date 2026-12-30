//! Folio: a field book. Paper, green ink, titles in a serif font and tags shaped like leaves.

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

/// Source Sans 3 and Source Serif 4 (SIL OFL 1.1, see the licences beside them). The serif
/// files hold one weight each, cut from the original ones.
const SANS: &[u8] = include_bytes!("../../assets/themes/folio/source-sans.ttf");
const SERIF: &[u8] = include_bytes!("../../assets/themes/folio/source-serif.ttf");
const ITALIC: &[u8] = include_bytes!("../../assets/themes/folio/serif-italic.ttf");

/// These letters are small for their size.
const fn sans(name: &'static str, weight: f32) -> Font {
    Font::new(name, SANS).weight(weight).scale(1.07)
}

pub static FOLIO: Theme = Theme {
    id: "folio",
    name: "Folio",
    dark: false,
    palette,
    details: [
        Details::tuned(0.81, 0.84, 0.87, 0.92),
        Details::tuned(0.65, 0.63, 0.64, 0.73),
        Details::tuned(0.45, 0.42, 0.39, 0.51),
    ],
    fonts: Fonts {
        body: Some(sans("folio-body", 450.0)),
        heading: Some(Font::new("folio-heading", SERIF).scale(1.05)),
        bold: Some(sans("folio-bold", 650.0)),
        card: Some(Font::new("folio-card", SERIF).scale(1.03)),
        italic: Some(Font::new("folio-italic", ITALIC).scale(1.05)),
        label: Some(sans("folio-label", 550.0)),
        mono: None,
    },
    pictures: Pictures {
        logo: Some(include_bytes!("../../assets/themes/folio/logo.png")),
        wordmark: Some(Wordmark {
            png: include_bytes!("../../assets/themes/folio/wordmark.png"),
            height: 42.0,
        }),
        sidebar: Some(SidebarArt {
            png: include_bytes!("../../assets/themes/folio/sidebar.png"),
            above_bottom: 172.0,
            // The stem.
            focus: 0.34,
        }),
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/folio/icon.png"),
            small: include_bytes!("../../assets/themes/folio/icon-small.png"),
        }),
    },
    glass: Some(GlassLook {
        picture: include_bytes!("../../assets/themes/folio/background.jpg"),
        small: include_bytes!("../../assets/themes/folio/background-small.jpg"),
        card: hex(0xFFFEF6),
        side: hex(0xEAEEDE),
        open: hex(0xC4DEC4),
        open_cover: [0.9, 0.5],
        lift: 1.0,
    }),
    name_font: Some(include_bytes!("../../assets/themes/folio/name.ttf")),
};

/// Like a leaf: round where the stalk and the tip are not.
const fn leaf(round: u8, sharp: u8) -> CornerRadius {
    CornerRadius {
        nw: round,
        ne: sharp,
        sw: sharp,
        se: round,
    }
}

fn palette(_: Color32) -> Palette {
    let accent = hex(0x16604B);
    let (text, muted) = (hex(0x1C302A), hex(0x53645B));
    let (success, warning) = (hex(0x347052), hex(0xAC402D));
    let (bg, paper, line) = (hex(0xF7F5EB), hex(0xFFFEF7), hex(0xC8CEBD));
    let column = hex(0xF4F3E8);
    let note = hex(0xE9EEDD);
    Palette {
        bg,
        sidebar: hex(0xEAEDE0),
        panel: paper,
        column,
        line,
        text,
        bold: text,
        muted,
        chip: hex(0xE9EEDD),
        button: hex(0xFFFEF7),
        accent,
        success,
        warning,
        danger: hex(0xB3261E),
        on_fill: Color32::WHITE,
        field: paper,
        search: Color32::TRANSPARENT,
        label: muted,
        nav_text: muted,
        outline: hex(0xC3CBB7),
        hover: hex(0xE3EAD8),
        nav_on: hex(0xD5E1CD),
        nav_on_text: hex(0x154C38),
        side: hex(0xF4F3E6),
        title_start: muted,
        high: warning,
        note: NoteColors {
            fill: [note; 2],
            name: [accent; 2],
            line: hex(0x8FB09A),
            edge: [accent, hex(0xB8862B)],
        },
        shadow: Color32::from_black_alpha(40),
        board: BoardColors {
            columns: [column; 3],
            line: Color32::TRANSPARENT,
            status: [muted, accent, success],
            new_task: paper,
            card: paper,
            card_hover: hex(0xFAFAEE),
            card_line: line,
            card_done: hex(0xF8F7EC),
            card_selected: hex(0xF1F6E8),
            card_selected_line: accent,
            card_selected_hover: hex(0xEAF2DF),
            open_text: text,
            card_shadow: Shadow::NONE,
        },
        corner: Corners {
            small: 4,
            nav: 0,
            button: leaf(9, 3),
            choices: leaf(11, 3),
            main_button: 4,
            choice: 4,
            menu: 6,
            card: 3,
            note: CornerRadius {
                nw: 0,
                ne: 4,
                sw: 0,
                se: 4,
            },
            column: 0,
            dialog: 6,
            tag: leaf(12, 1),
            pill: leaf(9, 3),
            ..Corners::HUBBA
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Edge,
            open_number: OpenNumber::Label,
            count: Count::Italic,
            label: Label::Italic,
            statuses: Statuses::Row(7),
            nav: Nav::Edge(accent),
            tag: Tag::Fill,
            column: ColumnHead::Rules(line),
            column_title: Some(18.0),
            column_pad: 5,
            note: Note::Edge,
            author: Author::Italic,
            search: Search::Underline(1.0, hex(0x9EAA99)),
            side: SideEdge::Book(hex(0xE6EADB)),
            title_start: TitleStart::Italic,
            title_spacing: -0.4,
            coloured: true,
            ..Style::PLAIN
        },
        ink: Some(Ink {
            lightness: 0.46,
            chroma: 0.13,
            fill: 0.15,
        }),
        ..Palette::light(accent)
    }
}
