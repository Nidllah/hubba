//! The look of hubba, so every plugin looks like part of the same app.
//!
//! In a plugin: `let p = theme::palette(ui.ctx());` and use its colours (`p.muted`), text
//! sizes (`p.size.note`) and corners (`p.corner.button`), or the helpers below (`card`,
//! `chip`, `section_label`, `group`). Never write a colour, size or corner of your own: a
//! theme ([`Theme`]) can change them all. What a theme is made of is in `look.rs`, how it
//! draws things in `style.rs`, its glass in `glass.rs`, and each theme has a file of its own (`fjord.rs`).

use egui::{Align, Color32, Frame, Layout, Margin, RichText, Stroke, Ui};

mod cabaret;
mod dialog;
mod draw;
mod fjord;
mod folio;
mod glass;
mod ink;
mod look;
mod offset;
mod relay;
mod sorbet;
mod style;

pub use cabaret::CABARET;
pub use dialog::{answers, Dialog};
pub use draw::*;
pub use fjord::FJORD;
pub use folio::FOLIO;
pub use glass::{pane, round_off, Back, Glass, GlassAmount, GlassLook};
pub use ink::Ink;
pub use look::*;
pub use offset::OFFSET;
pub use relay::RELAY;
pub use sorbet::SORBET;
pub use style::*;

/// Every theme, in the order Settings shows them.
pub static THEMES: [&Theme; 8] = [
    &HUBBA_DARK,
    &FJORD,
    &RELAY,
    &CABARET,
    &HUBBA_LIGHT,
    &FOLIO,
    &SORBET,
    &OFFSET,
];

/// The theme with this [`Theme::id`].
pub fn find(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id).copied()
}

impl Palette {
    /// The empty part of a progress bar: clear on a card and on the page, and easy to read
    /// text on. (A light theme may have nearly black lines, a dark one chips like its cards.)
    pub fn unfilled(&self) -> Color32 {
        if self.glass.is_some() {
            self.muted.gamma_multiply(0.3)
        } else if self.dark {
            self.line
        } else {
            self.chip
        }
    }

    /// Turn this palette into egui's global style.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let r = self.corner.button;
        v.override_text_color = Some(self.text);
        v.panel_fill = self.bg;
        v.window_fill = self.panel;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = self.corner.dialog.into();
        v.menu_corner_radius = self.corner.menu.into();
        v.extreme_bg_color = self.field;
        v.faint_bg_color = self.column;
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, self.accent);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, self.panel),
            (&mut v.widgets.inactive, self.button),
            (&mut v.widgets.hovered, self.hover),
            (&mut v.widgets.active, self.hover),
            (&mut v.widgets.open, self.button),
        ] {
            w.corner_radius = r;
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
        }
        if self.style.coloured {
            // The rail of a slider, which would be hard to see on a card.
            v.widgets.inactive.bg_fill = self.unfilled();
        }
        // What `RichText::strong` is drawn in.
        v.widgets.active.fg_stroke.color = self.bold;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        v.widgets.inactive.bg_stroke = Stroke::new(outline_width(self), self.outline);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, self.line);
        v.widgets.active.bg_stroke = Stroke::new(1.0, self.accent);
        // Every button shows a pointing hand on hover, so clickable things feel
        // clickable (T-69). Custom widgets set it themselves.
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);
        ctx.set_visuals(v);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = egui::vec2(8.0, 8.0);
            s.spacing.button_padding = egui::vec2(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            for style in [
                egui::TextStyle::Body,
                egui::TextStyle::Button,
                egui::TextStyle::Monospace,
            ] {
                if let Some(font) = s.text_styles.get_mut(&style) {
                    font.size = self.size.body;
                }
            }
        });
        ctx.data_mut(|d| d.insert_temp(palette_id(), *self));
    }
}

fn outline_width(p: &Palette) -> f32 {
    if p.outline == Color32::TRANSPARENT {
        0.0
    } else {
        1.0
    }
}

fn palette_id() -> egui::Id {
    egui::Id::unique("hubba-palette")
}

/// Whether the person asked their computer for less movement. Then nothing slides, glides
/// or glows: show the result at once.
pub fn still(ctx: &egui::Context) -> bool {
    ctx.global_style().animation_time <= 0.0
}

