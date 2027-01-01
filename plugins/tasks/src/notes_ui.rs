//! The notes in the open task (T-232): the person's log and the AI notes, as two tabs, and
//! the "?" that says what each is for.

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, Align, Color32, CursorIcon, Frame, Key, Layout, Margin, RichText, Sense, Stroke, TextEdit,
};
use hubba_core::theme::{self, Author, Palette, ThemedText as _};
use hubba_core::JsonStore;

use crate::ai_notes::{clean_text, AiNote, MAX_TEXT};
use crate::find::{self, Place};
use crate::links;
use crate::model::{Board, Note, Task, AI_NOTES_HELP, NOTES_HELP};
use crate::steps_ui::{small_icon, ICON};
use crate::view::View;
use hubba_core::time::relative;

/// What is shown of the open task's notes.
#[derive(Default)]
pub(crate) struct Shown {
    /// The AI notes, not the person's log.
    pub ai: bool,
    /// The AI note whose text is being changed, and that text.
    change: Option<(String, String)>,
}

/// What the person did to the AI notes.
pub(crate) enum Did {
    Change(String, String),
    Remove(String),
}

impl Did {
    /// Returns the AI note that was removed, to offer "Undo".
    pub fn apply(self, t: &mut Task) -> Option<String> {
        match self {
            Self::Change(id, text) => {
                if let Ok(text) = clean_text(&text) {
                    t.change_ai_note(&id, &text, "me");
                }
                None
            }
            Self::Remove(id) => t.remove_ai_note(&id, true).then_some(id),
        }
    }
}

/// Name of the notes' help in [`View::help_seen`].
const HELP_NOTES: &str = "notes";

/// "Notes (3) | AI notes (4)" and the "?" that says what they are for.
pub(crate) fn tabs(
    ui: &mut egui::Ui,
    p: &Palette,
    task: &Task,
    ai: &mut bool,
    open: &mut Option<&'static str>,
    view: &mut JsonStore<View>,
) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            help(
                ui,
                p,
                (HELP_NOTES, "What the two are for", "Two kinds of notes"),
                &[("Notes", NOTES_HELP), ("AI notes", AI_NOTES_HELP)],
                open,
                view,
            );
            let count = |name: &str, n: usize| match n {
                0 => name.to_owned(),
                n => format!("{name} ({n})"),
            };
            let names = [
                count("Notes", task.notes.len()),
                count("AI notes", task.ai_notes().count()),
            ];
            let names = names.each_ref().map(String::as_str);
            if let Some(i) = theme::tabs(ui, p, &names, usize::from(*ai)) {
                *ai = i == 1;
            }
        });
    });
    ui.add_space(6.0);
}

/// One note in the person's log. Returns the task whose key was clicked.
pub(crate) fn note(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    index: usize,
    n: &Note,
    found: &find::Shown<'_>,
) -> Option<u64> {
    let mine = n.author == "me";
    framed(ui, p, mine, |ui| {
        author(ui, p, &n.author, n.at);
        let id = egui::Id::unique(("task-note-links", task.id, index));
        let text = task.note_text(n);
        words(ui, p, board, task, id, text, (Place::Note(index), found))
    })
}

fn framed<R>(
    ui: &mut egui::Ui,
    p: &Palette,
    mine: bool,
    inside: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let shown = theme::note_frame(p, mine).show(ui, |ui| {
        ui.set_width(ui.available_width());
        inside(ui)
    });
    theme::note_edge(ui.painter(), p, mine, shown.response.rect);
    ui.add_space(4.0);
    shown.inner
}

