//! The "New task" field (T-200): what its text means is shown under it before Enter, as
//! the card it will be, with the board's own tags to pick from while a "#…" is written.

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, text::CCursor, text::CCursorRange, Frame, Key, Margin, Modifiers, RichText, Stroke,
    TextEdit,
};
use hubba_core::theme::Palette;

use crate::model::{Board, DEFAULT_BOARD};
use crate::quick::{self, Line, Offer, Offers};
use crate::ui::{card_face, tag_button, CardInfo};
use crate::view::View;
use crate::TasksPlugin;

/// Under the field.
#[derive(Default)]
pub(crate) struct Quick {
    /// The mouse is over it: a press there must not close it, though the field is left.
    pointed: bool,
    /// The suggestion chosen with the arrow keys, and the text it was chosen for.
    chosen: Option<(String, usize)>,
    /// A task was just made with Enter: no hint over it while the next one is written.
    again: bool,
}

const HINT: &str = "Add #tags and !high as you type";

/// The field, and what is under it. `add`: its button was clicked. `start`: put the
/// cursor in it.
pub(crate) fn field(
    plugin: &mut TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    add: bool,
    start: bool,
) {
    let id = egui::Id::unique("hubba-tasks-new-title");
    let open = plugin.view.get().board.clone();
    let mut text = std::mem::take(&mut plugin.ui.new_title);
    let mut quick = std::mem::take(&mut plugin.ui.quick);

    let ctx = ui.ctx().clone();
    let find = |b: &Board, text: &str| {
        let state = TextEdit::load_state(&ctx, id)?;
        let range = state.cursor.char_range().filter(CCursorRange::is_empty)?;
        let chars = range.primary.index.0;
        let at = text
            .char_indices()
            .nth(chars)
            .map_or(text.len(), |(i, _)| i);
        quick::offers(b, open.as_deref(), text, at)
    };
    let focused = ui.memory(|m| m.has_focus(id));
    let mut offers = focused.then(|| find(plugin.board(), &text)).flatten();
    // Asked before the field is drawn, so the keys do nothing else.
    if let Some(o) = &offers {
        if let Some(i) = keys(ui, &mut quick, &text, o) {
            put(ui, id, &mut text, o, &o.list[i]);
            offers = None;
        }
    }

    let edit = ui.add(
        TextEdit::singleline(&mut text)
            .id(id)
            // Tab picks a suggestion.
            .lock_focus(offers.is_some())
            .hint_text(format!(
                "New task in {}…",
                open.as_deref().unwrap_or(DEFAULT_BOARD)
            ))
            .background_color(p.board.new_task)
            .desired_width(260.0)
            .margin(Margin::symmetric(10, 6)),
    );
    let left = edit::left(&edit);
    if left == Some(Left::Esc) {
        text.clear();
        quick.pointed = false;
    }
    let mut line = quick::read(plugin.board(), open.as_deref(), &text);
    if (add || left == Some(Left::Enter)) && !line.title.is_empty() {
        let elsewhere = line.board.clone().filter(|_| line.elsewhere);
        let id = plugin.store.update(|b| quick::create(b, line));
        if add {
            plugin.ui.selected = Some(id);
        } else {
            // The next one can be written right away (T-249).
            edit.request_focus();
            plugin.ui.quick.again = true;
            crate::ui::made(plugin, &ctx, id, elsewhere);
        }
        return;
    }
    // Only tags so far: what is typed stays, for a title to be added.
    if add || start || (left == Some(Left::Enter) && line.has_marks()) {
        edit.request_focus();
    }

    quick.again &= edit.has_focus();
    let hint = !quick.again || !text.trim().is_empty();
    if (edit.has_focus() || quick.pointed) && hint {
        if edit.changed() {
            offers = find(plugin.board(), &text);
        }
        let marked = offers.as_ref().and_then(|o| marked(&quick, &text, o));
        if let Some((o, i)) = offers.as_ref().zip(marked) {
            // As it will be with the marked suggestion.
            let (then, _) = quick::pick(&text, &o.at, &o.list[i]);
            line = quick::read(plugin.board(), open.as_deref(), &then);
        } else if let Some(o) = offers.as_ref().filter(|o| o.at.len() == 1) {
            // Only the "#" or "!" so far: it won't be in the title.
            line = quick::read(plugin.board(), open.as_deref(), &text[..o.at.start]);
        }
        let below = Below {
            line: &line,
            blank: text.trim().is_empty(),
            offers: offers.as_ref(),
            marked,
        };
        let (pointed, picked) = below.show(ui, p, plugin.board(), plugin.view.get(), &edit);
        quick.pointed = pointed;
        if let Some((o, i)) = offers.as_ref().zip(picked) {
            put(ui, id, &mut text, o, &o.list[i]);
            edit.request_focus();
        }
    }
    plugin.ui.new_title = text;
    plugin.ui.quick = quick;
}

