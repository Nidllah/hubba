//! What a theme is made of: every colour, corner, text size, font and picture that gives
//! hubba its look.
//!
//! A theme changes how things look, **never where they are**: no field here moves
//! information or a button. Drawing code reads the current [`Palette`] and never writes a
//! colour, a corner or a text size of its own.
//!
//! To make a theme: a function that returns a [`Palette`] (start from [`Palette::dark`] or
//! [`Palette::light`] and change what differs) and a `static` [`Theme`] that points to it.

use egui::{Color32, CornerRadius, FontFamily, RichText, Shadow};

use super::hex;

/// A whole look for the app. The two hubba comes with are [`HUBBA_DARK`] and [`HUBBA_LIGHT`].
#[derive(Debug)]
pub struct Theme {
    /// Never changes once released: the settings file remembers it.
    pub id: &'static str,
    pub name: &'static str,
    /// Its colours, corners and text sizes, given the accent colour picked in Settings.
    /// A theme with an accent of its own ignores that one.
    pub palette: fn(Color32) -> Palette,
    /// How visible the details are at each [`Strength`]: light, medium, strong.
    pub details: [Details; 3],
    pub fonts: Fonts,
    pub pictures: Pictures,
}

impl Theme {
    /// What to draw with, ready for [`Palette::apply`].
    pub fn palette(&self, accent: Color32, strength: Strength) -> Palette {
        Palette {
            detail: self.details[strength as usize],
            own_heading: self.fonts.heading.is_some(),
            own_bold: self.fonts.bold.is_some(),
            ..(self.palette)(accent)
        }
    }
}

/// hubba's own look, dark.
pub static HUBBA_DARK: Theme = Theme {
    id: "hubba-dark",
    name: "hubba dark",
    palette: Palette::dark,
    details: [Details::FULL; 3],
    fonts: Fonts::HUBBA,
    pictures: Pictures::HUBBA,
};

/// hubba's own look, light.
pub static HUBBA_LIGHT: Theme = Theme {
    id: "hubba-light",
    name: "hubba light",
    palette: Palette::light,
    details: [Details::FULL; 3],
    fonts: Fonts::HUBBA,
    pictures: Pictures::HUBBA,
};

/// How much a theme tones down the details, so the eye goes to what matters. One value for
/// the whole app, whatever the theme; each theme says what a step means ([`Theme::details`]).
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Light,
    #[default]
    Medium,
    Strong,
}

/// How visible each kind of detail is, from 0 (gone) to 1 (nothing toned down). They are
/// always there, and in full colour under the mouse. Draw them with [`soft`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Details {
    /// Coloured tags.
    pub tags: f32,
    /// Task numbers and how many notes a task has.
    pub numbers: f32,
    /// Sorting, folding and copy buttons on a column.
    pub tools: f32,
    /// How many cards a column has.
    pub counts: f32,
    /// Small grey headings ("DESCRIPTION").
    pub labels: f32,
    /// "Medium" and "Low" ("High" is never toned down).
    pub priority: f32,
}

impl Details {
    /// Nothing toned down.
    pub const FULL: Self = Self {
        tags: 1.0,
        numbers: 1.0,
        tools: 1.0,
        counts: 1.0,
        labels: 1.0,
        priority: 1.0,
    };
}

/// `color` toned down to `amount` (see [`Details`]).
pub fn soft(color: Color32, amount: f32) -> Color32 {
    if amount >= 1.0 {
        color
    } else {
        color.gamma_multiply(amount)
    }
}

/// Everything drawing code needs to know about the look. The app picks one (theme, accent,
/// strength) and stores it in the context; get it with [`super::palette`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub column: Color32,
    pub line: Color32,
    pub text: Color32,
    /// Headings and other bold text without a colour of its own.
    pub bold: Color32,
    pub muted: Color32,
    pub chip: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    /// Red for "remove" crosses on hover and other destructive things.
    pub danger: Color32,
    /// Text on a button filled with the accent, success, warning or danger colour.
    pub on_fill: Color32,
    /// Behind the text you write in a field.
    pub field: Color32,
    /// The page you are on, in the sidebar and in Settings' menu.
    pub nav_on: Color32,
    pub nav_on_text: Color32,
    /// The shadow under panels and notices that lie on top of a page.
    pub shadow: Color32,
    pub board: BoardColors,
    pub corner: Corners,
    pub size: TextSizes,
    pub detail: Details,
    /// The theme has its own font for headings / for bold text (see [`Fonts`]).
    pub(super) own_heading: bool,
    pub(super) own_bold: bool,
}