/// "Claude · 2 h ago", as the theme writes it.
fn author(ui: &mut egui::Ui, p: &Palette, name: &str, at: i64) {
    let mine = name == "me";
    let who = if mine { "You" } else { name };
    let small = |t: String| RichText::new(t).size(p.size.small);
    let when = relative(at);
    let name = small(who.to_owned()).color(p.note.name[usize::from(mine)]);
    let name = match p.style.author {
        Author::Plain => {
            ui.label(small(format!("{who} · {when}")).color(p.muted));
            return;
        }
        Author::Bold => name.bold(p),
        Author::Italic => name.size(p.size.pane).italic(p),
        Author::Marked(color) => name.bold(p).background_color(color),
    };
    let when = small(format!(" · {when}")).color(p.muted);
    ui.label(theme::texts(ui, [name, when]));
}

/// A text with links that can be clicked. Returns the task whose key was clicked.
fn words(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    id: egui::Id,
    text: &str,
    (place, found): (Place<'_>, &find::Shown<'_>),
) -> Option<u64> {
    let links = links::in_task(board, task.id, text);
    if links.is_empty() && !found.is_at(place) {
        ui.add(egui::Label::new(text).wrap());
        return None;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let job = links::job(text, &links, &font, ui.visuals().text_color(), p);
    let (at, galley, label) = egui::Label::new(job).wrap().layout_in_ui(ui);
    // As a label does it, so the text can still be selected.
    egui::text_selection::LabelSelectionState::label_text_selection(
        ui,
        &label,
        at,
        galley.clone(),
        ui.visuals().text_color(),
        Stroke::NONE,
    );
    found.mark(ui, p, place, text, (&galley, at));
    links::follow(ui, p, board, id, text, &links, (&*galley, at), false)
}

/// The AI notes. Returns what was done, and the task whose key was clicked.
pub(crate) fn ai_notes(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    shown: &mut Shown,
    found: &find::Shown<'_>,
) -> (Option<Did>, Option<u64>) {
    let (mut did, mut follow) = (None, None);
    for n in task.ai_notes() {
        let (d, link) = ai_note(ui, p, board, task, n, shown, found);
        did = d.or(did);
        follow = follow.or(link);
    }
    if task.ai_notes().next().is_none() {
        let text = format!("Nothing here yet. {AI_NOTES_HELP}");
        ui.add(egui::Label::new(RichText::new(text).size(p.size.note).color(p.muted)).wrap());
    }
    (did, follow)
}

/// One AI note. Under the mouse it shows ✎ and ✕, like a step.
fn ai_note(
    ui: &mut egui::Ui,
    p: &Palette,
    board: &Board,
    task: &Task,
    n: &AiNote,
    shown: &mut Shown,
    found: &find::Shown<'_>,
) -> (Option<Did>, Option<u64>) {
    let id = egui::Id::unique(("ai-note", task.id, &n.id));
    // Where it was a frame ago: its height is only known once it is drawn.
    let was = ui.data(|d| d.get_temp::<egui::Rect>(id));
    let under_mouse = was.is_some_and(|r| ui.rect_contains_pointer(r));
    let changing = (shown.change.as_ref()).is_some_and(|(c, _)| *c == n.id);
    let top = ui.cursor().min;
    let (mut did, mut follow) = (None, None);
    framed(ui, p, n.author == "me", |ui| {
        ui.horizontal(|ui| {
            // Always as wide, so nothing moves when the icons come.
            let room = (ui.available_width() - 2.0 * ICON - 8.0).max(40.0);
            let (line, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), ICON), Sense::hover());
            let mut title = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(line.with_max_x(line.left() + room))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let label = egui::Label::new(RichText::new(&n.title).bold(p)).truncate();
            let (at, galley, r) = label.layout_in_ui(&mut title);
            title.painter().galley(at, galley.clone(), p.text);
            r.on_hover_text(&n.title);
            let place = Place::AiTitle(&n.id);
            found.mark(&title, p, place, &n.title, (&galley, at));
            if !under_mouse || changing {
                return;
            }
            let icon = |i: f32| {
                let x = line.right() - ICON * (i + 0.5);
                egui::Rect::from_center_size(egui::pos2(x, line.center().y), egui::vec2(ICON, ICON))
            };
            let hint = "Change the text";
            if small_icon(ui, p, icon(1.0), id.with("change"), "✎", p.text, hint) {
                shown.change = Some((n.id.clone(), n.text.clone()));
            }
            if small_icon(ui, p, icon(0.0), id.with("remove"), "✕", p.danger, "Remove") {
                did = Some(Did::Remove(n.id.clone()));
            }
            if ui.rect_contains_pointer(icon(0.0).union(icon(1.0))) {
                ui.set_cursor_icon(CursorIcon::PointingHand);
            }
        });
        author(ui, p, &n.author, n.text_at);
        if changing {
            did = change_field(ui, shown).or(did.take());
        } else {
            follow = words(
                ui,
                p,
                board,
                task,
                id.with("links"),
                &n.text,
                (Place::AiNote(&n.id), found),
            );
        }
    });
    let all = egui::Rect::from_min_max(top, egui::pos2(ui.max_rect().right(), ui.cursor().top()));
    ui.data_mut(|d| d.insert_temp(id, all));
    (did, follow)
}

