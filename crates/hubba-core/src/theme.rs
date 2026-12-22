//! Colours and a few small widgets so every plugin looks like part of the same app.
//!
//! In a plugin: `let p = theme::palette(ui.ctx());` and use `p.muted`, `p.accent`, …
//! or the helpers below (`card`, `chip`, `section_label`, `group`).

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// The app's colours. The app picks one (dark/light + accent) and stores it in the context.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub column: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub chip: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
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
            muted: hex(0x9aa3b2),
            chip: hex(0x232834),
            accent,
            success: hex(0x22a06b),
            warning: hex(0xe8734a),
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
            muted: hex(0x5c6575),
            chip: hex(0xe6e9ef),
            accent,
            success: hex(0x1a8a5a),
            warning: hex(0xc4552b),
        }
    }

    /// Turn this palette into egui's global style.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let r = CornerRadius::same(8);
        v.override_text_color = Some(self.text);
        v.panel_fill = self.bg;
        v.window_fill = self.panel;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = self.panel;
        v.faint_bg_color = self.column;
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, self.accent);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, self.panel),
            (&mut v.widgets.inactive, self.chip),
            (&mut v.widgets.hovered, self.line),
            (&mut v.widgets.active, self.line),
            (&mut v.widgets.open, self.chip),
        ] {
            w.corner_radius = r;
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        v.widgets.inactive.bg_stroke = Stroke::NONE;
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
        });
        ctx.data_mut(|d| d.insert_temp(palette_id(), *self));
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
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
}

/// A small rounded label, for tags.
pub fn chip(ui: &mut Ui, p: &Palette, text: &str) {
    Frame::new()
        .fill(p.chip)
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(p.muted))
        });
}

/// Small uppercase grey heading, e.g. "DESCRIPTION".
pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .strong()
            .color(p.muted),
    );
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
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(icon).size(15.0).color(p.accent));
                ui.label(RichText::new(title).size(15.0).strong().color(p.text));
            });
            if !about.is_empty() {
                ui.add(egui::Label::new(RichText::new(about).size(12.5).color(p.muted)).wrap());
            }
            ui.add_space(6.0);
            add(ui)
        })
        .inner;
    ui.add_space(14.0);
    r
}

/// Red for "remove" crosses on hover and other destructive hovers.
pub const DANGER: Color32 = hex(0xe5484d);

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
        Tone::Remove => (p.muted, DANGER),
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
        egui::FontId::proportional(10.5),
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
        let knob = if *on { Color32::WHITE } else { p.text };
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
        ui.fonts_mut(|f| f.layout_no_wrap(t.to_owned(), egui::FontId::proportional(13.0), p.text))
    });
    let arrow =
        ui.fonts_mut(|f| f.layout_no_wrap("▾".into(), egui::FontId::proportional(11.0), p.muted));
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
            CornerRadius::same(6),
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
                text_button(ui, if open { "▴" } else { "▾" }, 18.0, Tone::Quiet)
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