/// The suggestion Enter picks now.
fn marked(quick: &Quick, text: &str, o: &Offers) -> Option<usize> {
    match &quick.chosen {
        Some((t, i)) if t == text && *i < o.list.len() => Some(*i),
        _ => o.first_marked.then_some(0),
    }
}

/// Arrow keys choose a suggestion, Enter and Tab pick it. Returns the picked one.
fn keys(ui: &egui::Ui, quick: &mut Quick, text: &str, o: &Offers) -> Option<usize> {
    // Typed so fast that the text isn't up to date yet: then the keys mean the text.
    if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_)))) {
        return None;
    }
    let pressed = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    let now = marked(quick, text, o);
    let last = o.list.len() - 1;
    let to = if pressed(Key::ArrowDown) {
        Some(now.map_or(0, |i| if i == last { 0 } else { i + 1 }))
    } else if pressed(Key::ArrowUp) {
        Some(now.map_or(last, |i| i.checked_sub(1).unwrap_or(last)))
    } else {
        None
    };
    if let Some(i) = to {
        quick.chosen = Some((text.to_owned(), i));
    }
    let now = to.or(now);
    if pressed(Key::Tab) {
        return Some(now.unwrap_or(0));
    }
    now.filter(|_| pressed(Key::Enter))
}

/// Write the picked suggestion in the field, with the cursor after it.
fn put(ui: &egui::Ui, id: egui::Id, text: &mut String, o: &Offers, offer: &Offer) {
    let (new, at) = quick::pick(text, &o.at, offer);
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let cursor = CCursor::new(new[..at].chars().count());
    state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
    state.store(ui.ctx(), id);
    *text = new;
}

/// What is shown under the field.
struct Below<'a> {
    line: &'a Line,
    blank: bool,
    offers: Option<&'a Offers>,
    marked: Option<usize>,
}