/// The field an AI note's text is changed in, where the text was. Saved when it is left.
fn change_field(ui: &mut egui::Ui, shown: &mut Shown) -> Option<Did> {
    let (id, text) = shown.change.as_mut()?;
    let field_id = egui::Id::unique(("change-ai-note", &*id));
    let first = ui.data(|d| d.get_temp::<bool>(field_id)).is_none();
    let field = ui.add(
        TextEdit::multiline(text)
            .id(field_id)
            .desired_rows(3)
            .char_limit(MAX_TEXT)
            .desired_width(f32::INFINITY),
    );
    if first {
        field.request_focus();
        ui.data_mut(|d| d.insert_temp(field_id, true));
        return None;
    }
    let left = edit::left(&field)?;
    ui.data_mut(|d| d.remove::<bool>(field_id));
    let (id, text) = shown.change.take()?;
    (left != Left::Esc && !text.trim().is_empty()).then_some(Did::Change(id, text))
}

/// A "?" and the box it opens. `name` is its place in [`View::help_seen`] and `open`, then
/// come what the mouse says and the box's heading. `texts`: (heading, text).
pub(crate) fn help(
    ui: &mut egui::Ui,
    p: &Palette,
    (name, hint, heading): (&'static str, &str, &str),
    texts: &[(&str, &str)],
    open: &mut Option<&'static str>,
    view: &mut JsonStore<View>,
) {
    let seen = view.get().help_seen.iter().any(|s| s == name);
    let is_open = *open == Some(name);
    let r = help_button(ui, p, hint, seen, is_open);
    if r.clicked() {
        *open = (!is_open).then_some(name);
        if !seen {
            view.update(|v| v.help_seen.push(name.to_owned()));
        }
    }
    if *open == Some(name) && help_box(ui, p, &r, heading, texts) {
        *open = None;
    }
}

/// The round "?": blue (with a soft ring) until it
/// has been opened once on this computer, then faint so it fades into the background.
fn help_button(
    ui: &mut egui::Ui,
    p: &Palette,
    hint: &str,
    seen: bool,
    open: bool,
) -> egui::Response {
    let size = egui::vec2(22.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint);
    let c = rect.center();
    let painter = ui.painter();
    let (fill, stroke, text) = if !seen || open {
        (p.accent, p.accent, p.on_fill)
    } else if resp.hovered() {
        (Color32::TRANSPARENT, p.muted, p.text)
    } else {
        (Color32::TRANSPARENT, p.line, p.muted.gamma_multiply(0.7))
    };
    if !seen {
        painter.circle_filled(c, 13.5, p.accent.gamma_multiply(0.2));
    }
    painter.circle(c, 10.5, fill, Stroke::new(1.0, stroke));
    painter.text(
        c,
        egui::Align2::CENTER_CENTER,
        "?",
        egui::FontId::proportional(p.size.note),
        text,
    );
    resp
}

/// The "?" box: short explanations, above the button. Returns true
/// when it should close (Esc, ✕ or a click outside it).
fn help_box(
    ui: &egui::Ui,
    p: &Palette,
    button: &egui::Response,
    heading: &str,
    texts: &[(&str, &str)],
) -> bool {
    let mut close = false;
    let area = egui::Area::new(egui::Id::unique("tasks-help-box"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(button.rect.right_top() + egui::vec2(0.0, -6.0))
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style())
                .corner_radius(p.corner.dialog)
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(heading).bold(p));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::text_button(ui, "✕", p.size.item, theme::Tone::Remove)
                                .on_hover_text("Close")
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    for &(head, text) in texts {
                        ui.add_space(6.0);
                        ui.label(RichText::new(head).bold(p).size(p.size.note));
                        ui.add(
                            egui::Label::new(RichText::new(text).size(p.size.small).color(p.muted))
                                .wrap(),
                        );
                    }
                });
        });
    let outside = ui.input(|i| i.pointer.any_pressed())
        && !area.response.contains_pointer()
        && !button.contains_pointer();
    close || outside || ui.input(|i| i.key_pressed(Key::Escape))
}

