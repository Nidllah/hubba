//! Web links and task keys ("T-12") in notes and descriptions can be clicked (T-203).
//! A key opens its task, a web address the browser; pointing at one shows where it goes.

use std::ops::Range;

use hubba_core::egui::{
    self, text::LayoutJob, Color32, CursorIcon, FontId, Galley, Pos2, Rect, RichText, Sense,
    Stroke, TextFormat,
};
use hubba_core::theme::{Palette, ThemedText};
use hubba_core::web;

use crate::keys::MAX_PREFIX;
use crate::model::{Board, Priority, Task};
use crate::ui::tag_chip;

/// Something clickable in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    /// Where it is, in bytes.
    pub at: Range<usize>,
    pub to: To,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    /// The text itself is an address.
    Web,
    /// The task with this id.
    Task(u64),
}

/// The links in `text`, in order. `task` says which task a key belongs to: "UTF-8" is
/// only a link if there is such a task.
pub(crate) fn find(text: &str, task: impl Fn(&str) -> Option<u64>) -> Vec<Link> {
    let mut out = Vec::new();
    let mut before = None;
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        let mut next = i + c.len_utf8();
        let starts = c.is_ascii_alphanumeric()
            && !before.is_some_and(|b: char| b.is_alphanumeric() || b == '-' || b == '_');
        if starts {
            let rest = &text[i..];
            let found = match web::url_at(rest) {
                Some(url) => Some((url.len(), To::Web)),
                None => key_at(rest).and_then(|k| Some((k.len(), To::Task(task(k)?)))),
            };
            if let Some((len, to)) = found {
                next = i + len;
                out.push(Link { at: i..next, to });
            }
        }
        before = text[..next].chars().next_back();
        i = next;
    }
    out
}

/// What looks like a task key at the start of `text`: "T-12" from "T-12: done".
fn key_at(text: &str) -> Option<&str> {
    let run = |s: &str, ok: fn(&u8) -> bool| s.bytes().take_while(ok).count();
    let prefix = run(text, u8::is_ascii_alphanumeric);
    if prefix == 0 || prefix > MAX_PREFIX || text.as_bytes().get(prefix) != Some(&b'-') {
        return None;
    }
    let digits = run(&text[prefix + 1..], u8::is_ascii_digit);
    let end = prefix + 1 + digits;
    let goes_on = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let whole = !text[end..].chars().next().is_some_and(goes_on);
    (digits > 0 && whole).then(|| &text[..end])
}

/// The links in the text of task `own`: its own key isn't one.
pub(crate) fn in_task(board: &Board, own: u64, text: &str) -> Vec<Link> {
    find(text, |key| {
        board.linked(key).map(|t| t.id).filter(|id| *id != own)
    })
}

/// `text` laid out with its links in the theme's accent colour.
pub(crate) fn job(
    text: &str,
    links: &[Link],
    font: &FontId,
    color: Color32,
    p: &Palette,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut add = |s: &str, c| job.append(s, 0.0, TextFormat::simple(font.clone(), c));
    let mut done = 0;
    for l in links {
        add(&text[done..l.at.start], color);
        add(&text[l.at.clone()], p.accent);
        done = l.at.end;
    }
    add(&text[done..], color);
    job
}

/// Where a link ended up in the laid out text: one box per row it is on.
pub(crate) fn boxes(galley: &Galley, text: &str, at: &Range<usize>) -> Vec<Rect> {
    let start = text[..at.start].chars().count();
    let end = start + text[at.clone()].chars().count();
    let mut out = Vec::new();
    let mut first = 0;
    for row in &galley.rows {
        let len = row.glyphs.len();
        let (a, b) = (start.max(first), end.min(first + len));
        if a < b {
            let x = |i: usize| row.pos.x + row.x_offset((i - first).into());
            out.push(Rect::from_x_y_ranges(
                x(a)..=x(b),
                row.min_y()..=row.max_y(),
            ));
        }
        first += len + usize::from(row.ends_with_newline);
    }
    out
}

