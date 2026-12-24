//! Drawing the plugin's page with hubba's own widgets.

use crate::sys;

/// The plugin's page (or its section in Settings), handed to [`crate::Plugin::ui`].
///
/// Like egui, it is *immediate mode*: `ui` runs on every frame and draws the whole page
/// from your data. A button returns `true` on the frame it was clicked; change your data
/// right there.
///
/// ```ignore
/// fn ui(&mut self, ui: &mut Ui) {
///     ui.heading("Lights");
///     for light in &mut self.lights {
///         ui.row(|ui| {
///             ui.label(&light.name);
///             if ui.toggle("", &mut light.on) {
///                 // switched: tell the lamp
///             }
///         });
///     }
/// }
/// ```
///
/// Everything uses hubba's colours and looks right in dark and light mode.
pub struct Ui {
    _private: (),
}

/// How [`Ui::text`] looks. Combine with `|`, e.g. `Text::STRONG | Text::MUTED`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Text(i32);

impl Text {
    pub const NORMAL: Text = Text(0);
    pub const STRONG: Text = Text(1);
    pub const MUTED: Text = Text(2);
    pub const SMALL: Text = Text(4);
    pub const MONO: Text = Text(8);
    pub const HEADING: Text = Text(16);
    pub const WARNING: Text = Text(32);
    pub const ACCENT: Text = Text(64);
    pub const SUCCESS: Text = Text(128);
}

impl std::ops::BitOr for Text {
    type Output = Text;
    fn bitor(self, rhs: Text) -> Text {
        Text(self.0 | rhs.0)
    }
}

impl Ui {
    pub(crate) fn new() -> Self {
        Self { _private: () }
    }

    // ---- Text ----

    /// Big bold title.
    pub fn heading(&mut self, text: &str) {
        sys::ui_text(text, Text::HEADING.0);
    }

    /// Normal text (wraps).
    pub fn label(&mut self, text: &str) {
        sys::ui_text(text, 0);
    }

    /// Grey text, for less important things.
    pub fn muted(&mut self, text: &str) {
        sys::ui_text(text, Text::MUTED.0);
    }

    /// Bold text.
    pub fn strong(&mut self, text: &str) {
        sys::ui_text(text, Text::STRONG.0);
    }

    /// Text with any [`Text`] style.
    pub fn text(&mut self, text: &str, style: Text) {
        sys::ui_text(text, style.0);
    }

    /// Small uppercase grey heading for a part of the page, e.g. "LIGHTS".
    pub fn section(&mut self, text: &str) {
        sys::ui_section(text);
    }

    // ---- Buttons ----

    /// A normal button. `true` on the frame it was clicked.
    pub fn button(&mut self, text: &str) -> bool {
        sys::ui_button(text, 0)
    }

    /// The main action of the page (accent colour).
    pub fn primary_button(&mut self, text: &str) -> bool {
        sys::ui_button(text, 1)
    }

    /// A quiet text button without a frame (e.g. "Refresh").
    pub fn quiet_button(&mut self, text: &str) -> bool {
        sys::ui_button(text, 2)
    }

    /// A button that looks like a link.
    pub fn link_button(&mut self, text: &str) -> bool {
        sys::ui_button(text, 3)
    }

    /// A destructive action (e.g. "Delete"), in the warning colour.
    pub fn danger_button(&mut self, text: &str) -> bool {
        sys::ui_button(text, 4)
    }

    /// A small "✕" that turns red on hover, to remove something.
    pub fn remove_button(&mut self) -> bool {
        sys::ui_button("", 5)
    }

    /// A link that opens `url` (http or https) in the browser when clicked.
    pub fn hyperlink(&mut self, text: &str, url: &str) {
        sys::ui_hyperlink(text, url);
    }

    /// A web page from one of the addresses in [`crate::Info::web`], as large as the rest of
    /// the plugin's page. `url` is a full address or `login:<key>/<path>`. Call it on every
    /// frame, last on the page, for as long as it should be seen.
    ///
    /// It works like a browser: scripts, live updates, signing in (hubba remembers it). hubba
    /// asks the user before the first page from an address, and explains it when the page or
    /// the computer's web view is missing. **The plugin gets nothing back**: it can't read or
    /// change the page, or know what is pressed on it. One page at a time.
    ///
    /// Needs hubba 0.2.32: an older hubba can't start a plugin that uses this.
    pub fn web_page(&mut self, url: &str) {
        sys::ui_web(url, 0.0);
    }

    /// [`Ui::web_page`] with a height of its own (at least 240), to have widgets below it.
    pub fn web_page_of_height(&mut self, url: &str, height: f32) {
        sys::ui_web(url, height.max(1.0));
    }

    // ---- Input ----

    /// An on/off switch with a label. Returns `true` when the user flipped it (then
    /// `on` already has the new value).
    pub fn toggle(&mut self, text: &str, on: &mut bool) -> bool {
        let new = sys::ui_toggle(text, *on);
        let changed = new != *on;
        *on = new;
        changed
    }