/// Tell every plugin, and egui's own animations, about [`still`].
pub fn set_still(ctx: &egui::Context, still: bool) {
    let time = if still {
        0.0
    } else {
        egui::Style::default().animation_time
    };
    ctx.all_styles_mut(|s| s.animation_time = time);
}

/// The current palette (set by the app every frame).
pub fn palette(ctx: &egui::Context) -> Palette {
    ctx.data(|d| d.get_temp(palette_id()))
        .unwrap_or_else(|| Palette::dark(hex(0x5b6cff)))
}

pub const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// A rounded "card" on the page (like the task cards), as frosted glass in a theme that is
/// drawn in that. Use `.show(ui, |ui| …)`.
pub fn card(p: &Palette, selected: bool) -> Card<'_> {
    let line = if selected { p.accent } else { p.sheet_line };
    Card {
        p,
        frame: Frame::new()
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, line))
            .corner_radius(p.corner.card)
            .inner_margin(Margin::same(12)),
    }
}

/// See [`card`].
pub struct Card<'a> {
    p: &'a Palette,
    frame: Frame,
}

impl Card<'_> {
    #[must_use]
    pub fn fill(mut self, fill: Color32) -> Self {
        self.frame = self.frame.fill(fill);
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
        pane(ui, self.p, self.frame, add)
    }

    /// For contents that can't be drawn in one function: show [`Back::frame`] and paint after.
    pub fn back(self, ui: &Ui) -> Back {
        Back::new(ui, self.frame)
    }
}

/// Add a progress bar. Its empty part is as visible on a card as on the page: egui paints it
/// like a text field, which in some themes has the colour of a card.
pub fn progress(ui: &mut Ui, p: &Palette, bar: egui::ProgressBar) -> egui::Response {
    let field = std::mem::replace(&mut ui.visuals_mut().extreme_bg_color, p.unfilled());
    let response = ui.add(bar);
    ui.visuals_mut().extreme_bg_color = field;
    response
}

/// A small rounded label, for tags.
pub fn chip(ui: &mut Ui, p: &Palette, text: &str) {
    Frame::new()
        .fill(p.chip)
        .corner_radius(p.corner.pill)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(p.size.label).color(p.muted))
        });
}

/// A short text on a small label of a colour. No taller than the text itself to the layout,
/// so a row is as high in a theme with these as in one without.
pub fn badge(ui: &mut Ui, p: &Palette, text: RichText, fill: Color32) -> egui::Response {
    let text: egui::WidgetText = text.into();
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let (rect, response) =
        ui.allocate_exact_size(galley.size() + egui::vec2(12.0, 0.0), egui::Sense::hover());
    let back = rect.expand2(egui::vec2(0.0, 2.0));
    ui.painter()
        .rect_filled(back, p.corner.tag(back.height()), fill);
    ui.painter()
        .galley(rect.min + egui::vec2(6.0, 0.0), galley, p.text);
    response
}

/// How wide and high [`waiting_count`] is for `n`.
pub fn waiting_count_size(p: &Palette, n: usize) -> egui::Vec2 {
    let high = p.size.small + 7.0;
    let digits = if n < 10 { 0.0 } else { 7.0 };
    egui::vec2(high + digits, high)
}

/// The number of things that wait for the person's answer, in the warning colour (T-246).
/// `lift` 0 to 1: how much the mouse is on it, where it can be clicked. Then it grows, gets
/// lighter and has a ring around it.
pub fn waiting_count(
    painter: &egui::Painter,
    p: &Palette,
    center: egui::Pos2,
    n: usize,
    lift: f32,
) {
    let size = waiting_count_size(p, n) + egui::Vec2::splat(3.0 * lift);
    let rect = egui::Rect::from_center_size(center, size);
    if lift > 0.0 {
        let ring = p.warning.gamma_multiply(0.4 * lift);
        painter.rect_filled(rect.expand(3.0), p.corner.pill, ring);
    }
    let fill = p.warning.lerp_to_gamma(p.text, 0.25 * lift);
    painter.rect_filled(rect, p.corner.pill, fill);
    let text = if n < 100 {
        n.to_string()
    } else {
        "99+".to_owned()
    };
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        text,
        p.bold_font(p.size.small),
        p.on_warning(),
    );
}

