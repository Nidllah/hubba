//! How wide the sidebar is (T-188). The person drags its edge, and far enough in only the
//! icons are left. A narrow window does the same by itself, so the page keeps its room.

use eframe::egui::{self, CornerRadius, CursorIcon, Rect, Sense};
use hubba_core::theme::Palette;

/// With names. The widest is also how wide a theme's picture is, which would end there.
pub const WIDEST: f32 = 232.0;
/// The narrowest where the themes' names and "Settings" fit.
pub const NARROWEST: f32 = 176.0;
/// With icons only.
pub const ICONS: f32 = 64.0;
/// Dragged narrower than this, only the icons are left.
const SNAP: f32 = f32::midpoint(NARROWEST, ICONS);
/// The page's room that the sidebar's names never take.
///
/// T-62: this must stay above the width where the task board drops to one column. If it
/// didn't, the board would show one column, then three again once the sidebar shrank, then
/// one again: it jumped back and forth while resizing the window. Now the sidebar shrinks
/// first and the board goes to one column later.
const PAGE: f32 = 868.0;
// Checked when building, so changing either width can't bring the jumping back.
const _: () = assert!(PAGE >= hubba_tasks::ONE_COLUMN_BELOW);

/// What the person chose: a width, and icons only or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub width: f32,
    pub icons: bool,
}

impl Choice {
    /// The width to draw in a window this wide. [`ICONS`]: without names.
    pub fn width_in(self, window: f32) -> f32 {
        if self.icons || !names_fit(window) {
            ICONS
        } else {
            self.width.clamp(NARROWEST, WIDEST).min(window - PAGE)
        }
    }

    /// The edge was dragged to `x`.
    fn dragged_to(self, x: f32) -> Self {
        if x < SNAP {
            Self {
                icons: true,
                ..self
            }
        } else {
            Self {
                width: x.clamp(NARROWEST, WIDEST).round(),
                icons: false,
            }
        }
    }
}

/// There is room for the names, if the person wants them.
fn names_fit(window: f32) -> bool {
    window - PAGE >= NARROWEST
}

/// The rows between the logo and what is at the sidebar's bottom (Settings, the version).
/// They scroll when a low window has no room for them all.
#[derive(Default)]
pub struct Rows {
    /// How high the bottom was in the last frame.
    foot: f32,
    /// They didn't all fit in the last frame.
    scrolls: bool,
}

impl Rows {
    /// Draw them. Returns where they end.
    pub fn show(&mut self, ui: &mut egui::Ui, rows: impl FnOnce(&mut egui::Ui)) -> f32 {
        let gap = ui.spacing().item_spacing.y;
        let room = (ui.available_height() - self.foot - gap).max(80.0);
        let around = ui.clip_rect();
        let list = egui::ScrollArea::vertical()
            .id_salt("hubba-sidebar-rows")
            .max_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Nothing to cut off: a row's shadow may go outside, as it does elsewhere.
                if !self.scrolls {
                    ui.set_clip_rect(around);
                }
                rows(ui);
                hubba_core::focus::follow(ui);
            });
        let scrolls = list.content_size.y > room + 0.5;
        if scrolls != self.scrolls {
            self.scrolls = scrolls;
            ui.ctx().request_repaint();
        }
        ui.cursor().top()
    }

    /// Where the bottom was drawn.
    pub fn foot(&mut self, ctx: &egui::Context, rect: Rect) {
        if (self.foot - rect.height()).abs() > 0.5 {
            self.foot = rect.height();
            ctx.request_repaint();
        }
    }
}

/// What the person did with the edge.
pub enum Edge {
    Still,
    /// Being dragged: draw this, but don't save it yet.
    Moving(Choice),
    /// Let go, or double-clicked.
    Done(Choice),
}

/// The sidebar's right edge: drag it, or double-click for icons only and back.
/// `moving`: what the last frame's [`Edge::Moving`] said.
pub fn edge(
    ui: &egui::Ui,
    p: &Palette,
    sidebar: Rect,
    saved: Choice,
    moving: Option<Choice>,
) -> Edge {
    if !names_fit(ui.ctx().content_rect().width()) {
        return Edge::Still;
    }
    let x = sidebar.right();
    let r = ui
        .interact(
            Rect::from_x_y_ranges(x - 4.0..=x + 4.0, sidebar.y_range()),
            egui::Id::unique("hubba-sidebar-edge"),
            Sense::click_and_drag(),
        )
        .on_hover_text(if saved.icons {
            "Drag to resize · double-click: show the names"
        } else {
            "Drag to resize · double-click: only icons"
        });
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        let line = Rect::from_x_y_ranges(x - 1.5..=x + 1.5, sidebar.y_range());
        ui.painter()
            .rect_filled(line, CornerRadius::same(1), p.accent);
    }
    if r.double_clicked() {
        Edge::Done(Choice {
            icons: !saved.icons,
            ..saved
        })
    } else if let (true, Some(to)) = (r.drag_stopped(), moving) {
        Edge::Done(to)
    } else if let (true, Some(pos)) = (r.dragged(), r.interact_pointer_pos()) {
        Edge::Moving(saved.dragged_to(pos.x))
    } else {
        Edge::Still
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Choice = Choice {
        width: WIDEST,
        icons: false,
    };

    #[test]
    fn dragging_far_in_leaves_the_icons() {
        assert_eq!(WIDE.dragged_to(200.4).width, 200.0);
        assert_eq!(WIDE.dragged_to(900.0), WIDE);
        assert_eq!(WIDE.dragged_to(130.0).width, NARROWEST);
        let icons = Choice {
            width: 200.0,
            icons: false,
        }
        .dragged_to(80.0);
        assert!(icons.icons);
        assert_eq!(icons.width, 200.0, "for when it is double-clicked");
        assert_eq!(icons.width_in(2000.0), ICONS);
        assert!(!icons.dragged_to(150.0).icons, "and out again");
    }

    #[test]
    fn a_narrower_window_never_gives_the_page_less_than_it_needs() {
        assert_eq!(WIDE.width_in(1280.0), WIDEST);
        assert_eq!(WIDE.width_in(1060.0), 192.0);
        assert_eq!(WIDE.width_in(1043.0), ICONS);
        assert_eq!(WIDE.width_in(640.0), ICONS);
        for w in 932..2000u16 {
            let w = f32::from(w);
            assert!(w - WIDE.width_in(w) >= PAGE, "{w}");
        }
        let odd = Choice {
            width: 9000.0,
            icons: false,
        };
        assert_eq!(odd.width_in(2000.0), WIDEST, "a settings file by hand");
    }
}