/// Makes the links in a text that was just drawn at `pos` clickable. In a field that is
/// being `edited` a click places the cursor, as in any text, and Ctrl+click follows the
/// link. Opens web links; returns the task to open.
#[allow(clippy::too_many_arguments)]
pub(crate) fn follow(
    ui: &egui::Ui,
    p: &Palette,
    board: &Board,
    id: egui::Id,
    text: &str,
    links: &[Link],
    (galley, pos): (&Galley, Pos2),
    edited: bool,
) -> Option<u64> {
    let mut open = None;
    let live = !edited || ui.input(|i| i.modifiers.command);
    // Not only `click`: the text below would take the press and start being edited.
    let sense = if live {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    for (n, l) in links.iter().enumerate() {
        let boxes: Vec<Rect> = boxes(galley, text, &l.at)
            .into_iter()
            .map(|r| r.translate(pos.to_vec2()))
            .collect();
        let parts: Vec<egui::Response> = boxes
            .iter()
            .enumerate()
            .map(|(row, r)| ui.interact(*r, id.with((n, row)), sense))
            .collect();
        if !parts.iter().any(egui::Response::hovered) {
            continue;
        }
        if live {
            ui.set_cursor_icon(CursorIcon::PointingHand);
            for r in &boxes {
                let y = r.bottom() - 1.0;
                ui.painter()
                    .hline(r.x_range(), y, Stroke::new(1.0, p.accent));
            }
        }
        for part in parts {
            let clicked = part.clicked();
            part.on_hover_ui(|ui| {
                ui.set_max_width(340.0);
                match l.to {
                    To::Web => web_tip(ui, p, &text[l.at.clone()]),
                    To::Task(id) => task_tip(ui, p, board, id),
                }
                if edited {
                    let keys = ui.ctx().format_modifiers(egui::Modifiers::COMMAND);
                    small(ui, p, format!("{keys}+click to open"));
                }
            });
            if clicked {
                match l.to {
                    To::Web => {
                        let url = &text[l.at.clone()];
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                    To::Task(id) => open = Some(id),
                }
            }
        }
    }
    open
}

fn small(ui: &mut egui::Ui, p: &Palette, text: impl Into<String>) {
    let text = RichText::new(text).size(p.size.small).color(p.muted);
    ui.add(egui::Label::new(text).wrap());
}

/// The longest part of an address the hover box shows.
const URL_SHOWN: usize = 300;

/// The site first, then the whole address: "https://bank.se@evil.com" goes to evil.com.
fn web_tip(ui: &mut egui::Ui, p: &Palette, url: &str) {
    let host = web::host_of(url);
    ui.add(egui::Label::new(RichText::new(host).bold(p)).wrap());
    if !host.is_ascii() {
        // Some letters of other alphabets look like a–z, å, ä and ö are fine: only say it.
        small(
            ui,
            p,
            "Has letters other than a–z: is it the site you think?",
        );
    }
    let mut shown: String = url.chars().take(URL_SHOWN).collect();
    if shown.len() < url.len() {
        shown.push('…');
    }
    small(ui, p, shown);
}

/// The task a key belongs to, in short.
fn task_tip(ui: &mut egui::Ui, p: &Palette, board: &Board, id: u64) {
    let Some(t) = board.get(id) else { return };
    small(ui, p, about(board, t));
    ui.add(egui::Label::new(RichText::new(&t.title).bold(p)).wrap());
    let tags: Vec<&String> = t.tags.iter().filter(|x| !board.is_board(x)).collect();
    if !tags.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for tag in tags {
                tag_chip(ui, p, tag, board.tag_color(tag), false);
            }
        });
    }
}

/// "GA-2 · Garden · Done · High": the board always, a key can be from another one.
fn about(board: &Board, t: &Task) -> String {
    let mut parts = vec![t.key()];
    parts.extend(board.boards_of(t).next().cloned());
    parts.push(t.status.label().to_owned());
    if t.is_archived() {
        parts.push("Archived".to_owned());
    }
    if t.priority != Priority::Medium {
        parts.push(t.priority.label().to_owned());
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<&str> {
        let known = |k: &str| ["T-1", "T-12", "WEB-3"].contains(&k).then_some(1);
        find(text, known).into_iter().map(|l| &text[l.at]).collect()
    }

    #[test]
    fn keys_of_tasks_that_exist() {
        assert_eq!(
            texts("Same as T-12, T-1/WEB-3 (T-1). ÅT-1 T-9 UTF-8"),
            ["T-12", "T-1", "WEB-3", "T-1"]
        );
        for no in [
            "AT-1", "x-T-1", "T-1-b", "T-123", "T-1b", "T-", "åT-1", "T-1å",
        ] {
            assert!(texts(no).is_empty(), "{no}");
        }
    }

    #[test]
    fn a_key_in_an_address_is_part_of_it() {
        assert_eq!(
            texts("PR: https://a.se/T-1. Then T-1; [x](http://b.se/T-1)"),
            ["https://a.se/T-1", "T-1", "http://b.se/T-1"]
        );
        assert!(texts("file:///T-1x javascript:alert(1) xhttps://a.se").is_empty());
    }

    #[test]
    fn a_task_does_not_link_to_itself_and_old_keys_still_work() {
        let mut b = Board::default();
        b.create_board("Web").unwrap();
        b.create_board("Garden").unwrap();
        for _ in 0..2 {
            let id = b.create("x").id;
            b.get_mut(id).unwrap().tags = vec!["Web".into()];
            b.give_key(id);
        }
        let old = b.get(2).unwrap().key();
        let text = format!("{} {old}", b.get(1).unwrap().key());
        assert_eq!(in_task(&b, 1, &text).len(), 1);
        b.move_to_board(2, "Garden").unwrap();
        assert_ne!(b.get(2).unwrap().key(), old);
        let links = in_task(&b, 1, &text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].to, To::Task(2));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text, see hubba-core's edit.rs
    fn a_link_over_two_rows_has_two_boxes() {
        let ctx = egui::Context::default();
        let text = "åä\nab https://a.se/one-long-address-without-spaces end";
        let links = find(text, |_| None);
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = hubba_core::theme::palette(ui.ctx());
            let mut job = job(text, &links, &FontId::monospace(12.0), Color32::WHITE, &p);
            job.wrap.max_width = 200.0;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let b = boxes(&galley, text, &links[0].at);
            assert!(b.len() >= 2, "{b:?}");
            assert!(b.iter().all(|r| r.min.y > 5.0 && r.width() > 5.0), "{b:?}");
            assert!(b.windows(2).all(|w| w[0].bottom() <= w[1].top() + 1.0));
        });
        full.textures_delta.clear();
    }
}
