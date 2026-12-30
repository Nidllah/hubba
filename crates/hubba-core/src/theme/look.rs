//! What a theme is made of: every colour, corner, text size, font and picture that gives
//! hubba its look.
//!
//! A theme changes how things look, **never where they are**: no field here moves
//! information or a button. Drawing code reads the current [`Palette`] and never writes a
//! colour, a corner or a text size of its own.
//!
//! To make a theme: a function that returns a [`Palette`] (start from [`Palette::dark`] or
//! [`Palette::light`] and change what differs) and a `static` [`Theme`] that points to it.

use egui::{Color32, CornerRadius, FontId, RichText, Shadow, Stroke};

use super::glass::{Glass, GlassLook};
use super::hex;
use super::ink::Ink;
use super::style::{OpenCard, OpenNumber, Style, Tag};

/// A whole look for the app. The two hubba comes with are [`HUBBA_DARK`] and [`HUBBA_LIGHT`].
#[derive(Debug)]
pub struct Theme {
    /// Never changes once released: the settings file remembers it.
    pub id: &'static str,
    pub name: &'static str,
    /// Which row it has in Settings, and what the moon or sun in the sidebar switches from.
    pub dark: bool,
    /// Its colours, corners and text sizes, given the accent colour picked in Settings.
    /// A theme with an accent of its own ignores that one.
    pub palette: fn(Color32) -> Palette,
    /// How visible the details are at each [`Strength`]: light, medium, strong.
    pub details: [Details; 3],
    pub fonts: Fonts,
    pub pictures: Pictures,
    /// Its picture behind the page and how the glass on it looks. `None` = one colour, and
    /// nothing see-through.
    pub glass: Option<GlassLook>,
    /// A font with only the letters of [`Self::name`], for that name in Settings. The
    /// theme's other fonts are only loaded while it is used.
    pub name_font: Option<&'static [u8]>,
}

impl Theme {
    /// One of hubba's own two, which take the accent colour picked in Settings and have no
    /// details to tone down.
    pub fn is_hubbas_own(&self) -> bool {
        std::ptr::eq(self, &raw const HUBBA_DARK) || std::ptr::eq(self, &raw const HUBBA_LIGHT)
    }

    /// What to draw with, ready for [`Palette::apply`].
    pub fn palette(&self, accent: Color32, strength: Strength) -> Palette {
        Palette {
            detail: self.details[strength as usize],
            own_heading: self.fonts.heading.is_some(),
            own_bold: self.fonts.bold.is_some(),
            own_mono: self.fonts.mono.is_some(),
            own_italic: self.fonts.italic.is_some(),
            ..(self.palette)(accent).on_paper()
        }
    }
}

/// hubba's own look, dark.
pub static HUBBA_DARK: Theme = Theme {
    id: "hubba-dark",
    name: "hubba dark",
    dark: true,
    palette: Palette::dark,
    details: [Details::FULL; 3],
    fonts: Fonts::HUBBA,
    pictures: Pictures::HUBBA,
    glass: None,
    name_font: None,
};

/// hubba's own look, light.
pub static HUBBA_LIGHT: Theme = Theme {
    id: "hubba-light",
    name: "hubba light",
    dark: false,
    palette: Palette::light,
    details: [Details::FULL; 3],
    fonts: Fonts::HUBBA,
    pictures: Pictures {
        icon: Some(AppIcon {
            large: include_bytes!("../../assets/themes/hubba-light/icon.png"),
            small: include_bytes!("../../assets/themes/hubba-light/icon-small.png"),
        }),
        ..Pictures::HUBBA
    },
    glass: None,
    name_font: None,
};

/// How much a theme tones down the details, so the eye goes to what matters. The person
/// picks one for dark and one for light mode; each theme says what a step means ([`Theme::details`]).
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Light,
    #[default]
    Medium,
    Strong,
}

impl Strength {
    pub const ALL: [Self; 3] = [Self::Light, Self::Medium, Self::Strong];