    /// A checkbox. Returns `true` when it was clicked.
    pub fn checkbox(&mut self, text: &str, on: &mut bool) -> bool {
        let new = sys::ui_checkbox(text, *on);
        let changed = new != *on;
        *on = new;
        changed
    }

    /// A one-line text field. `hint` shows while it is empty. Returns `true` when the text
    /// changed. Check [`Ui::enter_pressed`] right after it to act on Enter.
    pub fn text_input(&mut self, hint: &str, value: &mut String) -> bool {
        Self::edit(hint, value, 0)
    }

    /// A text field for several lines.
    pub fn multiline_input(&mut self, hint: &str, value: &mut String) -> bool {
        Self::edit(hint, value, 1)
    }

    /// A one-line field that hides what is typed (passwords, tokens).
    pub fn password_input(&mut self, hint: &str, value: &mut String) -> bool {
        Self::edit(hint, value, 2)
    }

    fn edit(hint: &str, value: &mut String, flags: i32) -> bool {
        match sys::ui_text_input(hint, value, flags) {
            Some(new) => {
                *value = new;
                true
            }
            None => false,
        }
    }

    /// A slider from `min` to `max`. Returns `true` when the user moved it (also while they
    /// are still dragging: wait a moment before you send it somewhere).
    pub fn slider(&mut self, text: &str, value: &mut f64, min: f64, max: f64) -> bool {
        self.slider_step(text, value, min, max, 0.0)
    }

    /// A slider that moves in steps of `step` (e.g. 1.0 for whole numbers).
    pub fn slider_step(
        &mut self,
        text: &str,
        value: &mut f64,
        min: f64,
        max: f64,
        step: f64,
    ) -> bool {
        let new = sys::ui_slider(text, *value, min, max, step);
        #[expect(clippy::float_cmp, reason = "unchanged values come back bit for bit")]
        let changed = new != *value;
        *value = new;
        changed
    }

    // ---- Small things ----

    /// A progress bar, `fraction` from 0.0 to 1.0, with optional text on it.
    pub fn progress(&mut self, fraction: f32, text: &str) {
        sys::ui_progress(fraction, text);
    }

    /// A small rounded label (like a tag).
    pub fn chip(&mut self, text: &str) {
        sys::ui_chip(text, -1, 0);
    }

    /// A chip in a colour, e.g. `0x22a06b`.
    pub fn chip_colored(&mut self, text: &str, rgb: u32) {
        sys::ui_chip(text, i32::try_from(rgb & 0xff_ffff).unwrap_or(-1), 0);
    }

    /// A chip that can be clicked. `true` on the frame it was clicked.
    pub fn chip_button(&mut self, text: &str) -> bool {
        sys::ui_chip(text, -1, 1)
    }

    /// A thin line.
    pub fn separator(&mut self) {
        sys::ui_separator();
    }

    /// Empty space, in points.
    pub fn space(&mut self, points: f32) {
        sys::ui_space(points);
    }

    /// A tooltip for the widget just added, shown on hover.
    pub fn tooltip(&mut self, text: &str) {
        sys::ui_tooltip(text);
    }

    /// Whether the mouse is over the widget just added.
    pub fn hovered(&self) -> bool {
        sys::ui_last(0)
    }

    /// After a text field: `true` if the user pressed Enter in it.
    pub fn enter_pressed(&self) -> bool {
        sys::ui_last(5)
    }

    /// How much width is left on this line / in this container, in points.
    pub fn available_width(&self) -> f32 {
        sys::ui_available_width()
    }

    // ---- Layout ----

    /// Put what `add` draws side by side (it wraps to the next line when full).
    pub fn row(&mut self, add: impl FnOnce(&mut Ui)) {
        Self::container(0, 0.0, add);
    }

    /// Put what `add` draws under each other (inside a [`Ui::row`], a column in the row).
    pub fn column(&mut self, add: impl FnOnce(&mut Ui)) {
        Self::container(4, 0.0, add);
    }

    /// A rounded card, as wide as there is room.
    pub fn card(&mut self, add: impl FnOnce(&mut Ui)) {
        Self::container(1, 0.0, add);
    }

    /// A card with an accent border, e.g. for the selected item.
    pub fn card_selected(&mut self, add: impl FnOnce(&mut Ui)) {
        Self::container(2, 0.0, add);
    }

    /// A card `width` points wide. Put several in a [`Ui::row`] for a grid of tiles.
    pub fn tile(&mut self, width: f32, add: impl FnOnce(&mut Ui)) {
        Self::container(1, width, add);
    }

    /// Draw `add` greyed out and not clickable when `enabled` is false.
    pub fn enabled(&mut self, enabled: bool, add: impl FnOnce(&mut Ui)) {
        if enabled {
            add(self);
        } else {
            Self::container(3, 0.0, add);
        }
    }

    fn container(kind: i32, width: f32, add: impl FnOnce(&mut Ui)) {
        sys::ui_begin(kind, width);
        add(&mut Ui::new());
        sys::ui_end();
    }
}