/// The number of [`waiting_count`] as a button of its own on top of a row, `click` big. It
/// says so under the mouse. Returns true when it was clicked.
pub fn waiting_button(
    ui: &Ui,
    p: &Palette,
    id: egui::Id,
    center: egui::Pos2,
    click: egui::Rect,
    n: usize,
) -> bool {
    let resp = ui
        .interact(click, id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if n == 1 {
            "An AI needs your answer. Click to open the task".to_owned()
        } else {
            format!("{n} tasks need your answer. Click to open them one by one")
        });
    let lift = ui.ctx().animate_bool(id, resp.hovered());
    // Pressed: it sinks back.
    let lift = if resp.is_pointer_button_down_on() {
        lift * 0.3
    } else {
        lift
    };
    waiting_count(ui.painter(), p, center, n, lift);
    resp.clicked()
}

/// The colour of a row in the sidebar: the page you are on, one under the mouse, or neither.
pub fn nav_color(p: &Palette, on: bool, hot: bool) -> Color32 {
    match (on, hot) {
        (true, _) => p.nav_on_text,
        (_, true) => p.nav_text,
        _ => soft(p.nav_text, p.detail.nav),
    }
}

/// The font of a row in the sidebar or in Settings' menu.
pub fn nav_font(p: &Palette, size: f32, on: bool) -> egui::FontId {
    if on {
        p.bold_font(size)
    } else {
        p.label_font(size)
    }
}

/// A button with only a sign that `draw` paints, in the colour it is given: grey, and on a
/// soft background under the mouse.
pub fn sign_button(
    ui: &mut Ui,
    p: &Palette,
    size: egui::Vec2,
    name: &str,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
    let hot = r.hovered() || r.has_focus() || open;
    if hot {
        let back = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(rect, p.corner.button, back);
    }
    let color = if hot { p.text } else { p.muted };
    draw(ui.painter(), rect.center(), color);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Texts that look different, as one line of text.
pub fn texts(ui: &Ui, texts: impl IntoIterator<Item = RichText>) -> egui::WidgetText {
    let mut job = egui::text::LayoutJob::default();
    for text in texts {
        text.append_to(
            &mut job,
            ui.style(),
            egui::FontSelection::Default,
            egui::Align::Center,
        );
    }
    job.into()
}

/// A button filled with a strong colour: the accent, or a warning for what can't be undone.
pub trait FilledButton {
    #[must_use]
    fn filled(self, p: &Palette, fill: Color32) -> Self;
}

impl FilledButton for egui::Button<'_> {
    fn filled(self, p: &Palette, fill: Color32) -> Self {
        let button = self.fill(fill);
        if p.outline == Color32::TRANSPARENT {
            button
        } else {
            // Not the grey line other buttons have in this theme.
            button.stroke(Stroke::new(1.0, fill))
        }
    }
}

/// Something small and grey that a theme may tone down (`amount`, from [`Palette::detail`]):
/// drawn in full while the mouse is over it or the keyboard is on it.
pub fn quiet(
    ui: &mut Ui,
    amount: f32,
    add: impl FnOnce(&mut Ui) -> egui::Response,
) -> egui::Response {
    if amount >= 1.0 {
        return add(ui);
    }
    let id = ui.next_auto_id().with("quiet");
    let lit = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let before = ui.opacity();
    if !lit {
        ui.multiply_opacity(amount);
    }
    let r = add(ui);
    ui.set_opacity(before);
    let now = r.hovered() || r.has_focus();
    if now != lit {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.request_repaint();
    }
    r
}

/// One group of settings in its own card: an accent icon, a bold title, an optional
/// one-line explanation, then `add`. Groups are spaced apart, so a page made of them
/// reads as separate blocks (Settings page, T-97). Plugins can use it in `settings_ui`.
pub fn group<R>(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    about: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    group_with(ui, p, icon, title, about, |_| {}, add)
}

/// The same with something at the right end of the title's row (drawn from the right).
pub fn group_with<R>(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    about: &str,
    beside: impl FnOnce(&mut Ui),
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.sheet_line))
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(16, 14));
    let r = pane(ui, p, frame, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(icon).size(p.size.group).color(p.accent));
            ui.label(
                RichText::new(title)
                    .size(p.size.group)
                    .title(p)
                    .color(p.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), beside);
        });
        if !about.is_empty() {
            ui.add(egui::Label::new(RichText::new(about).size(p.size.note).color(p.muted)).wrap());
        }
        ui.add_space(6.0);
        add(ui)
    })
    .inner;
    ui.add_space(14.0);
    r
}

