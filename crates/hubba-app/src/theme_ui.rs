//! Settings → Appearance: a small picture of every theme, and how much a theme tones down
//! the details (T-180).

use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Sense, Stroke, StrokeKind};
use hubba_core::theme::{self, hex, Palette, Strength, Theme, ThemedText, THEMES};
use hubba_core::JsonStore;

use crate::settings::{Settings, ACCENTS};

/// The themes to choose from, dark ones first.
pub fn chooser(ui: &mut egui::Ui, p: &Palette, settings: &mut JsonStore<Settings>) {
    let mut pick = None;
    for (name, dark) in [("Dark", true), ("Light", false)] {
        ui.label(RichText::new(name).size(p.size.note).bold(p).color(p.muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 8.0);
            let size = tile_size(ui.available_width());
            for t in THEMES.iter().filter(|t| t.dark == dark) {
                let on = settings.get().theme().id == t.id;
                if tile(ui, p, t, settings.get(), on, size) {
                    pick = Some(*t);
                }
            }
        });
        ui.add_space(6.0);
    }
    if let Some(t) = pick {
        settings.update(|s| s.set_theme(t));
    }
    if settings.get().theme().is_hubbas_own() {
        accents(ui, p, settings);
    }
}

const GAP: f32 = 10.0;

/// Four beside each other, two in a narrow window.
fn tile_size(room: f32) -> egui::Vec2 {
    let columns = if room < 440.0 { 2.0 } else { 4.0 };
    let width = ((room - GAP * (columns - 1.0)) / columns).floor().max(90.0);
    vec2(width, (width * 0.66).round() + 30.0)
}

/// One theme: its picture and its name. True when it was clicked.
fn tile(
    ui: &mut egui::Ui,
    p: &Palette,
    t: &Theme,
    settings: &Settings,
    on: bool,
    size: egui::Vec2,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, t.name)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hot = resp.hovered() || resp.has_focus();
        let (fill, line) = if on {
            (p.accent.gamma_multiply(0.14), Stroke::new(2.0, p.accent))
        } else if hot {
            (p.chip, Stroke::new(1.0, p.muted))
        } else {
            (Color32::TRANSPARENT, Stroke::NONE)
        };
        painter.rect(rect, p.corner.card, fill, line, StrokeKind::Inside);
        let look = t.palette(hex(settings.accent), settings.strength);
        let picture = Rect::from_min_max(
            rect.min + vec2(6.0, 6.0),
            pos2(rect.right() - 6.0, rect.bottom() - 28.0),
        );
        miniature(painter, &look, picture, p.line);
        let y = rect.bottom() - 15.0;
        let font = egui::FontId::new(p.size.row, hubba_core::fonts::theme_name(t));
        painter.text(
            pos2(rect.left() + 9.0, y),
            egui::Align2::LEFT_CENTER,
            t.name,
            font,
            p.text,
        );
        if on {
            let c = pos2(rect.right() - 15.0, y);
            painter.circle_filled(c, 7.0, p.accent);
            let tick = [vec2(-3.0, 0.2), vec2(-0.8, 2.4), vec2(3.2, -2.2)];
            painter.add(egui::Shape::line(
                tick.iter().map(|v| c + *v).collect(),
                Stroke::new(1.6, p.on_fill),
            ));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// hubba as small as a stamp, in the theme's colours: the sidebar and three columns.
fn miniature(painter: &egui::Painter, t: &Palette, rect: Rect, line: Color32) {
    let k = rect.width() / 160.0;
    let round = |r: u8| (f32::from(r) * k / 3.0).min(5.0);
    let frame = (6.0 * k).min(6.0);
    let bar = |x: f32, y: f32, w: f32, h: f32, color: Color32| {
        let r = Rect::from_min_size(rect.min + vec2(x, y) * k, vec2(w, h) * k);
        painter.rect_filled(r, 0.0, color);
    };
    painter.rect_filled(rect, frame, t.bg);
    let side = Rect::from_min_size(rect.min, vec2(30.0 * k, rect.height()));
    let left = egui::CornerRadius {
        nw: frame as u8,
        sw: frame as u8,
        ne: 0,
        se: 0,
    };
    painter.rect_filled(side, left, t.sidebar);
    painter.vline(side.right(), rect.y_range(), Stroke::new(1.0, t.line));
    let logo = Rect::from_min_size(rect.min + vec2(5.0, 7.0) * k, vec2(9.0, 9.0) * k);
    painter.rect_filled(logo, round(t.corner.nav).min(3.0), t.accent);
    bar(5.0, 25.0, 20.0, 4.5, t.accent);
    bar(5.0, 35.0, 20.0, 2.5, t.muted.gamma_multiply(0.6));

    let height = rect.height() / k;
    for column in 0..3u8 {
        let x = 38.0 + 40.0 * f32::from(column);
        let area = Rect::from_min_size(rect.min + vec2(x, 8.0) * k, vec2(35.0, height - 16.0) * k);
        painter.rect_filled(
            area,
            round(t.corner.column),
            t.board.columns[usize::from(column)],
        );
        bar(x + 4.0, 12.0, 14.0, 2.5, t.muted.gamma_multiply(0.8));
        for row in 0..(3 - column) {
            let y = 19.0 + 21.0 * f32::from(row);
            let open = column == 1 && row == 0;
            let card = Rect::from_min_size(rect.min + vec2(x + 3.5, y) * k, vec2(28.0, 17.0) * k);
            let (fill, edge) = if open {
                (t.board.card_selected, t.board.card_selected_line)
            } else {
                (t.board.card, t.board.card_line)
            };
            painter.rect(
                card,
                round(t.corner.card),
                fill,
                Stroke::new(1.0, edge),
                StrokeKind::Inside,
            );
            let title = if open { t.board.open_text } else { t.text };
            bar(x + 7.0, y + 5.0, 12.0, 2.5, title.gamma_multiply(0.85));
            if row == 0 && column < 2 {
                bar(x + 22.0, y + 5.0, 6.0, 2.5, t.high);
            }
        }
    }
    painter.rect_stroke(rect, frame, Stroke::new(1.0, line), StrokeKind::Inside);
}

/// The accent colour, for hubba's own two themes.
fn accents(ui: &mut egui::Ui, p: &Palette, settings: &mut JsonStore<Settings>) {
    let accent = settings.get().accent;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Accent colour").color(p.muted));
        ui.add_space(4.0);
        for (c, name) in ACCENTS {
            let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            let on = accent == c;
            let radius = if on || resp.hovered() { 8.5 } else { 7.0 };
            ui.painter().circle_filled(r.center(), radius, hex(c));
            if on {
                ui.painter()
                    .circle_stroke(r.center(), 10.5, Stroke::new(1.5, p.text));
            }
            if resp
                .on_hover_text(name)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                settings.update(|s| s.accent = c);
            }
        }
    });
}

/// "Quieter details": only for the themes that have details to tone down.
pub fn strength(ui: &mut egui::Ui, p: &Palette, settings: &mut JsonStore<Settings>) {
    if settings.get().theme().is_hubbas_own() {
        return;
    }
    let about = "Tones down tags, numbers and small tools.";
    theme::group(ui, p, "◆", "Quieter details", about, |ui| {
        let now = settings.get().strength;
        let names = Strength::ALL.map(Strength::name);
        ui.scope(|ui| {
            ui.set_max_width(320.0);
            let on = Strength::ALL.iter().position(|s| *s == now).unwrap_or(1);
            if let Some(i) = theme::switch(ui, p, &names, on, p.accent) {
                settings.update(|s| s.strength = Strength::ALL[i]);
            }
        });
    });
}
