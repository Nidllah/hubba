//! The look of hubba, so every plugin looks like part of the same app.
//!
//! In a plugin: `let p = theme::palette(ui.ctx());` and use its colours (`p.muted`), text
//! sizes (`p.size.note`) and corners (`p.corner.button`), or the helpers below (`card`,
//! `chip`, `section_label`, `group`). Never write a colour, size or corner of your own: a
//! theme ([`Theme`]) can change them all. What a theme is made of is in `look.rs`, how it
//! draws things in `style.rs`, and each theme has a file of its own (`fjord.rs`).

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};

mod fjord;
mod ink;
mod look;
mod style;

pub use fjord::FJORD;
pub use ink::Ink;
pub use look::*;
pub use style::*;

/// Every theme, in the order Settings shows them.
pub static THEMES: [&Theme; 3] = [&HUBBA_DARK, &FJORD, &HUBBA_LIGHT];

/// The theme with this [`Theme::id`].
pub fn find(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id).copied()
}

impl Palette {
    /// Turn this palette into egui's global style.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let r = CornerRadius::same(self.corner.button);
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
            (&mut v.widgets.inactive, self.chip),
            (&mut v.widgets.hovered, self.hover),
            (&mut v.widgets.active, self.hover),
            (&mut v.widgets.open, self.chip),
        ] {
            w.corner_radius = r;
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
        }
        if self.style.coloured {
            // An empty checkbox, which would be hard to see on a card.
            v.widgets.inactive.bg_fill = self.field;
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

/// The current palette (set by the app every frame).
pub fn palette(ctx: &egui::Context) -> Palette {
    ctx.data(|d| d.get_temp(palette_id()))
        .unwrap_or_else(|| Palette::dark(hex(0x5b6cff)))
}

pub const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// A rounded "card" frame (like the task cards). Use `.show(ui, |ui| …)`.
pub fn card(p: &Palette, selected: bool) -> Frame {
    Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, if selected { p.accent } else { p.line }))
        .corner_radius(p.corner.card)
        .inner_margin(Margin::same(12))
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

/// A page's title with a first word some themes tone down: "Tasks: Garden app".
pub fn page_title(ui: &Ui, p: &Palette, start: &str, rest: &str) -> egui::WidgetText {
    let size = p.size.page;
    if p.title_start == p.bold {
        return RichText::new(format!("{start} {rest}"))
            .size(size)
            .title(p)
            .into();
    }
    let color = soft(p.title_start, p.detail.nav);
    let start = RichText::new(format!("{start} "))
        .size(size)
        .extra_letter_spacing(p.style.title_spacing)
        .color(color);
    let rest = RichText::new(rest).size(size).title(p).color(p.bold);
    texts(ui, [start, rest])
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

/// Small uppercase grey heading, e.g. "DESCRIPTION".
pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    let mut text = RichText::new(text.to_uppercase())
        .size(p.size.label)
        .bold(p)
        .color(soft(p.muted, p.detail.labels));
    if p.style.label != Label::Plain {
        text = text.extra_letter_spacing(1.2);
    }
    ui.label(text);
}

/// The same, for a part of a page: some themes draw a line from it to the right edge.
pub fn section_heading(ui: &mut Ui, p: &Palette, text: &str) {
    if p.style.label == Label::Plain {
        section_label(ui, p, text);
        return;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        section_label(ui, p, text);
        let line = ui.available_rect_before_wrap();
        let y = ui.min_rect().center().y;
        ui.painter().hline(
            line.left() + 4.0..=line.right(),
            y,
            Stroke::new(1.0, soft(p.line, 0.8)),
        );
    });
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

/// A few choices of which one is on, in one row. Returns the one that was clicked. As wide
/// as there is room for, with the same air around every word; `fill` is behind the chosen
/// one.
pub fn switch(ui: &mut Ui, p: &Palette, names: &[&str], on: usize, fill: Color32) -> Option<usize> {
    const HEIGHT: f32 = 30.0;
    let pad = 4.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), HEIGHT + 2.0 * pad),
        egui::Sense::hover(),
    );
    let outer = p.corner.button.saturating_add(pad as u8);
    ui.painter().rect(
        rect,
        outer,
        p.field,
        Stroke::new(1.0, p.line),
        egui::StrokeKind::Inside,
    );
    let font = p.bold_font(p.size.body);
    let galleys: Vec<_> = names
        .iter()
        .map(|n| {
            ui.painter()
                .layout_no_wrap((*n).to_owned(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let gap = 4.0;
    let words: f32 = galleys.iter().map(|g| g.size().x).sum();
    let room = rect.width() - 2.0 * pad - gap * (names.len() as f32 - 1.0) - words;
    let air = (room / names.len() as f32).max(0.0);
    let mut clicked = None;
    let mut x = rect.left() + pad;
    for (i, galley) in galleys.into_iter().enumerate() {
        let w = galley.size().x + air;
        let part =
            egui::Rect::from_min_size(egui::pos2(x, rect.top() + pad), egui::vec2(w, HEIGHT));
        x += w + gap;
        let r = ui
            .interact(
                part,
                ui.scope_id().with(("switch", names[i])),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), i == on, names[i])
        });
        let hot = r.hovered() || r.has_focus();
        let (behind, text) = if i == on {
            (fill, p.on_fill)
        } else if hot {
            (p.chip, p.text)
        } else {
            (Color32::TRANSPARENT, soft(p.muted, p.detail.nav))
        };
        ui.painter().rect_filled(part, p.corner.button, behind);
        let at = part.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, text);
        if r.clicked() && i != on {
            clicked = Some(i);
        }
    }
    clicked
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
    let r = Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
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
            });
            if !about.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(about).size(p.size.note).color(p.muted)).wrap(),
                );
            }
            ui.add_space(6.0);
            add(ui)
        })
        .inner;
    ui.add_space(14.0);
    r
}

