//! One way to edit text everywhere (T-172): what is typed is saved when the field is
//! left, by Enter or by a click somewhere else; Esc puts back what was there. No Save
//! buttons.
//!
//! - A field with a name or another short value: match on [`left`] and save on
//!   [`Left::Enter`] and [`Left::Away`], put the old value back on [`Left::Esc`]. A name
//!   can't be empty: treat an empty one like Esc.
//! - Something Esc closes (a side panel, a page on top of another): ask [`esc_closes`],
//!   before drawing it.

use egui::{Context, Id, Key, Popup, Response};

/// How the person left a text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Save, and keep the field open if that fails.
    Enter,
    /// A click somewhere else, or Tab: save.
    Away,
    /// Put the old value back.
    Esc,
}

/// Was this text field left just now, and how? A field may say so two frames in a row
/// (the second time always [`Left::Away`]), so saving the same value twice must be fine.
pub fn left(field: &Response) -> Option<Left> {
    if !field.lost_focus() {
        return None;
    }
    let (enter, esc) = field
        .ctx
        .input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    Some(match (enter, esc) {
        (_, true) => Left::Esc,
        (true, _) => Left::Enter,
        _ => Left::Away,
    })
}

/// Was Esc pressed for the page itself? Not when it left a text field, closed a menu or
/// belongs to a window on top. Ask before drawing: menus and windows close while drawn.
pub fn esc_closes(ctx: &Context) -> bool {
    ctx.input(|i| i.key_pressed(Key::Escape))
        && !typing(ctx)
        && !Popup::is_any_open(ctx)
        && ctx.memory(|m| m.top_modal_layer().is_none())
}

/// Is a text field being edited, or left with Esc in this very frame? Until this is
/// false, don't replace what is in it.
pub fn typing(ctx: &Context) -> bool {
    ctx.text_edit_focused() || ctx.data(|d| d.get_temp::<bool>(typing_id()).unwrap_or(false))
}

/// Leave the text field that is being edited, as a click elsewhere does, so that it saves.
/// Returns `true` once none is; until then ask again in the next frame. For what goes to
/// another page by itself. Ask before drawing.
pub fn leave(ctx: &Context) -> bool {
    if !ctx.text_edit_focused() {
        return true;
    }
    // A button pressed on the field would give it the focus again.
    if !ctx.input(|i| i.pointer.any_down()) {
        ctx.memory_mut(|m| {
            if let Some(field) = m.focused() {
                m.surrender_focus(field);
            }
        });
    }
    ctx.request_repaint();
    false
}

fn typing_id() -> Id {
    Id::unique("hubba-was-typing")
}

/// The app calls this last in every frame: egui drops a field's focus on Esc before
/// anything is drawn, so [`esc_closes`] needs to know what was focused before.
pub fn end_frame(ctx: &Context) {
    let typing = ctx.text_edit_focused();
    ctx.data_mut(|d| d.insert_temp(typing_id(), typing));
    crate::focus::end_frame(ctx);
}

/// The app calls this once: a press outside a field leaves it. (egui waits for the
/// release, and then a click that opens another page takes the field away unsaved.)
pub fn install(ctx: &Context) {
    ctx.options_mut(|o| {
        o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Presses;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Event, Modifiers, PointerButton, RawInput, Rect, TextEdit};

    /// One frame of a page with a text field at the top. Returns how it was left and
    /// whether Esc closes the page.
    ///
    /// Not for Miri: egui's text drawing (`vello_cpu`) reads a byte buffer as `u32`s and
    /// panics if it isn't aligned for that. Real allocators always align it; Miri
    /// deliberately doesn't. Any test that draws text has to be skipped there.
    fn frame(ctx: &Context, text: &mut String, events: Vec<Event>) -> (Option<Left>, bool) {
        let mut out = (None, false);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| {
            out.1 = esc_closes(ui.ctx());
            let r = ui.add(TextEdit::singleline(text).id(Id::unique("field")));
            out.0 = left(&r);
            end_frame(ui.ctx());
        });
        full.textures_delta.clear();
        out
    }

    fn key(key: Key) -> Vec<Event> {
        vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    }

    fn typing() -> (Context, String) {
        let ctx = Context::default();
        install(&ctx);
        let mut text = String::new();
        frame(&ctx, &mut text, vec![]);
        ctx.memory_mut(|m| m.request_focus(Id::unique("field")));
        frame(&ctx, &mut text, vec![]);
        frame(&ctx, &mut text, vec![Event::Text("hej".into())]);
        assert_eq!(text, "hej");
        (ctx, text)
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see `frame`
    fn enter_and_a_press_outside_save_and_esc_does_not() {
        let (ctx, mut t) = typing();
        assert_eq!(frame(&ctx, &mut t, key(Key::Enter)).0, Some(Left::Enter));

        let (ctx, mut t) = typing();
        let pos = pos2(200.0, 250.0);
        let press = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let r = frame(&ctx, &mut t, vec![Event::PointerMoved(pos), press]).0;
        assert_eq!(r, Some(Left::Away), "on the press, not the release");

        let (ctx, mut t) = typing();
        assert_eq!(frame(&ctx, &mut t, key(Key::Escape)).0, Some(Left::Esc));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see `frame`
    fn esc_leaves_the_field_first_and_closes_the_page_next() {
        let (ctx, mut t) = typing();
        assert!(!frame(&ctx, &mut t, key(Key::Escape)).1);
        assert!(!frame(&ctx, &mut t, vec![]).1);
        assert!(frame(&ctx, &mut t, key(Key::Escape)).1);
    }
}