#[cfg(test)]
mod tests {
    use hubba_core::egui::{pos2, Event, Rect};

    use super::*;
    use crate::quick_ui::tests::Window;

    fn place(w: &Window, id: egui::Id) -> Rect {
        w.ctx.read_response(id).expect("it is drawn").rect
    }

    fn texts(w: &Window) -> Vec<(String, String)> {
        let t = w.plugin.board().get(1).unwrap();
        t.ai_notes()
            .map(|n| (n.text.clone(), n.author.clone()))
            .collect()
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see hubba-core's edit.rs
    fn ai_notes_are_changed_and_removed_by_hand() {
        let mut w = Window::new("ai-notes-ui");
        w.plugin.store.update(|b| {
            let t = b.get_mut(1).unwrap();
            t.save_ai_note("Decided", "Hourly", "Claude").unwrap();
        });
        w.plugin.ui.selected = Some(1);
        w.frame(vec![]);
        w.plugin.ui.show_ai_notes();
        w.frame(vec![]);
        w.frame(vec![]);
        let id = {
            let n = w.plugin.board().get(1).unwrap().ai_notes().next().unwrap();
            egui::Id::unique(("ai-note", 1_u64, &n.id))
        };
        // The icons come under the mouse; the note is somewhere in the panel.
        let hover = |w: &mut Window| {
            for y in (300..890).step_by(12) {
                w.frame(vec![Event::PointerMoved(pos2(1150.0, y as f32))]);
                w.frame(vec![]);
                if w.ctx.read_response(id.with("change")).is_some() {
                    return;
                }
            }
            panic!("no icons");
        };
        hover(&mut w);
        let change = place(&w, id.with("change"));
        w.click(change.center());
        w.frame(vec![]);
        w.frame(vec![Event::Text("Not ".into())]);
        w.key(Key::Escape);
        assert_eq!(texts(&w), [("Hourly".into(), "Claude".into())], "Esc");
        assert_eq!(w.plugin.ui.selected, Some(1), "Esc only left the field");

        hover(&mut w);
        let change = place(&w, id.with("change"));
        w.click(change.center());
        w.frame(vec![]);
        w.key(Key::End);
        w.frame(vec![Event::Text(", not daily".into())]);
        // Left with a click on nothing.
        w.click(pos2(600.0, 890.0));
        assert_eq!(texts(&w)[0].1, "me");
        assert!(texts(&w)[0].0.contains("not daily"), "{:?}", texts(&w));

        w.plugin.ui.selected = Some(1);
        w.frame(vec![]);
        w.plugin.ui.show_ai_notes();
        w.frame(vec![]);
        hover(&mut w);
        let remove = place(&w, id.with("remove"));
        w.click(remove.center());
        assert_eq!(texts(&w), []);
    }
}