/// How a [`text_button`] looks at rest and on hover.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// Grey text that turns to normal text colour (Refresh, Rename, Settings ▸).
    Quiet,
    /// Accent-coloured text, like a link.
    Link,
    /// Warning-coloured text (Unpair, Delete task).
    Danger,
    /// A small "✕": grey at rest, red on hover.
    Remove,
}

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
        Tone::Danger => (p.warning, p.warning),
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
    ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
    let r = ui.add(b);
    ui.spacing_mut().button_padding = pad;
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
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
        let off = if r.hovered() { p.muted } else { p.line };
        let track = if *on { p.accent } else { off };
        let radius = rect.height() / 2.0;
        ui.painter().rect_filled(rect, radius, track);
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        let knob = if *on { p.on_fill } else { p.text };
        ui.painter()
            .circle_filled(egui::pos2(x, rect.center().y), radius - 3.0, knob);
    }
    r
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

/// Shows `add_contents` partly, about `folded` points high, with the bottom fading out
/// and a small "▾" under it (T-73). Clicking the arrow or the faded part shows it all;
/// "▴" folds it again. Content no taller than `folded` shows in full with no arrow.
/// `set_open` forces it open or folded this frame (e.g. folded each time a page opens).
pub fn fade_fold(
    ui: &mut Ui,
    id: egui::Id,
    folded: f32,
    set_open: Option<bool>,
    add_contents: impl FnOnce(&mut Ui),
) {
    let p = palette(ui.ctx());
    let mut open = set_open.unwrap_or_else(|| ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)));
    let full = ui.data(|d| d.get_temp::<f32>(id.with("height")));
    let t = ui.ctx().animate_bool_responsive(id.with("anim"), open);
    let limit = match full {
        Some(h) if h > folded + 1.0 => egui::lerp(folded..=h, t),
        // First frame: height unknown yet, show it folded.
        None if !open => folded,
        Some(_) | None => f32::INFINITY,
    };
    let top = ui.cursor().min;
    let w = ui.available_width();
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(top, egui::vec2(w, 100_000.0)))
            .id_salt(id),
    );
    let clip = egui::Rect::from_min_size(top, egui::vec2(w, limit.min(100_000.0)));
    child.set_clip_rect(clip.intersect(ui.clip_rect()));
    add_contents(&mut child);
    let content = child.min_rect();
    let h = content.height();
    ui.data_mut(|d| d.insert_temp(id.with("height"), h));
    let shown = h.min(limit);
    let area = egui::Rect::from_min_size(top, egui::vec2(content.width(), shown));
    ui.allocate_rect(area, egui::Sense::hover());
    if h <= folded + 1.0 {
        return;
    }
    if shown < h - 0.5 {
        // Fade the last bit into the card it is in (see [`group`]).
        let fade_h = 40.0f32.min(shown);
        let r = egui::Rect::from_min_max(
            egui::pos2(area.left(), area.bottom() - fade_h),
            area.right_bottom(),
        );
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(r.left_top(), Color32::TRANSPARENT);
        mesh.colored_vertex(r.right_top(), Color32::TRANSPARENT);
        mesh.colored_vertex(r.right_bottom(), p.panel);
        mesh.colored_vertex(r.left_bottom(), p.panel);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(mesh);
        if !open
            && ui
                .interact(r, id.with("fade"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            open = true;
        }
    }
    let clicked = ui
        .allocate_ui_with_layout(
            egui::vec2(content.width(), 20.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                text_button(ui, if open { "▴" } else { "▾" }, p.size.icon, Tone::Quiet)
                    .on_hover_text(if open { "Show less" } else { "Show all" })
                    .clicked()
            },
        )
        .inner;
    if clicked {
        open = !open;
    }
    ui.data_mut(|d| d.insert_temp(id, open));
}