/// The task board: columns and the cards on them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardColors {
    /// To do, In progress, Done.
    pub columns: [Color32; 3],
    pub card: Color32,
    pub card_hover: Color32,
    pub card_line: Color32,
    /// The open task's card, and the line around it.
    pub card_selected: Color32,
    pub card_selected_line: Color32,
    /// Under a card at rest. A dragged card casts a bigger one in the same colour.
    pub card_shadow: Shadow,
}

/// Corner radii, in points, by what has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corners {
    /// Marked words in a text.
    pub mark: u8,
    /// Tick boxes, and the screens in Arrange screens.
    pub tick: u8,
    /// Behind a tiny icon button.
    pub icon: u8,
    /// Small buttons, rows in a list, thumbnails.
    pub small: u8,
    /// Sidebar and menu rows.
    pub nav: u8,
    /// The network's row in the sidebar, and a time in the list of a board's older versions.
    pub sign: u8,
    /// Buttons and the fields you write in.
    pub button: u8,
    /// The page's main button ("+ New task").
    pub main_button: u8,
    /// A box you pick by clicking it, and the "Delete board" box.
    pub choice: u8,
    pub menu: u8,
    /// Boxes on a page: cards, groups of settings, notes.
    pub card: u8,
    pub column: u8,
    /// Dialogs and other windows on top of the page.
    pub dialog: u8,
    /// Coloured tags and other small labels with a fill ([`Self::tag`] gives the shape).
    pub tag: u8,
    /// Other round-ended labels and buttons.
    pub pill: u8,
}

/// Text sizes, in points, by what the text is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSizes {
    /// Fine print under a field, the "?" in a help button.
    pub fine: f32,
    /// Small headings ("DESCRIPTION"), labels, the version in the sidebar.
    pub label: f32,
    /// A coloured tag on a card.
    pub tag: f32,
    /// A short line under something, smaller than [`Self::small`].
    pub caption: f32,
    /// Times, task numbers and other facts beside the text.
    pub small: f32,
    /// Explanations and quiet buttons.
    pub note: f32,
    /// Ordinary text, buttons and fields.
    pub body: f32,
    /// Buttons at the top of a page, file names.
    pub row: f32,
    /// Rows in lists and in Settings' menu.
    pub item: f32,
    /// Plugin names in the sidebar.
    pub nav: f32,
    /// Icons in the sidebar, and the picture of a device.
    pub nav_icon: f32,
    /// Icons elsewhere that are bigger than the text.
    pub icon: f32,
    /// A card's title, by priority: high, medium, low.
    pub card: [f32; 3],
    /// The name of a side in Files.
    pub pane: f32,
    /// The title of a group of settings and of a small question.
    pub group: f32,
    /// The title of a question that matters.
    pub question: f32,
    /// The title of a bigger dialog.
    pub dialog: f32,
    /// A device's name, and other titles inside a page.
    pub section: f32,
    /// The open task's title.
    pub task: f32,
    /// A board's name while you change it, the keys in "Press the keys".
    pub big: f32,
    /// The page's title.
    pub page: f32,
    /// The pairing code.
    pub code: f32,
}

/// The fonts a theme brings. `None` = hubba's own.
#[derive(Clone, Copy, Debug)]
pub struct Fonts {
    pub body: Option<Font>,
    /// Titles.
    pub heading: Option<Font>,
    /// Bold text that isn't a title.
    pub bold: Option<Font>,
    pub mono: Option<Font>,
}

impl Fonts {
    pub const HUBBA: Self = Self {
        body: None,
        heading: None,
        bold: None,
        mono: None,
    };
}

