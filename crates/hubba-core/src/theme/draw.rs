//! Draws what a [`Style`](super::Style) asks for. Every function draws hubba's own look for
//! [`Style::PLAIN`](super::Style::PLAIN).

use egui::{pos2, vec2, Color32, CornerRadius, Margin, Painter, Rect, RichText, Stroke, Ui};

use super::look::{soft, Palette, ThemedText};
use super::style::{ColumnHead, Label, Nav, Note, Search, SideEdge, Statuses};

/// A small square standing on its corner, `r` from its middle to a corner.
pub fn diamond(painter: &Painter, center: egui::Pos2, r: f32, color: Color32) {
    let at = |x, y| center + vec2(x, y);
    painter.add(egui::Shape::convex_polygon(
        vec![at(0.0, -r), at(r, 0.0), at(0.0, r), at(-r, 0.0)],
        color,
        Stroke::NONE,
    ));
}

/// The place on a line of text for a [`diamond`].
fn diamond_here(ui: &mut Ui, r: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(2.0 * r, 2.0 * r), egui::Sense::hover());
    diamond(ui.painter(), rect.center(), r, color);
}

/// Behind a row or icon of the sidebar, or of Settings' menu. `end`: there is room for
/// something at the end of the row.
pub fn nav_back(
    painter: &Painter,
    p: &Palette,
    rect: Rect,
    corner: CornerRadius,
    (on, hot): (bool, bool),
    end: bool,
) {
    if !on {
        if hot {
            painter.rect_filled(rect, corner, p.nav_hover());
        }
        return;
    }
    if let Nav::Raised(color) = p.style.nav {
        let shadow = egui::Shadow {
            offset: [0, 4],
            blur: 9,
            spread: 0,
            color,
        };
        painter.add(shadow.as_shape(rect, corner));
    }
    painter.rect_filled(rect, corner, p.nav_on);
    match p.style.nav {
        Nav::Fill | Nav::Raised(_) => {}
        Nav::Outlined(line) | Nav::Diamond(line) => {
            let line = Stroke::new(1.0, line);
            painter.rect_stroke(rect, corner, line, egui::StrokeKind::Inside);
        }
        Nav::Edge(color) => {
            let edge = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
            painter.rect_filled(edge, 0, color);
        }
    }
    if let (true, Nav::Diamond(_)) = (end, p.style.nav) {
        let at = pos2(rect.right() - 16.0, rect.center().y);
        diamond(painter, at, 4.5, p.accent);
    }
}

/// The frame of the search field at the top. `None` = like every other field.
pub fn search_frame(p: &Palette, focused: bool) -> Option<egui::Frame> {
    let frame = egui::Frame::new()
        .fill(p.search)
        .corner_radius(p.corner.search)
        // One less than other fields, for the line around it.
        .inner_margin(Margin::symmetric(11, 8));
    let line = |color| Stroke::new(1.0, if focused { p.accent } else { color });
    match p.style.search {
        Search::Field => None,
        // [`search_line`] draws the rest.
        Search::Underline(..) => Some(frame.inner_margin(Margin::symmetric(4, 9))),
        Search::Outline(color) => Some(frame.stroke(line(color))),
        Search::Raised(color) => {
            let shadow = egui::Shadow {
                offset: [0, 2],
                blur: 7,
                spread: 0,
                color,
            };
            // It would show through glass.
            let shadow = if p.glass.is_some() {
                egui::Shadow::NONE
            } else {
                shadow
            };
            Some(frame.shadow(shadow).stroke(line(Color32::TRANSPARENT)))
        }
    }
}

/// The line under the search field, in the themes that have one.
pub fn search_line(painter: &Painter, p: &Palette, field: Rect, focused: bool) {
    if let Search::Underline(width, color) = p.style.search {
        let line = if focused {
            Stroke::new(width.max(1.5), p.accent)
        } else {
            Stroke::new(width, color)
        };
        painter.hline(field.x_range(), field.bottom(), line);
    }
}

