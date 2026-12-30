//! Relay: a control room. Black, straight lines and one loud yellow.

use egui::{Color32, CornerRadius};

use super::look::{
    AppIcon, BoardColors, Corners, Details, Font, Fonts, NoteColors, Palette, Pictures, SidebarArt,
    TextSizes, Theme, Wordmark,
};
use super::style::{
    Author, ColumnHead, Count, Label, Nav, Note, OpenCard, OpenNumber, Search, Statuses, Style,
    Tag, TitleStart,
};
use super::{hex, GlassLook, Ink};

/// IBM Plex and Barlow Condensed (SIL OFL 1.1, see the licences beside them). In `capitals.ttf`,
/// cut from Barlow Condensed, small letters look like capitals: titles are in capitals, but
/// stay as they were written when copied, edited or searched.
const CAPITALS: &[u8] = include_bytes!("../../assets/themes/relay/capitals.ttf");
const MONO: &[u8] = include_bytes!("../../assets/themes/relay/plex-mono.ttf");
const SANS: &[u8] = include_bytes!("../../assets/themes/relay/plex-sans.ttf");
const MEDIUM: &[u8] = include_bytes!("../../assets/themes/relay/plex-sans-medium.ttf");

/// These letters are wide for their size.
const fn mono(name: &'static str) -> Font {
    Font::new(name, MONO).scale(0.94)
}

pub static RELAY: Theme = Theme {
    id: "relay",
    name: "Relay",
    dark: true,
    palette,
    details: [
        Details::tuned(0.64, 0.68, 0.64, 0.75),
        Details::tuned(0.48, 0.47, 0.44, 0.55),
        Details::tuned(0.32, 0.30, 0.27, 0.37),
    ],
    fonts: Fonts {
        body: Some(Font::new("relay-body", SANS)),
        heading: Some(Font::new("relay-heading", CAPITALS).scale(1.12)),
        bold: Some(mono("relay-bold")),
        card: Some(Font::new("relay-card", MEDIUM)),
        italic: None,
        label: Some(mono("relay-label")),
        mono: Some(mono("relay-mono")),
    },
    pictures: Pictures {
        logo: Some(include_bytes!("../../assets/themes/relay/logo.png")),
        wordmark: Some(Wordmark {
            png: include_bytes!("../../assets/themes/relay/wordmark.png"),
            height: 42.0,
        }),
        sidebar: Some(SidebarArt {
            png: include_bytes!("../../assets/themes/relay/sidebar.png"),
            above_bottom: 141.0,
            // The dish.
            focus: 0.53,
        }),
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/relay/icon.png"),
            small: include_bytes!("../../assets/themes/relay/icon-small.png"),
        }),
    },
    glass: Some(GlassLook {
        picture: include_bytes!("../../assets/themes/relay/background.jpg"),
        small: include_bytes!("../../assets/themes/relay/background-small.jpg"),
        card: hex(0x343A2C),
        side: hex(0x141712),
        open: hex(0x96AA28),
        open_cover: [0.42, 0.26],
        lift: 2.1,
    }),
    name_font: Some(include_bytes!("../../assets/themes/relay/name.ttf")),
};

fn palette(_: Color32) -> Palette {
    let accent = hex(0xE2F556);
    let (text, muted) = (hex(0xF1F3ED), hex(0xAEB4A9));
    let (success, warning) = (hex(0x80E2AC), hex(0xFF9A73));
    let (bg, panel, line) = (hex(0x111210), hex(0x1F221F), hex(0x40443E));
    let column = hex(0x151714);
    let note = hex(0x21241F);
    Palette {
        bg,
        sidebar: hex(0x181A18),
        panel,
        column,
        line,
        text,
        bold: text,
        muted,
        chip: hex(0x282B27),
        button: hex(0x282B27),
        accent,
        success,
        warning,
        danger: hex(0xFF7A6B),
        on_fill: hex(0x191B13),
        field: hex(0x111210),
        search: hex(0x0D0E0D),
        label: muted,
        nav_text: muted,
        outline: line,
        hover: hex(0x353A33),
        nav_on: accent,
        nav_on_text: hex(0x191B13),
        side: hex(0x191B19),
        title_start: muted,
        high: hex(0x191B13),
        high_fill: warning,
        note: NoteColors {
            fill: [note; 2],
            name: [text; 2],
            line: hex(0x656F5D),
            edge: [accent, hex(0x7FC4E8)],
        },
        board: BoardColors {
            columns: [column; 3],
            line,
            status: [muted, accent, success],
            new_task: panel,
            card: panel,
            card_hover: hex(0x292D28),
            card_line: line,
            card_done: panel,
            card_selected: hex(0x2D3220),
            card_selected_line: accent,
            card_selected_hover: hex(0x373D26),
            open_text: text,
            card_shadow: egui::Shadow::NONE,
        },
        corner: Corners {
            mark: 0,
            tick: 1,
            icon: 1,
            small: 1,
            nav: 0,
            sign: 0,
            button: CornerRadius::same(2),
            choices: CornerRadius::ZERO,
            search: 0,
            main_button: 1,
            choice: 1,
            menu: 2,
            card: 0,
            note: CornerRadius::ZERO,
            column: 0,
            dialog: 2,
            tag: CornerRadius::same(1),
            pill: CornerRadius::same(1),
        },
        size: TextSizes::ROOMY,
        style: Style {
            open_card: OpenCard::Brackets,
            open_number: OpenNumber::Accent,
            count: Count::Badge,
            label: Label::Slashes,
            statuses: Statuses::Switch(0),
            nav: Nav::Fill,
            tag: Tag::Outline,
            column: ColumnHead::Bar {
                fill: hex(0x222521),
                line,
            },
            column_title: Some(19.0),
            column_pad: 9,
            column_dots: Some(hex(0x30322D)),
            note: Note::Edge,
            author: Author::Bold,
            search: Search::Outline(line),
            title_start: TitleStart::Title,
            loud_high: true,
            title_spacing: 0.3,
            coloured: true,
            ..Style::PLAIN
        },
        ink: Some(Ink {
            lightness: 0.82,
            chroma: 0.105,
            fill: 0.14,
        }),
        ..Palette::dark(accent)
    }
}