/// A font file built into the app. One variable font can be several of [`Fonts`], each
/// with its own `weight`.
#[derive(Clone, Copy, Debug)]
pub struct Font {
    /// A name of its own, e.g. "fjord-bold".
    pub name: &'static str,
    pub file: &'static [u8],
    /// The weight in a variable font (400 = normal, 700 = bold).
    pub weight: Option<f32>,
    /// 1.0, unless the font looks bigger or smaller than others at the same size.
    pub scale: f32,
}

/// The pictures a theme brings: PNG files built into the app, drawn at a fixed size (so
/// twice as big as that, to be sharp on every screen). `None` = hubba's own, if it has one.
#[derive(Clone, Copy, Debug)]
pub struct Pictures {
    /// Instead of the "h" at the top of the sidebar. As high as that one, never wider.
    pub logo: Option<&'static [u8]>,
    /// Instead of the word "hubba" beside it.
    pub wordmark: Option<Wordmark>,
    /// A still picture near the bottom of the sidebar, behind everything there.
    pub sidebar: Option<SidebarArt>,
}

/// The name beside the logo, as a picture.
#[derive(Clone, Copy, Debug)]
pub struct Wordmark {
    pub png: &'static [u8],
    /// How high it is drawn, in points.
    pub height: f32,
}

/// See [`Pictures::sidebar`]. It is drawn as wide as the sidebar.
#[derive(Clone, Copy, Debug)]
pub struct SidebarArt {
    pub png: &'static [u8],
    /// The space under it, in points.
    pub above_bottom: f32,
}

impl Pictures {
    pub const HUBBA: Self = Self {
        logo: None,
        wordmark: None,
        sidebar: None,
    };
}

impl Palette {
    pub fn dark(accent: Color32) -> Self {
        Self {
            dark: true,
            bg: hex(0x0f1115),
            sidebar: hex(0x14171d),
            panel: hex(0x1a1e26),
            column: hex(0x151920),
            line: hex(0x2a2f3a),
            text: hex(0xe8eaf0),
            bold: Color32::WHITE,
            muted: hex(0x9aa3b2),
            chip: hex(0x232834),
            accent,
            success: hex(0x22a06b),
            warning: hex(0xe8734a),
            danger: hex(0xe5484d),
            on_fill: Color32::WHITE,
            field: hex(0x1a1e26),
            nav_on: hex(0x232834),
            nav_on_text: hex(0xe8eaf0),
            shadow: Color32::from_black_alpha(90),
            board: BoardColors {
                columns: [hex(0x111318); 3],
                card: hex(0x1e232d),
                card_hover: hex(0x252b37),
                card_line: hex(0x343b4a),
                card_selected: hex(0x1e232d),
                card_selected_line: accent,
                card_shadow: card_shadow(110),
            },
            corner: Corners::HUBBA,
            size: TextSizes::HUBBA,
            detail: Details::FULL,
            own_heading: false,
            own_bold: false,
        }
    }

    pub fn light(accent: Color32) -> Self {
        Self {
            dark: false,
            bg: hex(0xf6f7f9),
            sidebar: hex(0xffffff),
            panel: hex(0xffffff),
            column: hex(0xeef0f4),
            line: hex(0xdde1e8),
            text: hex(0x161a22),
            bold: Color32::BLACK,
            muted: hex(0x5c6575),
            chip: hex(0xe6e9ef),
            accent,
            success: hex(0x1a8a5a),
            warning: hex(0xc4552b),
            field: hex(0xffffff),
            nav_on: hex(0xe6e9ef),
            nav_on_text: hex(0x161a22),
            board: BoardColors {
                columns: [hex(0xe8ebf0); 3],
                card: Color32::WHITE,
                card_hover: hex(0xfafbfd),
                card_line: hex(0xd3d8e0),
                card_selected: Color32::WHITE,
                card_selected_line: accent,
                card_shadow: card_shadow(28),
            },
            ..Self::dark(accent)
        }
    }

