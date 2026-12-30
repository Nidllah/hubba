//! Offset: a printed poster. Black lines, sharp shadows and a yellow sidebar.

use egui::{Color32, CornerRadius, Shadow};

use super::look::{
    AppIcon, BoardColors, Corners, Details, Font, Fonts, NoteColors, Palette, Pictures, SidebarArt,
    TextSizes, Theme, Wordmark,
};
use super::style::{
    Author, ColumnHead, Count, Label, Nav, Note, OpenCard, OpenNumber, Search, Statuses, Style, Tag,
};
use super::{hex, GlassLook, Ink};

/// Archivo (SIL OFL 1.1, see `OFL.txt` beside it), every weight in one file, with
/// more room between the lines than the original.
const ARCHIVO: &[u8] = include_bytes!("../../assets/themes/offset/archivo.ttf");

const fn archivo(name: &'static str, weight: f32) -> Font {
    Font::new(name, ARCHIVO).weight(weight)
}

pub static OFFSET: Theme = Theme {
    id: "offset",
    name: "Offset",
    dark: false,
    palette,
    details: [
        Details::tuned(0.61, 0.58, 0.59, 0.87),
        Details::tuned(0.49, 0.44, 0.43, 0.69),
        Details::tuned(0.35, 0.29, 0.26, 0.48),
    ],
    fonts: Fonts {
        body: Some(archivo("offset-body", 450.0)),
        heading: Some(archivo("offset-heading", 800.0)),
        bold: Some(archivo("offset-bold", 700.0)),
        card: Some(archivo("offset-card", 650.0)),
        italic: None,
        label: Some(archivo("offset-label", 600.0)),
        mono: None,
    },
    pictures: Pictures {
        logo: Some(include_bytes!("../../assets/themes/offset/logo.png")),
        wordmark: Some(Wordmark {
            png: include_bytes!("../../assets/themes/offset/wordmark.png"),
            height: 42.0,
        }),
        sidebar: Some(SidebarArt {
            png: include_bytes!("../../assets/themes/offset/sidebar.png"),
            above_bottom: 154.0,
            // The ball.
            focus: 0.81,
        }),
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/offset/icon.png"),
            small: include_bytes!("../../assets/themes/offset/icon-small.png"),
        }),
    },
    glass: Some(GlassLook {
        picture: include_bytes!("../../assets/themes/offset/background.jpg"),
        small: include_bytes!("../../assets/themes/offset/background-small.jpg"),
        card: hex(0xFFFFFF),
        side: hex(0xFFD449),
        open: hex(0x233EC5),
        open_cover: [0.97, 0.85],
        lift: 1.0,
    }),
    name_font: Some(include_bytes!("../../assets/themes/offset/name.ttf")),
};

fn palette(_: Color32) -> Palette {
    let accent = hex(0x233EC5);
    let (text, muted) = (hex(0x191B1E), hex(0x55585C));
    let (success, warning) = (hex(0x12634C), hex(0xB92E19));
    let (bg, line, yellow) = (hex(0xF6F5F2), hex(0x242526), hex(0xFFD449));
    let white = Color32::WHITE;
    Palette {
        bg,
        sidebar: yellow,
        panel: white,
        column: bg,
        line,
        text,
        bold: text,
        muted,
        chip: hex(0xECEAE3),
        button: white,
        accent,
        success,
        warning,
        danger: hex(0xC4221A),
        on_fill: white,
        field: bg,
        search: Color32::TRANSPARENT,
        label: text,
        nav_text: text,
        outline: line,
        hover: hex(0xFFE9A3),
        nav_on: text,
        nav_on_text: white,
        side: white,
        title_start: muted,
        high: warning,
        note: NoteColors {
            fill: [Color32::TRANSPARENT; 2],
            name: [text; 2],
            line,
            edge: [accent, success],
        },
        shadow: Color32::from_black_alpha(50),
        board: BoardColors {
            columns: [bg; 3],
            line: Color32::TRANSPARENT,
            status: [muted, accent, success],
            new_task: white,
            card: white,
            card_hover: hex(0xFFF8E0),
            card_line: line,
            card_done: Color32::TRANSPARENT,
            card_selected: accent,
            card_selected_line: line,
            card_selected_hover: hex(0x2F4BD6),
            open_text: white,
            card_shadow: Shadow::NONE,
        },
        corner: Corners {
            mark: 0,
            tick: 0,
            icon: 0,
            small: 0,
            nav: 0,
            sign: 0,
            button: CornerRadius::ZERO,
            choices: CornerRadius::ZERO,
            search: 0,
            main_button: 0,
            choice: 0,
            menu: 0,
            card: 0,
            note: CornerRadius::ZERO,
            column: 0,
            dialog: 0,
            tag: CornerRadius::ZERO,
            pill: CornerRadius::ZERO,
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Solid,
            open_number: OpenNumber::Label,
            count: Count::Disc,
            label: Label::Spaced,
            statuses: Statuses::Row(8),
            nav: Nav::Fill,
            tag: Tag::Underline,
            column: ColumnHead::Lines(line),
            column_title: Some(17.0),
            column_pad: 5,
            note: Note::Rule,
            author: Author::Marked(yellow),
            search: Search::Underline(2.0, line),
            hard_shadow: Some(line),
            done_unboxed: true,
            title_spacing: -0.6,
            coloured: true,
            ..Style::PLAIN
        },
        ink: Some(Ink {
            lightness: 0.55,
            chroma: 0.14,
            fill: 0.12,
        }),
        ..Palette::light(accent)
    }
}