impl Below<'_> {
    /// Returns whether the mouse is over it, and the suggestion that was clicked.
    fn show(
        &self,
        ui: &egui::Ui,
        p: &Palette,
        board: &Board,
        view: &View,
        field: &egui::Response,
    ) -> (bool, Option<usize>) {
        let marks = self.line.has_marks();
        // Just a title: nothing to explain.
        if !self.blank && !marks && self.offers.is_none() {
            return (false, None);
        }
        let mut picked = None;
        let area = egui::Area::new(egui::Id::unique("tasks-new-task-below"))
            .order(egui::Order::Foreground)
            .fixed_pos(field.rect.left_bottom() + egui::vec2(0.0, 6.0))
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style())
                    .corner_radius(p.corner.dialog)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((field.rect.width() - 20.0).max(240.0));
                        ui.spacing_mut().item_spacing.y = 8.0;
                        if self.blank {
                            note(ui, p, HINT);
                            return;
                        }
                        if marks {
                            self.preview(ui, p, board, view);
                        }
                        picked = self.suggestions(ui, p);
                    });
            });
        (area.response.contains_pointer(), picked)
    }

    /// The card it will be.
    fn preview(&self, ui: &mut egui::Ui, p: &Palette, board: &Board, view: &View) {
        let l = self.line;
        let mut probe = Board::default();
        let t = probe.create(if l.title.is_empty() {
            "New task"
        } else {
            &l.title
        });
        t.tags.clone_from(&l.tags);
        t.priority = l.priority.unwrap_or(t.priority);
        if let Some(prefix) = l.board.as_deref().and_then(|n| board.prefix_of(n)) {
            t.key = format!("{prefix}-{}", board.next_number(prefix));
        }
        let c = CardInfo {
            selected: false,
            conflict: false,
            old: true,
            mark: None,
            glow: 0.0,
            struck: 1.0,
        };
        card_face(ui, p, &p.board, board, view, t, c, false, 1.0);
        if let Some(name) = l.board.as_ref().filter(|_| l.elsewhere) {
            note(ui, p, &format!("Goes on the board {name}"));
        }
        match l.new_tags.as_slice() {
            [] => {}
            [one] => note(ui, p, &format!("“{one}” is a new tag")),
            many => note(ui, p, &format!("New tags: {}", many.join(", "))),
        }
    }

    fn suggestions(&self, ui: &mut egui::Ui, p: &Palette) -> Option<usize> {
        let o = self.offers?;
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (i, offer) in o.list.iter().enumerate() {
                let r = match offer {
                    Offer::Tag(t) => tag_button(ui, p, &t.name, t.color),
                    Offer::Priority(pr) => ui
                        .add(
                            egui::Button::new(RichText::new(pr.label()).size(p.size.small))
                                .corner_radius(p.corner.pill),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand),
                };
                if self.marked == Some(i) {
                    ui.painter().rect_stroke(
                        r.rect,
                        p.corner.tag(r.rect.height()),
                        Stroke::new(1.5, p.accent),
                        egui::StrokeKind::Outside,
                    );
                }
                if r.clicked() {
                    picked = Some(i);
                }
            }
        });
        note(
            ui,
            p,
            if self.marked.is_some() {
                "Enter picks the marked one"
            } else {
                "Click one, or keep writing"
            },
        );
        picked
    }
}

fn note(ui: &mut egui::Ui, p: &Palette, text: &str) {
    let text = RichText::new(text).size(p.size.small).color(p.muted);
    ui.add(egui::Label::new(text).wrap());
}

#[cfg(test)]
pub(crate) mod tests {
    use hubba_core::egui::{pos2, vec2, Context, Event, PointerButton, RawInput, Rect};
    use hubba_core::{Plugin, PluginContext};

    use super::*;
    use crate::model::Priority;

    /// The page in a window of 1300 × 900 that nobody sees, with a board of two tasks.
    pub(crate) struct Window {
        dir: std::path::PathBuf,
        pub ctx: Context,
        pub plugin: TasksPlugin,
    }

    impl Window {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("hubba-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut plugin = TasksPlugin::new(&PluginContext::new(&dir));
            plugin.store.update(|b| {
                b.create_board_with("Web", &["bug".to_owned()], false, None)
                    .unwrap();
                for _ in 0..2 {
                    let id = b.create("x").id;
                    b.get_mut(id).unwrap().tags = vec!["Web".into()];
                    b.give_key(id);
                }
            });
            plugin.view.update(|v| v.board = Some("Web".into()));
            let ctx = Context::default();
            edit::install(&ctx);
            Self { dir, ctx, plugin }
        }

        pub fn frame(&mut self, events: Vec<Event>) -> Vec<egui::OutputCommand> {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1300.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut full = self.ctx.run_ui(input, |ui| {
                self.plugin.ui(ui);
                edit::end_frame(ui.ctx());
            });
            full.textures_delta.clear();
            full.platform_output.commands
        }

