//! Moving through hubba with Tab: a ring around what has the focus, and lists that scroll
//! to it.
//!
//! Buttons and fields show by themselves that they have the focus, but much of hubba
//! (cards, rows, switches, icons) is painted by hand. So the app draws a [`ring`] around
//! whatever has it, and a plugin has nothing to do except call [`follow`] in what scrolls.
//! Both only while the keyboard is used: a click moves the focus too, and then a ring
//! would only be in the way.

use egui::{Context, Id, Key, LayerId, Order, Popup, Stroke, StrokeKind, Ui};

use crate::theme::Palette;

fn by_keyboard() -> Id {
    Id::unique("hubba-focus-by-keyboard")
}

fn is_by_keyboard(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(by_keyboard())) == Some(true)
}

fn last_frame() -> Id {
    Id::unique("hubba-focus-last-frame")
}

/// Part of [`crate::edit::end_frame`]: remembers what had the focus.
pub(crate) fn end_frame(ctx: &Context) {
    let now = ctx.memory(egui::Memory::focused);
    ctx.data_mut(|d| d.insert_temp(last_frame(), now));
}

/// Was Tab pressed while nothing had the focus, or still only `opener`, what the person
/// used to open something? Then what they opened may take it: call `request_focus` on its
/// field once that is drawn. Otherwise egui starts at the window's first button.
pub fn tab_starts(ctx: &Context, opener: Option<Id>) -> bool {
    // By now egui has given the focus to something else, so what had it is remembered.
    let had: Option<Id> = ctx.data(|d| d.get_temp(last_frame())).flatten();
    ctx.input(|i| i.key_pressed(Key::Tab) && i.modifiers.is_none())
        && (had.is_none() || had == opener)
        && !Popup::is_any_open(ctx)
        && ctx.memory(|m| m.top_modal_layer().is_none())
}

/// The app calls it once per frame, after everything else is drawn.
pub fn ring(ctx: &Context, p: &Palette) {
    let (clicked, tab) = ctx.input(|i| (i.pointer.any_pressed(), i.key_pressed(Key::Tab)));
    if clicked || tab {
        ctx.data_mut(|d| d.insert_temp(by_keyboard(), !clicked));
        if tab {
            // [`follow`] was called before this was known.
            ctx.request_repaint();
        }
    }
    if !is_by_keyboard(ctx) || ctx.text_edit_focused() {
        return;
    }
    let Some(r) = (ctx.memory(egui::Memory::focused)).and_then(|id| ctx.read_response(id)) else {
        return;
    };
    // The part that is in view.
    let rect = r.interact_rect;
    if rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let layer = LayerId::new(Order::Tooltip, Id::unique("hubba-focus-ring"));
    ctx.layer_painter(layer).rect_stroke(
        rect.expand(1.0),
        p.corner.button,
        Stroke::new(2.0, p.accent),
        StrokeKind::Outside,
    );
}

/// Scroll to what Tab moved the focus to. Call it last in a `ScrollArea`, with its `ui`.
pub fn follow(ui: &Ui) {
    let ctx = ui.ctx();
    if !is_by_keyboard(ctx) {
        return;
    }
    let now = ctx.memory(egui::Memory::focused);
    let seen = Id::unique(("hubba-focus-seen", ui.scope_id()));
    let before: Option<Id> = ctx.data(|d| d.get_temp(seen)).flatten();
    if now == before {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(seen, now));
    let Some(r) = now.and_then(|id| ctx.read_response(id)) else {
        return;
    };
    let mine = r.layer_id == ui.layer_id() && ui.min_rect().contains(r.rect.center());
    if mine && !ui.clip_rect().contains_rect(r.rect) {
        // With a bit of what comes next: lists may draw only what is in view.
        ui.scroll_to_rect(r.rect.expand(24.0), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, ScrollArea, Sense};

    /// One frame with a list of boxes, of which only the first fits. Returns how far it
    /// is scrolled.
    fn frame(ctx: &Context, events: Vec<Event>) -> f32 {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut offset = 0.0;
        let mut out = ctx.run_ui(input, |ui| {
            let list = ScrollArea::vertical()
                .max_height(50.0)
                .animated(false)
                .show(ui, |ui| {
                    for _ in 0..5 {
                        let _ = ui.allocate_response(egui::vec2(40.0, 40.0), Sense::click());
                    }
                    follow(ui);
                });
            offset = list.state.clamped_offset().y;
            ring(ui.ctx(), &Palette::dark(egui::Color32::BLUE));
        });
        out.textures_delta.clear();
        offset
    }

    #[test]
    fn tab_brings_a_ring_and_scrolls_and_a_click_takes_it_away() {
        let ctx = Context::default();
        let tab = || {
            vec![Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        frame(&ctx, vec![]);
        assert!(!is_by_keyboard(&ctx));
        for _ in 0..3 {
            frame(&ctx, tab());
            frame(&ctx, vec![]);
        }
        assert!(is_by_keyboard(&ctx));
        assert!(frame(&ctx, vec![]) > 40.0, "the third box is in view");
        let click = Event::PointerButton {
            pos: egui::pos2(20.0, 20.0),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, vec![click]);
        assert!(!is_by_keyboard(&ctx));
    }
}