    /// What it is called in Settings.
    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "A little",
            Self::Medium => "Medium",
            Self::Strong => "A lot",
        }
    }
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
    /// Pages in the sidebar you are not on, and the "Tasks:" before a board's name.
    pub nav: f32,
    /// Buttons and hints in the task panel.
    pub panel: f32,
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
        nav: 1.0,
        panel: 1.0,
    };

    /// All of them from the four a theme is tuned with: tags, numbers, tools and panel. The
    /// rest follow along, never as faint as those.
    pub const fn tuned(tags: f32, numbers: f32, tools: f32, panel: f32) -> Self {
        Self {
            tags,
            numbers,
            tools,
            counts: 0.29 + 0.71 * tools,
            labels: 0.41 + 0.59 * panel,
            priority: 0.48 + 0.52 * numbers,
            nav: 0.29 + 0.71 * tools,
            panel,
        }
    }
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
    /// Dialogs, menus and notices: what lies on top of the page. Never see-through.
    pub panel: Color32,
    /// Cards and groups on the page itself, and the line around them. The same as
    /// [`Self::panel`] and [`Self::line`], unless the theme is drawn in glass.
    pub sheet: Color32,
    pub sheet_line: Color32,
    pub column: Color32,
    pub line: Color32,
    pub text: Color32,
    /// Headings and other bold text without a colour of its own.
    pub bold: Color32,
    pub muted: Color32,
    /// Behind small labels and icons on a card, and a row under the mouse.
    pub chip: Color32,
    /// A plain button.
    pub button: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    /// Red for what deletes or removes something, and only for that: `warning` says that
    /// something waits for you.
    pub danger: Color32,
    /// Text on a button filled with the accent, success or danger colour. On the warning
    /// colour: [`Self::on_warning`].
    pub on_fill: Color32,
    /// Behind the text you write in a field.
    pub field: Color32,
    /// Behind the search field at the top.
    pub search: Color32,
    /// Small headings ("DESCRIPTION").
    pub label: Color32,
    /// Pages in the sidebar you are not on.
    pub nav_text: Color32,
    /// The line around fields and grey buttons. Transparent = none.
    pub outline: Color32,
    /// A grey button under the mouse.
    pub hover: Color32,
    /// The page you are on, in the sidebar and in Settings' menu.
    pub nav_on: Color32,
    pub nav_on_text: Color32,
    /// The panel with the open task.
    pub side: Color32,
    /// The first word of a page's title when something follows it ("Tasks:").
    pub title_start: Color32,
    /// "High", and the label behind it (transparent = none).
    pub high: Color32,
    pub high_fill: Color32,
    pub note: NoteColors,
    /// The shadow under panels and notices that lie on top of a page.
    pub shadow: Color32,
    pub board: BoardColors,
    pub corner: Corners,
    pub size: TextSizes,
    pub detail: Details,
    /// How things are drawn, beyond colours and corners.
    pub style: Style,
    /// How the user's tag colours are fitted to the theme. `None` = hubba's way.
    pub ink: Option<Ink>,
    /// The theme is drawn in glass, on a picture ([`super::glass`]).
    pub glass: Option<Glass>,
    pub(super) sidebar_film: Color32,
    /// The theme has its own font for headings, bold text and task numbers (see [`Fonts`]).
    pub(super) own_heading: bool,
    pub(super) own_bold: bool,
    pub(super) own_mono: bool,
    pub(super) own_italic: bool,
}

/// See [`Palette::tag_look`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagLook {
    pub fill: Color32,
    pub stroke: Stroke,
    pub text: Color32,
    /// A thick line under it ([`super::draw::tag_line`]).
    pub under: Color32,
}

/// Notes in the task panel: `[from an AI or another person, your own]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteColors {
    pub fill: [Color32; 2],
    pub name: [Color32; 2],
    /// The line around a note.
    pub line: Color32,
    /// The edge that says at a glance who wrote it (T-232).
    pub edge: [Color32; 2],
}