/// The line about a [`setting`], quiet or in a colour that says how it is going.
#[derive(Clone, Copy)]
pub struct Help<'a>(&'a str, Option<Color32>);

impl<'a> From<&'a str> for Help<'a> {
    fn from(text: &'a str) -> Self {
        Self(text, None)
    }
}

impl<'a> From<(&'a str, Color32)> for Help<'a> {
    fn from((text, color): (&'a str, Color32)) -> Self {
        Self(text, Some(color))
    }
}

/// One setting: its name with a line about it to the left, and what changes it to the right,
/// `width` wide (drawn from the left). Under the name if there is no room beside it: then it
/// has the whole row. `help` can
/// have a colour: `(text, color)`.
pub fn setting<'a, R>(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    help: impl Into<Help<'a>>,
    width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    const APART: f32 = 12.0;
    /// Less than this for the words, and what changes it goes under them.
    const WORDS: f32 = 170.0;
    let Help(help, color) = help.into();
    let room = ui.available_width();
    let under = room < width + APART + WORDS;
    let words = if under { room } else { room - width - APART };
    let text = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(name).bold(p));
        if !help.is_empty() {
            let help = RichText::new(help)
                .size(p.size.note)
                .color(color.unwrap_or(p.muted));
            ui.add(egui::Label::new(help).wrap());
        }
    };
    let beside = Layout::left_to_right(Align::Center);
    let line = ui.spacing().interact_size.y;
    if under {
        ui.vertical(text);
        let size = egui::vec2(room, line);
        return ui.allocate_ui_with_layout(size, beside, control).inner;
    }
    // As high as the words, so that both are in the middle of the row.
    let lines = |text: &str, font: egui::FontId| {
        let galley = ui
            .painter()
            .layout(text.to_owned(), font, p.text, words.max(1.0));
        galley.size().y
    };
    let mut high = lines(name, p.bold_font(p.size.body));
    if !help.is_empty() {
        high += 2.0 + lines(help, egui::FontId::proportional(p.size.note));
    }
    let over = ((line - high) / 2.0).max(0.0);
    let high = high.max(line);
    ui.allocate_ui_with_layout(egui::vec2(room, high), beside, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_min_height(high);
        ui.allocate_ui_with_layout(
            egui::vec2(words, high),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(words);
                ui.add_space(over);
                text(ui);
            },
        );
        ui.add_space(APART);
        ui.allocate_ui_with_layout(egui::vec2(width, high), beside, |ui| {
            ui.reset_style();
            control(ui)
        })
        .inner
    })
    .inner
}

/// A [`setting`] that is on or off. Returns whether it was pressed.
pub fn setting_switch<'a>(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    help: impl Into<Help<'a>>,
    on: &mut bool,
) -> bool {
    setting(ui, p, name, help, 34.0, |ui| {
        let tip = if *on { "On" } else { "Off" };
        toggle(ui, on).on_hover_text(tip).changed()
    })
}

/// The "···" button: what else can be done here.
pub fn more_button(ui: &mut Ui, p: &Palette) -> egui::Response {
    let mut text = RichText::new("···").bold(p);
    if p.style.coloured {
        text = text.color(more_text(p, p.text));
    }
    let b = ui.add(egui::Button::new(text));
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "More"));
    more_dots(ui.painter(), p, b.rect, p.text);
    b.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// How a [`text_button`] looks at rest and on hover.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// Grey text that turns to normal text colour (Refresh, Rename, Settings ▸).
    Quiet,
    /// Accent-coloured text, like a link.
    Link,
    /// Red text, for what removes something (Unpair, Delete task).
    Danger,
    /// A small "✕": grey at rest, red on hover.
    Remove,
}

const TEXT_BUTTON_PAD: egui::Vec2 = egui::vec2(6.0, 3.0);