/// The pattern of a column, and the band and lines around its name. To be drawn on the
/// column's own colour. `head` is how far down the name's row reaches.
pub fn column_back(p: &Palette, column: Rect, head: f32, status: Color32) -> egui::Shape {
    let mut shapes = Vec::new();
    if let Some(color) = p.style.column_dots {
        shapes.push(dots(column.shrink(2.0), color));
    }
    let whole = Rect::from_min_max(column.min, pos2(column.right(), head));
    let mut fill = |r: Rect, color| shapes.push(egui::Shape::rect_filled(r, 0, color));
    let row = |r: Rect, top: f32, height: f32| {
        Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), height))
    };
    let inside = whole.shrink2(vec2(f32::from(p.style.column_pad), 0.0));
    let (top, bottom) = (whole.top(), whole.bottom());
    match p.style.column {
        ColumnHead::Plain => {}
        ColumnHead::Rules(line) => {
            fill(row(inside, top, 1.0), status);
            fill(row(inside, top + 2.0, 1.0), status);
            fill(row(inside, bottom - 1.0, 1.0), line);
        }
        ColumnHead::Lines(line) => {
            fill(row(inside, top, 2.0), line);
            fill(row(inside, bottom - 2.0, 2.0), line);
        }
        ColumnHead::Bar { fill: band, line } => {
            fill(whole, band);
            fill(row(whole, top, 3.0), status);
            fill(row(whole, bottom - 1.0, 1.0), line);
        }
        ColumnHead::Band { fill: band, line } => {
            fill(whole, band);
            fill(row(whole, top, 1.0), line);
            fill(row(whole, bottom - 1.0, 1.0), line);
        }
    }
    egui::Shape::Vec(shapes)
}

/// Small dots, 16 points apart. One mesh, so a whole column of them costs next to nothing.
fn dots(rect: Rect, color: Color32) -> egui::Shape {
    const STEP: f32 = 16.0;
    let mut mesh = egui::Mesh::default();
    let mut y = rect.top() + STEP / 2.0;
    while y < rect.bottom() {
        let mut x = rect.left() + STEP / 2.0;
        while x < rect.right() {
            let dot = Rect::from_center_size(pos2(x, y), vec2(1.5, 1.5));
            mesh.add_colored_rect(dot, color);
            x += STEP;
        }
        y += STEP;
    }
    egui::Shape::mesh(mesh)
}

/// The left edge of the task panel, drawn in its margin.
pub fn side_edge(painter: &Painter, p: &Palette, panel: Rect) {
    let line = |x: f32, color| {
        let x = panel.left() + x;
        painter.vline(x, panel.y_range(), Stroke::new(1.0, color));
    };
    match p.style.side {
        SideEdge::Line | SideEdge::Round(_) => {}
        SideEdge::Book(fill) => {
            let band = Rect::from_min_size(panel.min, vec2(6.0, panel.height()));
            painter.rect_filled(band, 0, fill);
            line(6.5, p.line);
        }
        SideEdge::Double(color) => {
            line(0.5, color);
            line(3.5, color);
        }
    }
}

/// The corners of the task panel.
pub fn side_corners(p: &Palette) -> CornerRadius {
    match p.style.side {
        SideEdge::Round(r) => CornerRadius {
            nw: r,
            sw: r,
            ne: 0,
            se: 0,
        },
        _ => CornerRadius::ZERO,
    }
}

/// The frame of a note. `mine`: the user wrote it. Draw [`note_edge`] on it.
pub fn note_frame(p: &Palette, mine: bool) -> egui::Frame {
    let frame = egui::Frame::new()
        .fill(p.note.fill[usize::from(mine)])
        .corner_radius(p.corner.note)
        .inner_margin(Margin::symmetric(12, 10));
    match p.style.note {
        Note::Box if p.note.line != Color32::TRANSPARENT => {
            frame.stroke(Stroke::new(1.0, p.note.line))
        }
        Note::Box | Note::Edge => frame,
        Note::Rule => frame.inner_margin(Margin {
            left: 0,
            right: 0,
            top: 10,
            bottom: 4,
        }),
    }
}

/// The coloured edge that says who wrote a note: on the left, or above a note that has no box.
pub fn note_edge(painter: &Painter, p: &Palette, mine: bool, note: Rect) {
    let color = p.note.edge[usize::from(mine)];
    if p.style.note == Note::Rule {
        painter.hline(note.x_range(), note.top() + 1.0, Stroke::new(2.0, color));
        return;
    }
    // It follows the note's round corners.
    let edge = Rect::from_min_size(note.min, vec2(3.0, note.height()));
    painter
        .with_clip_rect(edge.intersect(painter.clip_rect()))
        .rect_filled(note, p.corner.note, color);
}

/// The thick line under a tag, in the themes that have one ([`super::TagLook::under`]).
pub fn tag_line(painter: &Painter, tag: Rect, color: Color32) {
    if color != Color32::TRANSPARENT {
        let line = Rect::from_min_max(
            pos2(tag.left(), tag.bottom() - 6.0),
            pos2(tag.right(), tag.bottom() - 3.0),
        );
        painter.rect_filled(line, 0, color);
    }
}