/// See [`Palette::side_tab`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideTab {
    pub text: Color32,
    /// Behind it when it is the one that shows, and the text on that.
    pub chosen: Color32,
    pub on_chosen: Color32,
}

/// The task board: columns and the cards on them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardColors {
    /// To do, In progress, Done.
    pub columns: [Color32; 3],
    /// The line around a column (transparent = none).
    pub line: Color32,
    /// The dot, count and chosen button of each column.
    pub status: [Color32; 3],
    /// The "New task" field.
    pub new_task: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub card_line: Color32,
    /// A done card, if it looks different from [`Self::card`].
    pub card_done: Color32,
    /// The open task's card, and the line around it.
    pub card_selected: Color32,
    pub card_selected_line: Color32,
    /// The same under the mouse.
    pub card_selected_hover: Color32,
    /// The title on it.
    pub open_text: Color32,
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
    pub button: CornerRadius,
    /// To do / In progress / Done in the task panel.
    pub choices: CornerRadius,
    /// The search field at the top, in the themes where it differs ([`Search`]).
    pub search: u8,
    /// The page's main button ("+ New task").
    pub main_button: u8,
    /// A box you pick by clicking it, and the "Delete board" box.
    pub choice: u8,
    pub menu: u8,
    /// Boxes on a page: cards, groups of settings, notes.
    pub card: u8,
    /// Notes in the task panel.
    pub note: CornerRadius,
    pub column: u8,
    /// Dialogs and other windows on top of the page.
    pub dialog: u8,
    /// Coloured tags and other small labels with a fill ([`Self::tag`] gives the shape).
    pub tag: CornerRadius,
    /// Other round-ended labels and buttons.
    pub pill: CornerRadius,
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
    /// Titles of the cards on the board.
    pub card: Option<Font>,
    /// Text with a voice of its own: who wrote a note, "Tasks:" before a board's name.
    pub italic: Option<Font>,
    /// Buttons, tags and the sidebar.
    pub label: Option<Font>,
    /// Task numbers, and text where every letter must be as wide.
    pub mono: Option<Font>,
}

