//! How a theme draws things, where colours, corners and sizes are not enough: tags with a
//! fill or a line, a ring around the open card, a badge behind a number. None of it moves
//! information or a button to another place.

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
    /// Extra room between the letters of a title, in points (negative = less).
    pub title_spacing: f32,
    /// "High" in the priority field and who wrote a note are in colour.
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
        title_spacing: 0.0,
        coloured: false,
    };
}

/// The card of the task that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenCard {
    /// A line around it.
    Line,
    /// A thicker line.
    Ring,
}

/// The number of the task that is open, on its card and in the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenNumber {
    /// Like the others.
    Plain,
    /// A dot before it.
    Dot,
}

/// How many cards a column has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Plain,
    /// In the column's colour, on a small tint of it.
    Badge,
}

/// Small headings ("DESCRIPTION").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Plain,
    /// Followed by a thin line in the task panel.
    Line,
}

/// To do / In progress / Done in the task panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Statuses {
    /// Three buttons, as wide as their text.
    Buttons,
    /// One switch, as wide as the panel.
    Switch,
}

/// The page you are on, in the sidebar and in Settings' menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Fill,
    /// With a line around it.
    Outlined(Color32),
}