/// A sharp shadow behind `rect`, in the themes that have one. Draw it before the thing itself.
pub fn hard_shadow(p: &Palette, rect: Rect) -> egui::Shape {
    match p.style.hard_shadow {
        Some(color) => {
            let corner = CornerRadius::ZERO;
            egui::Shape::rect_filled(rect.translate(vec2(3.0, 3.0)), corner, color)
        }
        None => egui::Shape::Noop,
    }
}

/// The sign for settings of the thing beside it: two sliders. (The cog is hubba's Settings.)
pub fn sliders(painter: &Painter, center: egui::Pos2, color: Color32) {
    const KNOB: f32 = 2.2;
    let stroke = Stroke::new(1.5, color);
    for (y, knob) in [(-3.5, 1.5), (3.5, -2.5)] {
        let at = center + vec2(knob, y);
        painter.circle_stroke(at, KNOB, stroke);
        painter.hline(center.x - 7.5..=at.x - KNOB, at.y, stroke);
        painter.hline(at.x + KNOB..=center.x + 7.5, at.y, stroke);
    }
}

/// The trash: a bin in thin lines, like the other signs in the sidebar.
pub fn bin(painter: &Painter, center: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.3, color);
    let at = |x: f32, y: f32| center + vec2(x, y);
    painter.hline(center.x - 6.0..=center.x + 6.0, center.y - 4.0, stroke);
    let handle = [(-2.3, -4.0), (-2.3, -6.3), (2.3, -6.3), (2.3, -4.0)];
    painter.line(handle.map(|(x, y)| at(x, y)).to_vec(), stroke);
    let can = [(-4.6, -4.0), (-4.0, 6.5), (4.0, 6.5), (4.6, -4.0)];
    painter.line(can.map(|(x, y)| at(x, y)).to_vec(), stroke);
    for x in [-1.4, 1.4] {
        painter.vline(center.x + x, center.y - 1.2..=center.y + 3.8, stroke);
    }
}

/// Private: a closed padlock in thin lines, 9 points wide.
pub fn lock(painter: &Painter, center: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.3, color);
    let body = Rect::from_min_max(center + vec2(-4.5, -0.8), center + vec2(4.5, 5.2));
    painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Middle);
    let mut bow = vec![center + vec2(-2.7, -0.8)];
    bow.extend((0..=8).map(|i| {
        let turn = std::f32::consts::PI * (1.0 + i as f32 / 8.0);
        center + vec2(0.0, -3.0) + 2.7 * vec2(turn.cos(), turn.sin())
    }));
    bow.push(center + vec2(2.7, -0.8));
    painter.line(bow, stroke);
}

/// An arrowhead that shows or hides what is under a row: down when it is shown (`open`), to
/// the right when it isn't.
pub fn chevron(painter: &Painter, center: egui::Pos2, open: bool, color: Color32) {
    let ends = [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)];
    let ends = ends.map(|v| center + if open { v } else { vec2(v.y, v.x) });
    painter.line(ends.to_vec(), Stroke::new(1.6, color));
}

/// The colour for the text of a "···" button. Call [`more_dots`] after adding it.
pub fn more_text(p: &Palette, color: Color32) -> Color32 {
    if p.style.coloured {
        Color32::TRANSPARENT
    } else {
        color
    }
}

/// The dots on a "···" button, painted: in some fonts they run together.
pub fn more_dots(painter: &Painter, p: &Palette, button: Rect, color: Color32) {
    if p.style.coloured {
        for x in [-5.0, 0.0, 5.0] {
            painter.circle_filled(button.center() + vec2(x, 0.0), 1.4, color);
        }
    }
}

/// The page's main button ("+ New task").
pub fn main_button(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
    use super::FilledButton as _;
    let shadow = ui.painter().add(egui::Shape::Noop);
    let mut button = egui::Button::new(RichText::new(text).color(p.on_fill).bold(p))
        .filled(p, p.accent)
        .corner_radius(p.corner.main_button);
    if let Some(line) = p.style.hard_shadow {
        button = button.stroke(Stroke::new(2.0, line));
    }
    let r = ui.add(button);
    ui.painter().set(shadow, hard_shadow(p, r.rect));
    r
}

/// Small uppercase grey heading, e.g. "DESCRIPTION".
pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    let mut label = RichText::new(text.to_uppercase())
        .size(p.size.label)
        .bold(p);
    if p.style.label != Label::Plain {
        label = label.extra_letter_spacing(1.2);
    }
    let label = label.color(soft(p.label, p.detail.labels));
    // Not something to mark and copy, so without the text cursor.
    ui.add(egui::Label::new(label).selectable(false));
}