impl Fonts {
    pub const HUBBA: Self = Self {
        body: None,
        heading: None,
        bold: None,
        card: None,
        italic: None,
        label: None,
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

impl Font {
    pub const fn new(name: &'static str, file: &'static [u8]) -> Self {
        Self {
            name,
            file,
            weight: None,
            scale: 1.0,
        }
    }

    #[must_use]
    pub const fn weight(mut self, weight: f32) -> Self {
        self.weight = Some(weight);
        self
    }

    #[must_use]
    pub const fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }
}

/// The pictures a theme brings: PNG files built into the app, drawn at a fixed size (so
/// twice as big as that, to be sharp on every screen). `None` = hubba's own, if it has one.
#[derive(Clone, Copy, Debug)]
pub struct Pictures {
    /// Instead of the "h" at the top of the sidebar, drawn over its place.
    pub logo: Option<&'static [u8]>,
    /// Instead of the word "hubba" beside it.
    pub wordmark: Option<Wordmark>,
    /// A still picture near the bottom of the sidebar, behind everything there.
    pub sidebar: Option<SidebarArt>,
    /// Instead of the program's own icon in the taskbar and the tray.
    pub icon: Option<AppIcon>,
}

/// The icon outside the window: the taskbar, the tray, the app menu. Square PNGs that
/// must stand out on a dark and on a light taskbar, so on a tile of their own.
#[derive(Clone, Copy, Debug)]
pub struct AppIcon {
    /// 256 pixels.
    pub large: &'static [u8],
    /// The same with fewer details, for 24 pixels and below. 64 pixels, to be scaled down.
    pub small: &'static [u8],
}

/// The name beside the logo, as a picture.
#[derive(Clone, Copy, Debug)]
pub struct Wordmark {
    pub png: &'static [u8],
    /// How high it is drawn, in points.
    pub height: f32,
}

/// See [`Pictures::sidebar`]. It is drawn as wide as the sidebar at its widest, and never
/// smaller: a narrower sidebar shows less of it.
#[derive(Clone, Copy, Debug)]
pub struct SidebarArt {
    pub png: &'static [u8],
    /// The space under it, in points.
    pub above_bottom: f32,
    /// How far from its left edge its motif is (0 to 1): that stays in the middle of the
    /// sidebar as it gets narrower.
    pub focus: f32,
}

impl Pictures {
    pub const HUBBA: Self = Self {
        logo: None,
        wordmark: None,
        sidebar: None,
        icon: None,
    };
}

impl Palette {
    pub fn dark(accent: Color32) -> Self {
        let (muted, success, warning) = (hex(0x9aa3b2), hex(0x22a06b), hex(0xe8734a));
        Self {
            dark: true,
            bg: hex(0x0f1115),
            sidebar: hex(0x14171d),
            panel: hex(0x1a1e26),
            sheet: hex(0x1a1e26),
            sheet_line: hex(0x2a2f3a),
            column: hex(0x151920),
            line: hex(0x2a2f3a),
            text: hex(0xe8eaf0),
            bold: Color32::WHITE,
            muted,
            chip: hex(0x232834),
            button: hex(0x232834),
            accent,
            success,
            warning,
            danger: hex(0xe5484d),
            on_fill: Color32::WHITE,
            field: hex(0x1a1e26),
            search: hex(0x1a1e26),
            outline: Color32::TRANSPARENT,
            hover: hex(0x2a2f3a),
            label: muted,
            nav_text: muted,
            nav_on: hex(0x232834),
            nav_on_text: hex(0xe8eaf0),
            side: hex(0x0f1115),
            title_start: Color32::WHITE,
            high: warning,
            high_fill: Color32::TRANSPARENT,
            note: NoteColors {
                fill: [hex(0x151920); 2],
                name: [muted; 2],
                line: Color32::TRANSPARENT,
                edge: [accent, success],
            },
            shadow: Color32::from_black_alpha(90),
            board: BoardColors {
                columns: [hex(0x111318); 3],
                line: hex(0x2a2f3a),
                status: [muted, accent, success],
                new_task: hex(0x1a1e26),
                card: hex(0x1e232d),
                card_hover: hex(0x252b37),
                card_line: hex(0x343b4a),
                card_done: hex(0x1e232d),
                card_selected: hex(0x1e232d),
                card_selected_line: accent,
                card_selected_hover: hex(0x252b37),
                open_text: hex(0xe8eaf0),
                card_shadow: card_shadow(110),
            },
            corner: Corners::HUBBA,
            size: TextSizes::HUBBA,
            detail: Details::FULL,
            style: Style::PLAIN,
            ink: None,
            glass: None,
            sidebar_film: hex(0x14171d),
            own_heading: false,
            own_bold: false,
            own_mono: false,
            own_italic: false,
        }
    }

    pub fn light(accent: Color32) -> Self {
        let (muted, success, warning) = (hex(0x5c6575), hex(0x1a8a5a), hex(0xc4552b));
        Self {
            dark: false,
            bg: hex(0xf6f7f9),
            sidebar: hex(0xffffff),
            panel: hex(0xffffff),
            sheet: hex(0xffffff),
            sheet_line: hex(0xdde1e8),
            column: hex(0xeef0f4),
            line: hex(0xdde1e8),
            text: hex(0x161a22),
            bold: Color32::BLACK,
            muted,
            chip: hex(0xe6e9ef),
            button: hex(0xe6e9ef),
            accent,
            success,
            warning,
            field: hex(0xffffff),
            search: hex(0xffffff),
            hover: hex(0xdde1e8),
            label: muted,
            nav_text: muted,
            nav_on: hex(0xe6e9ef),
            nav_on_text: hex(0x161a22),
            side: hex(0xf6f7f9),
            title_start: Color32::BLACK,
            high: warning,
            note: NoteColors {
                fill: [hex(0xeef0f4); 2],
                name: [muted; 2],
                line: Color32::TRANSPARENT,
                edge: [accent, success],
            },
            board: BoardColors {
                columns: [hex(0xe8ebf0); 3],
                line: hex(0xdde1e8),
                status: [muted, accent, success],
                new_task: hex(0xffffff),
                card: Color32::WHITE,
                card_hover: hex(0xfafbfd),
                card_line: hex(0xd3d8e0),
                card_done: Color32::WHITE,
                card_selected: Color32::WHITE,
                card_selected_line: accent,
                card_selected_hover: hex(0xfafbfd),
                open_text: hex(0x161a22),
                card_shadow: card_shadow(28),
            },
            ..Self::dark(accent)
        }
    }