        pub fn key(&mut self, key: Key) {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![event(true)]);
            self.frame(vec![event(false)]);
        }

        pub fn click(&mut self, pos: egui::Pos2) -> Vec<egui::OutputCommand> {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            let mut out = self.frame(vec![button(true)]);
            out.extend(self.frame(vec![button(false)]));
            out
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see hubba-core's edit.rs
    fn enter_picks_a_suggestion_first_and_makes_the_task_next() {
        let mut w = Window::new("quick-add");
        crate::ui::start_new_task(&w.ctx);
        w.frame(vec![]);
        w.frame(vec![Event::Text("Slow photos !high #bu".into())]);
        w.frame(vec![]);
        w.key(Key::Enter);
        assert_eq!(w.plugin.ui.new_title, "Slow photos !high #bug ");
        assert_eq!(w.plugin.board().tasks.len(), 2, "not made yet");
        w.key(Key::Enter);
        let t = w.plugin.board().tasks.last().unwrap();
        assert_eq!(t.title, "Slow photos");
        assert_eq!(t.tags, ["Web", "bug"]);
        assert_eq!(t.priority, Priority::High);
        assert_eq!(w.plugin.ui.new_title, "");
        assert_eq!(w.plugin.ui.selected, None, "it isn't in the way");
    }

    /// T-249: Enter saves and the next one can be written; only the button opens it.
    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see hubba-core's edit.rs
    fn several_tasks_can_be_written_in_a_row() {
        let mut w = Window::new("quick-row");
        crate::ui::start_new_task(&w.ctx);
        w.frame(vec![]);
        for title in ["Call Eva", "Book a room"] {
            w.frame(vec![Event::Text(title.into())]);
            w.key(Key::Enter);
        }
        let titles: Vec<_> = (w.plugin.board().tasks.iter().skip(2))
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(titles, ["Call Eva", "Book a room"]);
        assert_eq!(w.plugin.ui.selected, None);
        // Nothing written: Enter makes nothing.
        w.key(Key::Enter);
        assert_eq!(w.plugin.board().tasks.len(), 4);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see hubba-core's edit.rs
    fn a_click_on_a_link_follows_it_until_the_text_is_edited() {
        let mut w = Window::new("links");
        let key = w.plugin.board().get(2).unwrap().key();
        w.plugin.store.update(|b| {
            b.get_mut(1).unwrap().description = format!("{key}\nhttps://a.se/x");
        });
        w.plugin.ui.selected = Some(1);
        w.frame(vec![]);
        w.frame(vec![]);
        // Where the description is, from what it drew.
        let field = w.ctx.viewport(|v| {
            let all = v.prev_pass.widgets.layers().flat_map(|(_, r)| r.iter());
            let mut links: Vec<Rect> = all
                .filter(|r| r.sense == egui::Sense::click_and_drag())
                // Not the fields, which are as wide as the panel.
                .filter(|r| r.rect.width() < 200.0)
                .filter(|r| r.rect.height() < 24.0 && r.rect.left() > 800.0)
                .map(|r| r.rect)
                .collect();
            links.sort_by(|a, b| b.top().total_cmp(&a.top()));
            links
        });
        assert!(field.len() >= 2, "{field:?}");
        let opened = w.click(field[0].center());
        assert!(
            matches!(&opened[..], [egui::OutputCommand::OpenUrl(o)] if o.url == "https://a.se/x"),
            "{opened:?}"
        );
        // To the right of the texts: edit it. Then a click only moves the cursor.
        w.click(pos2(field[0].right() + 60.0, field[0].center().y));
        assert!(w.click(field[0].center()).is_empty());
        w.click(field[1].center());
        assert_eq!(w.plugin.ui.selected, Some(1));
        w.key(Key::Escape);
        w.click(field[1].center());
        assert_eq!(w.plugin.ui.selected, Some(2));
    }
}