/// The same, for a part of the task panel, where a theme may dress it up.
pub fn section_heading(ui: &mut Ui, p: &Palette, text: &str) {
    if p.style.label == Label::Plain || p.style.label == Label::Spaced {
        section_label(ui, p, text);
        return;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        let seen = p.detail.labels;
        match p.style.label {
            Label::Diamond => diamond_here(ui, 4.0, soft(p.accent, seen)),
            Label::Slashes => {
                let (r, _) = ui.allocate_exact_size(vec2(13.0, 10.0), egui::Sense::hover());
                let stroke = Stroke::new(1.8, soft(p.accent, seen));
                for i in 0..3 {
                    let x = r.left() + 4.5 * i as f32;
                    let ends = [pos2(x, r.bottom()), pos2(x + 4.0, r.top())];
                    ui.painter().line_segment(ends, stroke);
                }
            }
            _ => {}
        }
        if p.style.label == Label::Italic {
            let text = RichText::new(text).size(p.size.group).italic(p);
            ui.label(text.color(p.accent));
        } else {
            section_label(ui, p, text);
        }
        if p.style.label != Label::Slashes {
            let line = ui.available_rect_before_wrap();
            let y = ui.min_rect().center().y;
            let line = line.left() + 4.0..=line.right();
            let stroke = Stroke::new(1.0, soft(p.line, 0.8));
            ui.painter().hline(line, y, stroke);
        }
    });
}

/// A few choices of which one is on, in one row. Returns the one that was clicked. As wide
/// as there is room for, with the same air around every word; `fill` is behind the chosen
/// one.
pub fn switch(ui: &mut Ui, p: &Palette, names: &[&str], on: usize, fill: Color32) -> Option<usize> {
    one_of(ui, p, names, on, (fill, p.on_fill), false)
}

/// Like [`switch`], for what is shown below it: quieter, since nothing is changed by it.
/// The first one is the standard, and the others are greyer.
pub fn tabs(ui: &mut Ui, p: &Palette, names: &[&str], on: usize) -> Option<usize> {
    one_of(ui, p, names, on, (p.nav_on, p.nav_on_text), true)
}

fn one_of(
    ui: &mut Ui,
    p: &Palette,
    names: &[&str],
    on: usize,
    chosen: (Color32, Color32),
    first_is_standard: bool,
) -> Option<usize> {
    const HEIGHT: f32 = 30.0;
    let (pad, gap, apart) = match p.style.statuses {
        Statuses::Row(gap) => (0.0, f32::from(gap), true),
        Statuses::Switch(pad) => (f32::from(pad), f32::from(pad), false),
        Statuses::Buttons => (4.0, 4.0, false),
    };
    let height = HEIGHT + if apart { 4.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height + 2.0 * pad),
        egui::Sense::hover(),
    );
    let line = Stroke::new(1.0, p.outline);
    let inside = egui::StrokeKind::Inside;
    if !apart {
        let outer = p.corner.choices + CornerRadius::same(pad as u8);
        ui.painter().rect(rect, outer, p.field, line, inside);
    }
    let font = p.bold_font(p.size.body);
    let galleys: Vec<_> = names
        .iter()
        .map(|n| {
            ui.painter()
                .layout_no_wrap((*n).to_owned(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let words: f32 = galleys.iter().map(|g| g.size().x).sum();
    let room = rect.width() - 2.0 * pad - gap * (names.len() as f32 - 1.0) - words;
    let air = (room / names.len() as f32).max(0.0);
    let side = p.side_tab(if apart { p.button } else { p.field });
    let mut clicked = None;
    let mut x = rect.left() + pad;
    for (i, galley) in galleys.into_iter().enumerate() {
        let w = galley.size().x + air;
        let part = Rect::from_min_size(pos2(x, rect.top() + pad), vec2(w, height));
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
        let behind = if apart {
            p.button
        } else {
            Color32::TRANSPARENT
        };
        let (behind, text) = match (first_is_standard, i) {
            (true, 1..) if i == on => (side.chosen, side.on_chosen),
            _ if i == on => chosen,
            _ if hot => (p.hover, p.text),
            (true, 0) => (behind, p.text),
            (true, _) => (behind, side.text),
            _ if apart => (behind, soft(p.muted, p.detail.nav.max(0.8))),
            _ => (behind, soft(p.muted, p.detail.nav)),
        };
        let edge = match (i == on, p.style.hard_shadow) {
            (true, Some(line)) => {
                ui.painter().add(hard_shadow(p, part));
                Stroke::new(2.0, line)
            }
            (false, _) if apart => line,
            _ => Stroke::NONE,
        };
        ui.painter()
            .rect(part, p.corner.choices, behind, edge, inside);
        let at = part.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, text);
        if r.clicked() && i != on {
            clicked = Some(i);
        }
    }
    clicked
}