    /// Cards on the page look like the panels on top of it. Each theme says what a panel
    /// looks like; this copies it.
    fn on_paper(self) -> Self {
        Self {
            sheet: self.panel,
            sheet_line: self.line,
            sidebar_film: self.sidebar,
            ..self
        }
    }

    /// A tag's fill for one of the user's tag colours. `hot`: the mouse is over it.
    pub fn tag_fill(&self, tag: Color32, hot: bool) -> Color32 {
        if let Some(ink) = self.ink {
            let strength = if hot { ink.fill * 2.0 } else { ink.fill };
            return ink.fit(tag).gamma_multiply(strength);
        }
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
        if let Some(ink) = self.ink {
            ink.fit(tag)
        } else if self.dark {
            tag.lerp_to_gamma(Color32::WHITE, 0.35)
        } else {
            tag.lerp_to_gamma(Color32::BLACK, 0.3)
        }
    }

    /// How to draw one of the user's tags. `hot`: the mouse is over it. `seen`: how visible
    /// it is, from [`Details::tags`].
    pub fn tag_look(&self, tag: Color32, hot: bool, seen: f32) -> TagLook {
        let (fill, text) = (self.tag_fill(tag, hot), self.tag_text(tag));
        let none = TagLook {
            fill: Color32::TRANSPARENT,
            stroke: Stroke::NONE,
            text: soft(text, seen),
            under: Color32::TRANSPARENT,
        };
        match self.style.tag {
            Tag::Fill => TagLook {
                fill: soft(fill, seen),
                ..none
            },
            Tag::Outline => TagLook {
                fill: if hot { fill } else { none.fill },
                stroke: Stroke::new(1.0, soft(text, 0.55 * seen)),
                ..none
            },
            Tag::Underline => TagLook {
                fill: if hot { fill } else { none.fill },
                text: soft(self.text, (seen + 0.15).min(1.0)),
                under: soft(text, seen),
                ..none
            },
        }
    }

    /// The edge of a card with a bug tag in this colour.
    pub fn stripe(&self, tag: Color32) -> Color32 {
        let Some(mut ink) = self.ink else {
            return tag;
        };
        if self.dark {
            // Deeper than the text on a tag: there is more of it.
            ink.lightness -= 0.06;
            ink.chroma *= 1.3;
        }
        ink.fit(tag)
    }

    /// The line around the sidebar and the bar at the top. The themes leave it to the single
    /// line between them and the page; its place is kept, so nothing moves.
    pub fn panel_edge(&self) -> Stroke {
        let line = if self.style.coloured {
            Color32::TRANSPARENT
        } else {
            self.line
        };
        Stroke::new(1.0, line)
    }

    /// The same, with nothing toned down: for what the mouse is over.
    pub fn clear(&self) -> Self {
        Self {
            detail: Details::FULL,
            ..*self
        }
    }

    /// Font for text painted by hand. In a [`RichText`], use [`ThemedText`].
    pub fn bold_font(&self, size: f32) -> FontId {
        if self.own_bold {
            FontId::new(size, crate::fonts::bold())
        } else {
            FontId::proportional(size)
        }
    }

