//! How a theme draws things, where colours, corners and sizes are not enough: tags with a
//! fill or a line, a ring around the open card, a badge behind a number. None of it moves
//! information or a button to another place. [`super::draw`] does the drawing.

use egui::Color32;

/// See the module. [`Style::PLAIN`] is hubba's own look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub open_card: OpenCard,
    pub open_number: OpenNumber,
    pub count: Count,
    pub label: Label,
    pub statuses: Statuses,
    pub nav: Nav,
    pub tag: Tag,
    pub column: ColumnHead,
    /// The size of a column's name in the heading font. `None` = bold text.
    pub column_title: Option<f32>,
    /// Room between a column's edge and its cards.
    pub column_pad: i8,
    /// A pattern of small dots in the columns.
    pub column_dots: Option<Color32>,
    pub note: Note,
    pub author: Author,
    pub search: Search,
    pub side: SideEdge,
    /// A dashed line across a card above its tags, with a notch at both ends.
    pub tear_line: Option<Color32>,
    /// A sharp shadow under the open card, the main button and the chosen status.
    pub hard_shadow: Option<Color32>,
    /// Cards in Done have no box, only a line under them.
    pub done_unboxed: bool,
    pub title_start: TitleStart,
    /// "HIGH" instead of "High".
    pub loud_high: bool,
    /// Extra room between the letters of a title, in points (negative = less).
    pub title_spacing: f32,
    /// The theme is not one of hubba's own two: "High" in the priority field is in colour,
    /// panels have one line between them instead of a frame each.
    pub coloured: bool,
}

impl Style {
    pub const PLAIN: Self = Self {
        open_card: OpenCard::Line,
        open_number: OpenNumber::Plain,
        count: Count::Plain,
        label: Label::Plain,
        statuses: Statuses::Buttons,
        nav: Nav::Fill,
        tag: Tag::Fill,
        column: ColumnHead::Plain,
        column_title: None,
        column_pad: 12,
        column_dots: None,
        note: Note::Box,
        author: Author::Plain,
        search: Search::Field,
        side: SideEdge::Line,
        tear_line: None,
        hard_shadow: None,
        done_unboxed: false,
        title_start: TitleStart::Quiet,
        loud_high: false,
        title_spacing: 0.0,
        coloured: false,
    };
}

/// The card of the task that is open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OpenCard {
    /// A line around it.
    Line,
    /// A thicker line.
    Ring(f32),
    /// A line, and a thick one on the left.
    Edge,
    /// A line, with a bracket in two of the corners.
    Brackets,
    /// Two thin lines.
    Double,
    /// The whole card is in the accent colour, so everything on it is in the text colour
    /// for that.
    Solid,
}

/// The number of the task that is open, on its card and in the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenNumber {
    /// Like the others.
    Plain,
    /// In the accent colour.
    Accent,
    /// The same, with a dot before it.
    Dot,
    /// The same, with a small diamond after it.
    Diamond,
    /// On a label of the accent colour.
    Label,
}

/// How many cards a column has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Plain,
    /// In the column's colour, on a small tint of it.
    Badge,
    /// In the column's colour, on white.
    Light,
    /// White on a disc of the column's colour.
    Disc,
    /// In the italic font.
    Italic,
}

/// Small headings ("DESCRIPTION").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Plain,
    /// With more air between the letters.
    Spaced,
    /// Followed by a thin line in the task panel.
    Line,
    /// The same, with a diamond before it.
    Diamond,
    /// The same, in the italic font: "Description".
    Italic,
    /// Some slanted strokes before it.
    Slashes,
}

/// To do / In progress / Done in the task panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Statuses {
    /// Three buttons, as wide as their text.
    Buttons,
    /// One switch, as wide as the panel. The number is the room around the chosen one.
    Switch(u8),
    /// Three buttons that share the panel's width, this far apart.
    Row(u8),
}

/// The page you are on, in the sidebar and in Settings' menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Fill,
    /// With a line around it.
    Outlined(Color32),
    /// With a thick line on the left.
    Edge(Color32),
    /// With a line around it and a diamond at the end.
    Diamond(Color32),
    /// With a shadow under it.
    Raised(Color32),
}

/// A coloured tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Fill,
    /// A line around it.
    Outline,
    /// A thick line under it; the word is in the text colour.
    Underline,
}

/// The top of a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnHead {
    Plain,
    /// A double line in the column's colour above, a thin one below.
    Rules(Color32),
    /// A thick line above and below.
    Lines(Color32),
    /// On a band of its own, with a thick line in the column's colour above.
    Bar {
        fill: Color32,
        line: Color32,
    },
    /// On a band of its own, with a thin line above and below.
    Band {
        fill: Color32,
        line: Color32,
    },
}

/// A note in the task panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// A box, with a line around it if the note's line has a colour.
    Box,
    /// A box with a thick line on the left.
    Edge,
    /// No box, only a line above it.
    Rule,
}

/// Who wrote a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    Plain,
    Bold,
    /// In the italic font.
    Italic,
    /// As if gone over with a marker pen of this colour.
    Marked(Color32),
}

/// The first word of a page's title when something follows it ("Tasks:").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleStart {
    /// In the text font, so the name after it stands out.
    Quiet,
    Italic,
    /// In the same font as the rest.
    Title,
}

/// The search field at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Search {
    /// Like every other field.
    Field,
    /// A line under it.
    Underline(f32, Color32),
    /// A line around it, and ends as round as [`super::look::Corners::search`].
    Outline(Color32),
    /// No line but a soft shadow, with those ends.
    Raised(Color32),
}

/// The left edge of the task panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideEdge {
    Line,
    /// A band of this colour between two lines, like the back of a book.
    Book(Color32),
    /// Two thin lines.
    Double(Color32),
    /// Round corners.
    Round(u8),
}