    fn heading_family(&self) -> Option<FontFamily> {
        self.own_heading.then(crate::fonts::heading)
    }

    /// A tag's fill for one of the user's tag colours. `hot`: the mouse is over it.
    pub fn tag_fill(&self, tag: Color32, hot: bool) -> Color32 {
        let alpha = match (self.dark, hot) {
            (true, false) => 50,
            (true, true) => 85,
            (false, false) => 40,
            (false, true) => 70,
        };
        Color32::from_rgba_unmultiplied(tag.r(), tag.g(), tag.b(), alpha)
    }

    /// A tag's text: lighter than the tag colour in dark mode, darker in light mode.
    pub fn tag_text(&self, tag: Color32) -> Color32 {
        if self.dark {
            tag.lerp_to_gamma(Color32::WHITE, 0.35)
        } else {
            tag.lerp_to_gamma(Color32::BLACK, 0.3)
        }
    }
}

const fn card_shadow(alpha: u8) -> Shadow {
    Shadow {
        offset: [0, 2],
        blur: 6,
        spread: 0,
        color: Color32::from_black_alpha(alpha),
    }
}

impl Corners {
    pub const HUBBA: Self = Self {
        mark: 3,
        tick: 4,
        icon: 5,
        small: 6,
        nav: 8,
        sign: 7,
        button: 8,
        main_button: 10,
        choice: 9,
        menu: 10,
        card: 10,
        column: 12,
        dialog: 12,
        tag: 99,
        pill: 99,
    };

    /// A tag `height` high. One point less than half of it at most, so the left and right
    /// ends keep a short straight edge: a fully round see-through tag gave thin lines on
    /// Windows (T-49).
    pub fn tag(&self, height: f32) -> CornerRadius {
        let round = (height / 2.0 - 1.0).floor().clamp(0.0, 255.0) as u8;
        CornerRadius::same(self.tag.min(round))
    }
}

impl TextSizes {
    pub const HUBBA: Self = Self {
        fine: 10.5,
        label: 11.0,
        tag: 11.5,
        caption: 11.5,
        small: 12.0,
        note: 12.5,
        body: 13.0,
        row: 13.5,
        item: 14.0,
        nav: 14.0,
        nav_icon: 16.0,
        icon: 18.0,
        card: [14.5, 14.0, 13.5],
        pane: 14.5,
        group: 15.0,
        question: 16.0,
        dialog: 17.0,
        section: 18.0,
        task: 19.0,
        big: 20.0,
        page: 22.0,
        code: 30.0,
    };
}

/// Text in the theme's own fonts. Use these instead of `RichText::strong`.
pub trait ThemedText {
    /// A title: the theme's heading font, in the bold text colour.
    fn title(self, p: &Palette) -> RichText;
    /// Bold text that isn't a title.
    fn bold(self, p: &Palette) -> RichText;
}

impl ThemedText for RichText {
    fn title(self, p: &Palette) -> RichText {
        match p.heading_family() {
            Some(family) => self.strong().family(family),
            None => self.strong(),
        }
    }

    fn bold(self, p: &Palette) -> RichText {
        if p.own_bold {
            self.strong().family(crate::fonts::bold())
        } else {
            self.strong()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strength has no effect on hubba's own look, only on themes that tone things down.
    #[test]
    fn hubbas_own_look_is_the_same_at_every_strength() {
        let accent = hex(0x5b6cff);
        for theme in [&HUBBA_DARK, &HUBBA_LIGHT] {
            let medium = theme.palette(accent, Strength::Medium);
            assert_eq!(medium.detail, Details::FULL);
            assert_eq!(medium, theme.palette(accent, Strength::Light));
            assert_eq!(medium, theme.palette(accent, Strength::Strong));
            assert_eq!(medium, (theme.palette)(accent));
        }
    }

    #[test]
    fn a_tag_keeps_a_short_straight_edge() {
        let round = Corners::HUBBA;
        assert_eq!(round.tag(20.0), CornerRadius::same(9));
        let square = Corners { tag: 3, ..round };
        assert_eq!(square.tag(20.0), CornerRadius::same(3));
    }
}