    /// Font for tags and rows in the sidebar.
    pub fn label_font(&self, size: f32) -> FontId {
        FontId::new(size, crate::fonts::label())
    }

    /// Behind a row of the sidebar under the mouse.
    pub fn nav_hover(&self) -> Color32 {
        if self.style.coloured {
            if self.glass.is_some() {
                return self.nav_on.gamma_multiply(0.4);
            }
            self.nav_on.lerp_to_gamma(self.sidebar, 0.55)
        } else {
            self.chip.gamma_multiply(0.6)
        }
    }

    /// The fill of a field that lies on a card, a side panel or a dialog, where
    /// [`Self::field`] may be the very colour behind it.
    pub fn field_on_panel(&self) -> Color32 {
        if self.field == self.panel && self.outline == Color32::TRANSPARENT {
            self.column
        } else {
            self.field
        }
    }

    /// A tab beside the usual one, on a row of tabs in the colour `behind`: greyer, so
    /// that the first tab reads as the standard one (T-236).
    pub fn side_tab(&self, behind: Color32) -> SideTab {
        SideTab {
            text: self.muted.lerp_to_gamma(behind, 0.25),
            chosen: behind.lerp_to_gamma(self.muted, 0.2),
            on_chosen: self.text.lerp_to_gamma(self.muted, 0.35),
        }
    }

    /// The text on something filled with the warning colour. White can hardly be read on
    /// the orange of hubba dark.
    pub fn on_warning(&self) -> Color32 {
        if self.dark && !self.style.coloured {
            self.bg
        } else {
            self.on_fill
        }
    }

    /// The text on a button in the accent colour. One that can't be pressed is faded,
    /// and then a new theme's [`Self::on_fill`] could not be read.
    pub fn on_accent(&self, enabled: bool) -> Color32 {
        if enabled || (self.dark && !self.style.coloured) {
            self.on_fill
        } else {
            self.text
        }
    }

    /// Behind a small icon in the sidebar that has something cut out of it. Under the mouse,
    /// or in the sidebar's own colour (which on glass is only nearly the right one).
    pub fn sidebar_icon_back(&self, hot: bool) -> Color32 {
        if hot {
            self.sidebar_icon_hover()
        } else if self.glass.is_some() {
            Color32::TRANSPARENT
        } else {
            self.sidebar
        }
    }

    /// Behind a small icon in the sidebar under the mouse.
    pub fn sidebar_icon_hover(&self) -> Color32 {
        if self.style.coloured {
            self.nav_hover()
        } else {
            self.chip
        }
    }

    /// The colours for what is on the open card.
    pub fn on_open_card(&self) -> Self {
        if self.style.open_card != OpenCard::Solid {
            return *self;
        }
        let quiet = self.on_fill.gamma_multiply(0.75);
        Self {
            text: self.on_fill,
            bold: self.on_fill,
            muted: quiet,
            accent: self.on_fill,
            on_fill: self.accent,
            high: self.text,
            high_fill: self.sidebar,
            warning: self.sidebar,
            line: quiet,
            style: Style {
                open_number: OpenNumber::Accent,
                ..self.style
            },
            // Every tag light: colours don't show on the accent.
            ink: self.ink.map(|ink| Ink {
                lightness: 0.95,
                chroma: 0.0,
                ..ink
            }),
            ..*self
        }
    }