/// A frameless text button that still feels clickable (T-69): on hover it gets a
/// soft background, brighter text and a pointing hand. Use it instead of
/// `Button::new(..).frame(false)`, which gives no hover feedback at all.
pub fn text_button(ui: &mut Ui, text: &str, size: f32, tone: Tone) -> egui::Response {
    let p = palette(ui.ctx());
    let id = ui.next_auto_id();
    let hovered = ui.is_enabled() && ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let (rest, hover) = match tone {
        Tone::Quiet => (p.muted, p.text),
        Tone::Link => (p.accent, p.accent),
        Tone::Danger => (p.danger, p.danger),
        Tone::Remove => (p.muted, p.danger),
    };
    let mut rt = RichText::new(text)
        .size(size)
        .color(if hovered { hover } else { rest });
    if hovered && tone == Tone::Link {
        rt = rt.underline();
    }
    let mut b = egui::Button::new(rt).frame_when_inactive(false);
    if tone == Tone::Remove {
        b = b.min_size(egui::vec2(22.0, 22.0));
    }
    // Lighter than a real button: less padding. Set and put back on this same ui
    // (not a child scope) so the id read above is the button's own.
    let pad = ui.spacing().button_padding;
    ui.spacing_mut().button_padding = TEXT_BUTTON_PAD;
    let r = ui.add(b);
    ui.spacing_mut().button_padding = pad;
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A [`text_button`] first on its line: its text starts where the texts above it do, and
/// only what shows on hover goes outside.
pub fn text_button_first(ui: &mut Ui, text: &str, size: f32, tone: Tone) -> egui::Response {
    let pad = egui::vec2(TEXT_BUTTON_PAD.x, 0.0);
    let mut row = ui.available_rect_before_wrap();
    row.set_height(ui.spacing().interact_size.y);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row.translate(-pad))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let r = text_button(&mut child, text, size, tone);
    // Without what is outside: a panel that is as wide as what is in it would grow with
    // every frame.
    let used = child.min_rect();
    let inside = egui::Rect::from_min_max(used.min + pad, used.max);
    ui.allocate_rect(inside, egui::Sense::hover());
    r
}

