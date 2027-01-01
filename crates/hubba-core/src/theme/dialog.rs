//! The box for a question or a small window on top of the page, the same everywhere.

use egui::{
    Align, Context, Frame, InnerResponse, Layout, Margin, ModalResponse, ScrollArea, Stroke, Ui,
};

/// Between the box and what is in it.
const MARGIN: i8 = 20;
/// Between the box and the edge of hubba's window, at least.
const AROUND: f32 = 16.0;

/// A question or a small window on top of the page. It is never bigger than hubba's
/// window: in a small one it gets narrower, and what doesn't fit in height scrolls.
#[must_use = "it isn't on screen until you call `show`"]
pub struct Dialog {
    id: egui::Id,
    width: f32,
    danger: bool,
}

impl Dialog {
    /// `width` is that of what's in it, when there is room.
    pub fn new(id: impl std::hash::Hash + std::fmt::Debug, width: f32) -> Self {
        Self {
            id: egui::Id::unique(id),
            width,
            danger: false,
        }
    }

    /// The most that fits in a box in hubba's window. What is taller than this scrolls as a
    /// whole; a box that keeps its buttons in sight lets a part of itself scroll instead.
    pub fn room(ctx: &Context) -> egui::Vec2 {
        ctx.content_rect().size() - egui::Vec2::splat(2.0 * (AROUND + f32::from(MARGIN)))
    }

    /// With a red edge: for what takes a lot away.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Lay things out by `ui.available_width()`, which may be less than what was asked for.
    /// The box is as tall as what's in it, so don't fill the height; the row of buttons at
    /// the bottom is [`answers`].
    pub fn show<T>(self, ctx: &Context, content: impl FnOnce(&mut Ui) -> T) -> ModalResponse<T> {
        let p = super::palette(ctx);
        let room = Self::room(ctx);
        let line = if self.danger {
            Stroke::new(1.5, p.danger.gamma_multiply(0.6))
        } else {
            Stroke::new(1.0, p.line)
        };
        // The scroll bar goes in the margin, not on top of what's in the box.
        let right = MARGIN / 2;
        let margin = Margin {
            right,
            ..Margin::same(MARGIN)
        };
        let frame = Frame::new()
            .fill(p.panel)
            .stroke(line)
            .corner_radius(p.corner.dialog)
            .inner_margin(margin);
        egui::Modal::new(self.id).frame(frame).show(ctx, |ui| {
            ScrollArea::vertical()
                .max_height(room.y)
                // Else it only gets the height the box had before, also when more comes in.
                .min_scrolled_height(room.y)
                .show(ui, |ui| {
                    let inside = Margin {
                        right: MARGIN - right,
                        ..Margin::ZERO
                    };
                    let inner = Frame::new()
                        .inner_margin(inside)
                        .show(ui, |ui| {
                            ui.set_width(self.width.min(room.x));
                            ui.visuals_mut().extreme_bg_color = p.field_on_panel();
                            content(ui)
                        })
                        .inner;
                    crate::focus::follow(ui);
                    inner
                })
                .inner
        })
    }
}

/// The row of buttons at the bottom of a [`Dialog`], from the right: first the one that
/// does it, then "Cancel".
pub fn answers<T>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> T) -> InnerResponse<T> {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add)
}