    /// Font for a title in a text field.
    pub fn title_font(&self, size: f32) -> FontId {
        if self.own_heading {
            FontId::new(size, crate::fonts::heading())
        } else {
            FontId::proportional(size)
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
        button: CornerRadius::same(8),
        choices: CornerRadius::same(8),
        search: 8,
        main_button: 10,
        choice: 9,
        menu: 10,
        card: 10,
        note: CornerRadius::same(10),
        column: 12,
        dialog: 12,
        tag: CornerRadius::same(99),
        pill: CornerRadius::same(99),
    };

    /// A tag `height` high. One point less than half of it at most, so the left and right
    /// ends keep a short straight edge: a fully round see-through tag gave thin lines on
    /// Windows (T-49).
    pub fn tag(&self, height: f32) -> CornerRadius {
        let round = (height / 2.0 - 1.0).floor().clamp(0.0, 255.0) as u8;
        let CornerRadius { nw, ne, sw, se } = self.tag;
        CornerRadius {
            nw: nw.min(round),
            ne: ne.min(round),
            sw: sw.min(round),
            se: se.min(round),
        }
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

    /// A little bigger, for the themes with fonts of their own.
    pub const ROOMY: Self = Self {
        fine: 11.0,
        label: 12.0,
        tag: 12.5,
        caption: 12.0,
        small: 12.5,
        note: 13.0,
        body: 14.0,
        row: 14.0,
        item: 15.0,
        nav: 15.5,
        nav_icon: 17.0,
        icon: 18.0,
        card: [16.0, 15.5, 15.0],
        pane: 15.0,
        group: 17.0,
        question: 17.0,
        dialog: 19.0,
        section: 19.0,
        task: 23.0,
        big: 21.0,
        page: 27.0,
        code: 30.0,
    };
}

/// Text in the theme's own fonts. Use these instead of `RichText::strong` and `monospace`.
pub trait ThemedText {
    /// A title: the theme's heading font, in the bold text colour.
    fn title(self, p: &Palette) -> RichText;
    /// Bold text that isn't a title.
    fn bold(self, p: &Palette) -> RichText;
    /// The title of a card on the board.
    fn card_title(self, p: &Palette) -> RichText;
    /// The words on a grey button.
    fn button(self, p: &Palette) -> RichText;
    /// Text in the theme's italic font, or bold if it has none.
    fn italic(self, p: &Palette) -> RichText;
    /// A task's number ("WEB-3").
    fn number(self, p: &Palette) -> RichText;
}

impl ThemedText for RichText {
    fn title(self, p: &Palette) -> RichText {
        let text = self.strong();
        if p.own_heading {
            text.family(crate::fonts::heading())
                .extra_letter_spacing(p.style.title_spacing)
        } else {
            text
        }
    }

    fn bold(self, p: &Palette) -> RichText {
        if p.own_bold {
            self.strong().family(crate::fonts::bold())
        } else {
            self.strong()
        }
    }

    fn card_title(self, _p: &Palette) -> RichText {
        self.family(crate::fonts::card())
    }

    fn button(self, p: &Palette) -> RichText {
        self.family(p.label_font(1.0).family)
    }

    fn italic(self, p: &Palette) -> RichText {
        if p.own_italic {
            self.family(crate::fonts::italic())
        } else {
            self.bold(p)
        }
    }

    fn number(self, p: &Palette) -> RichText {
        if p.own_bold && !p.own_mono {
            self.family(crate::fonts::bold())
        } else {
            self.monospace()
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
            assert_eq!(medium, (theme.palette)(accent).on_paper());
        }
    }

    /// The empty part of a progress bar ([`crate::theme::progress`]), on a card and on the page.
    #[test]
    fn a_progress_bar_shows_how_much_is_left() {
        for theme in crate::theme::THEMES {
            for strength in [Strength::Light, Strength::Medium, Strength::Strong] {
                let p = theme.palette(hex(0x5b6cff), strength);
                let bar = p.unfilled();
                for (behind, least) in [(p.panel, 35), (p.bg, 20)] {
                    let apart: u32 = (0..3).map(|i| u32::from(bar[i].abs_diff(behind[i]))).sum();
                    assert!(apart >= least, "{}: {bar:?} on {behind:?}", theme.id);
                }
            }
        }
    }

    #[test]
    fn a_tag_keeps_a_short_straight_edge() {
        let round = Corners::HUBBA;
        assert_eq!(round.tag(20.0), CornerRadius::same(9));
        let square = Corners {
            tag: CornerRadius::same(3),
            ..round
        };
        assert_eq!(square.tag(20.0), CornerRadius::same(3));
    }
}