/// A small round "?" next to a heading (T-70). Grey at rest; on hover (or while its
/// explanation is shown) it turns accent and gets a pointing hand. Toggle your own
/// "show the explanation" flag when it is clicked.
pub fn help_dot(ui: &mut Ui, open: bool) -> egui::Response {
    let p = palette(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    let lit = open || resp.hovered();
    let c = rect.center();
    let colour = if lit { p.accent } else { p.muted };
    let fill = if open {
        p.accent.gamma_multiply(0.15)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .circle(c, 7.5, fill, egui::Stroke::new(1.0, colour));
    ui.painter().text(
        c,
        egui::Align2::CENTER_CENTER,
        "?",
        egui::FontId::proportional(p.size.fine),
        colour,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of a menu with an icon. Every icon takes the same room, so the texts line up.
pub fn icon_row<'a>(icon: impl Into<RichText>, text: impl Into<RichText>) -> egui::Button<'a> {
    use egui::AtomExt as _;
    let icon = icon.into().atom_size(egui::vec2(16.0, 14.0));
    egui::Button::new((icon, text.into()))
}

/// The box to tick something with, filled with `color` when `on`.
pub fn tick(
    painter: &egui::Painter,
    p: &Palette,
    r: egui::Rect,
    on: bool,
    hovered: bool,
    color: Color32,
) {
    if !on {
        let line = if hovered { p.text } else { p.muted };
        let stroke = Stroke::new(1.5, line);
        painter.rect_stroke(r, p.corner.tick, stroke, egui::StrokeKind::Inside);
        return;
    }
    painter.rect_filled(r, p.corner.tick, color);
    let c = r.center();
    let mark = vec![
        c + egui::vec2(-3.6, 0.2),
        c + egui::vec2(-1.1, 2.8),
        c + egui::vec2(3.8, -2.6),
    ];
    painter.line(mark, Stroke::new(2.0, p.on_fill));
}

/// A box to tick with its text beside it: use it instead of `ui.checkbox`, whose empty box
/// can hardly be seen on a card. `changed()` is true on the frame it was ticked or unticked.
pub fn checkbox(ui: &mut Ui, on: &mut bool, text: &str) -> egui::Response {
    const BOX: f32 = 16.0;
    const GAP: f32 = 8.0;
    let p = palette(ui.ctx());
    let font = egui::FontId::proportional(p.size.body);
    let room = (ui.available_width() - BOX - GAP).max(60.0);
    let galley = ui.painter().layout(text.to_owned(), font, p.text, room);
    let row = BOX.max(galley.size().y);
    let size = egui::vec2(
        BOX + GAP + galley.size().x,
        row.max(ui.spacing().interact_size.y),
    );
    let (rect, mut r) = ui.allocate_exact_size(size, egui::Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, text));
    if ui.is_rect_visible(rect) {
        let left = rect.left_center();
        let square =
            egui::Rect::from_center_size(left + egui::vec2(BOX / 2.0, 0.0), egui::Vec2::splat(BOX));
        tick(ui.painter(), &p, square, *on, r.hovered(), p.accent);
        let at = left + egui::vec2(BOX + GAP, -galley.size().y / 2.0);
        ui.painter().galley(at, galley, p.text);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An on/off switch, for settings (calmer than a column of checkboxes).
/// Returns the response; `changed()` is true on the frame it was flipped.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let p = palette(ui.ctx());
    let size = egui::vec2(34.0, 19.0);
    let (rect, mut r) = ui.allocate_exact_size(size, egui::Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, ""));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(r.id, *on);
        let (off, off_knob) = match (p.style.coloured || !p.dark, r.hovered()) {
            (true, true) => (p.muted, p.panel),
            (true, false) => (p.muted.lerp_to_gamma(p.panel, 0.4), p.panel),
            (false, true) => (p.muted, p.text),
            (false, false) => (p.line, p.text),
        };
        let track = match (*on, r.hovered()) {
            (true, true) => p.accent.lerp_to_gamma(p.text, 0.2),
            (true, false) => p.accent,
            (false, _) => off,
        };
        let radius = rect.height() / 2.0;
        ui.painter().rect_filled(rect, radius, track);
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        let knob = if *on { p.on_fill } else { off_knob };
        ui.painter()
            .circle_filled(egui::pos2(x, rect.center().y), radius - 3.0, knob);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small framed box with a colour dot, an optional label and "▾" (T-73): the closed
/// form of a colour palette. Open the palette with `egui::Popup::menu(&response)`.
/// `width` stretches the box (the arrow then sits at the right end).
pub fn swatch_button(
    ui: &mut Ui,
    color: Color32,
    label: Option<&str>,
    width: Option<f32>,
) -> egui::Response {
    let p = palette(ui.ctx());
    let (pad, dot, gap) = (8.0, 12.0, 7.0);
    let galley = label.map(|t| {
        ui.fonts_mut(|f| {
            f.layout_no_wrap(
                t.to_owned(),
                egui::FontId::proportional(p.size.body),
                p.text,
            )
        })
    });
    let arrow = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            "▾".into(),
            egui::FontId::proportional(p.size.label),
            p.muted,
        )
    });
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x + gap);
    let h = ui.spacing().interact_size.y.max(24.0);
    let w = (pad + dot + gap + text_w + arrow.size().x + pad).max(width.unwrap_or(0.0));
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hot = resp.hovered()
            || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
        let painter = ui.painter();
        painter.rect(
            rect,
            p.corner.small,
            if hot { p.chip } else { Color32::TRANSPARENT },
            Stroke::new(1.0, if hot { p.muted } else { p.line }),
            egui::StrokeKind::Inside,
        );
        let cy = rect.center().y;
        let mut x = rect.left() + pad;
        painter.circle_filled(egui::pos2(x + dot / 2.0, cy), dot / 2.0, color);
        x += dot + gap;
        if let Some(g) = galley {
            let gh = g.size().y;
            painter.galley(egui::pos2(x, cy - gh / 2.0), g, p.text);
        }
        let ax = rect.right() - pad - arrow.size().x;
        let ah = arrow.size().y;
        painter.galley(
            egui::pos2(ax, cy - ah / 2.0),
            arrow,
            if hot { p.text } else { p.muted },
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod first_on_its_line {
    use super::*;

    /// A side panel is as wide as what is in it, so one point too many each frame and it
    /// grows until it fills the window.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see edit.rs
    fn a_text_button_takes_no_room_outside_the_line() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let left = ui.cursor().left();
            let r = text_button_first(ui, "Delete", 13.0, Tone::Danger);
            assert!(r.rect.left() < left);
            assert!(ui.min_rect().left() >= left);
        });
        out.textures_delta.clear();
    }
}
