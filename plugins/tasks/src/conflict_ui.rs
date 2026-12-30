//! The "changed on two devices" dialog: both versions side by side, with what differs
//! highlighted, and buttons to keep one, or both.

use hubba_core::egui::{
    self, text::LayoutJob, Color32, FontId, Frame, Margin, RichText, ScrollArea, Stroke, TextFormat,
};
use hubba_core::serde_json::Value;
use hubba_core::theme::{self, FilledButton, Palette, ThemedText};
use hubba_core::time::local_datetime;

use crate::model::{Board, Conflict, Priority, Status, Task};
use crate::sync::{Keep, AN_AI, DELETED};

/// What the person chose in the dialog.
pub enum Choice {
    Keep(Keep),
    Close,
}

fn field_label(field: &str) -> &str {
    match field {
        "title" => "Title",
        "description" => "Description",
        "status" => "Status",
        "priority" => "Priority",
        "tags" => "Tags",
        other => other,
    }
}

/// "Description", "Description and priority", "Title, description and priority".
fn in_a_sentence(fields: &[&str]) -> String {
    let mut out = String::new();
    for (i, f) in fields.iter().enumerate() {
        match i {
            0 => {
                out.push_str(f);
                continue;
            }
            _ if i + 1 == fields.len() => out.push_str(" and "),
            _ => out.push_str(", "),
        }
        out.push_str(&f.to_lowercase());
    }
    out
}

/// A field value as people read it.
fn show_value(field: &str, v: &Value) -> String {
    match field {
        "status" => hubba_core::serde_json::from_value::<Status>(v.clone())
            .map_or_default(|s| s.label().to_owned()),
        "priority" => hubba_core::serde_json::from_value::<Priority>(v.clone())
            .map_or_default(|p| p.label().to_owned()),
        _ => v.as_str().map_or_else(|| v.to_string(), str::to_owned),
    }
}

/// Both versions of a conflict as people read them, the one numbered `which` first.
fn show_both(board: &Board, c: &Conflict, which: usize) -> (String, String) {
    let (mine, theirs) = (&c.versions[which].value, &c.versions[1 - which].value);
    if c.field == "tags" {
        let list = |v: &Value| -> Vec<String> {
            hubba_core::serde_json::from_value(v.clone()).unwrap_or_default()
        };
        let (mine, theirs) = (list(mine), list(theirs));
        return (
            board.tags_text(&mine, &theirs),
            board.tags_text(&theirs, &mine),
        );
    }
    (show_value(&c.field, mine), show_value(&c.field, theirs))
}

/// How long "✓ Prompt copied" shows after "Ask an agent to merge".
const COPIED_FOR: f64 = 4.0;

fn copied_key(task: &Task) -> egui::Id {
    egui::Id::unique(("hubba-conflict-prompt-copied", &task.uid))
}

/// What "Ask an agent to merge" copies. Uses the tool names and the `id` form that
/// `tasks_resolve_conflict` takes, so an agent can follow it word for word.
pub fn agent_prompt(task: &Task) -> String {
    let key = task.key();
    format!(
        "In hubba, task {key} (\"{}\") was changed on two computers at the same time. \
         1) Call tasks_list_conflicts and find {key} in `conflicts` to see both versions. \
         2) Merge them into one with tasks_update_task (id \"{key}\"). \
         3) Call tasks_resolve_conflict with id \"{key}\" and keep \"current\". \
         If {key} is not in `conflicts` but in `recently_settled`, it was already settled: \
         tell me what was kept and stop.",
        task.title
    )
}

pub fn dialog(ui: &mut egui::Ui, p: &Palette, board: &Board, task: &Task) -> Option<Choice> {
    let open: Vec<&Conflict> = board.open_conflicts(Some(&task.uid)).collect();
    if open.is_empty() {
        return Some(Choice::Close);
    }
    let deleted = open.iter().find(|c| c.field == DELETED);
    let mut choice = None;
    let modal =
        theme::Dialog::new(("hubba-task-conflict", &task.uid), 980.0).show(ui.ctx(), |ui| {
            ui.horizontal_wrapped(|ui| {
                Frame::new()
                    .fill(p.warning)
                    .corner_radius(p.corner.pill)
                    .inner_margin(Margin::symmetric(10, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Conflict")
                                .size(p.size.small)
                                .color(p.on_warning()),
                        );
                    });
                ui.label(RichText::new(task.key()).number(p).color(p.muted));
                ui.label(RichText::new(&task.title).size(p.size.task).title(p));
            });
            ui.add_space(6.0);
            let help = match deleted {
                Some(c) => format!(
                    "{} deleted this task while {} changed it, before they could sync. \
                     The task is kept until you choose.",
                    c.versions[1].name, c.versions[0].name
                ),
                None if open.iter().all(|c| c.versions[1].name == AN_AI) => {
                    "An AI changed this while you were writing in it. What you wrote is in use \
                     now. Pick the one to keep, or keep both."
                        .to_owned()
                }
                None => {
                    let fields: Vec<&str> = open.iter().map(|c| field_label(&c.field)).collect();
                    format!(
                        "{} changed on two computers before they could sync. The newest version \
                         is in use now. Pick the one to keep, or keep both.",
                        in_a_sentence(&fields)
                    )
                }
            };
            ui.label(RichText::new(help).color(p.muted));
            ui.add_space(12.0);

            // The buttons under them stay in sight, also in a small window.
            let height = ui.ctx().content_rect().height();
            let height = (height - 300.0).max(160.0);
            ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .show(ui, |ui| {
                    ui.columns(2, |cols| {
                        if let Some(c) = deleted {
                            if side(&mut cols[0], p, c, 0, "Keep the task", |ui| {
                                ui.label(format!("Changed: {}", task.title));
                            }) {
                                choice = Some(Choice::Keep(Keep::Current));
                            }
                            if side(&mut cols[1], p, c, 1, "Delete it", |ui| {
                                ui.label(RichText::new("Deleted").color(p.warning));
                            }) {
                                choice = Some(Choice::Keep(Keep::Other));
                            }
                        } else {
                            // Older version on the left, like reading a timeline.
                            let first = open[0];
                            if side(&mut cols[0], p, first, 1, "Keep this", |ui| {
                                fields(ui, p, board, &open, 1);
                            }) {
                                choice = Some(Choice::Keep(Keep::Other));
                            }
                            if side(&mut cols[1], p, first, 0, "Keep this", |ui| {
                                fields(ui, p, board, &open, 0);
                            }) {
                                choice = Some(Choice::Keep(Keep::Current));
                            }
                        }
                    });
                });

            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if deleted.is_none() {
                    ui.label(RichText::new("Marked:").size(p.size.small).color(p.muted));
                    legend(ui, p, "only on this one");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if deleted.is_none()
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Keep both").bold(p).color(p.on_fill),
                                )
                                .filled(p, p.accent)
                                .min_size(egui::vec2(0.0, 36.0)),
                            )
                            .on_hover_text("The other version becomes a new task")
                            .clicked()
                    {
                        choice = Some(Choice::Keep(Keep::Both));
                    }
                    if deleted.is_none() {
                        let key = copied_key(task);
                        let copied = crate::ui::just_copied_for(ui, key, COPIED_FOR);
                        let label = if copied {
                            RichText::new("✓ Prompt copied").color(p.accent)
                        } else {
                            RichText::new("Ask an agent to merge")
                        };
                        let agent = ui
                            .add(egui::Button::new(label).min_size(egui::vec2(0.0, 36.0)))
                            .on_hover_text(
                                "Copies a request to the clipboard. Paste it to an AI agent \
                                 that has hubba connected (e.g. Claude): it merges the two \
                                 versions into one.",
                            );
                        if agent.clicked() {
                            crate::ui::copy(ui, key, agent_prompt(task));
                        }
                    }
                    if ui.button("Later").clicked() {
                        choice = Some(Choice::Close);
                    }
                });
            });
            ui.add_space(4.0);
            let hint = if deleted.is_some() {
                RichText::new("")
            } else if crate::ui::just_copied_for(ui, copied_key(task), COPIED_FOR) {
                RichText::new(
                    "Copied to the clipboard. Paste it to your AI agent (it needs hubba connected: \
                     Settings → AI). This box can stay open or close with Later.",
                )
                .color(p.accent)
            } else {
                RichText::new(
                    "“Keep this” drops the other version. “Keep both” makes it a task of its own.",
                )
                .color(p.muted)
            };
            ui.label(hint.size(p.size.small));
        });
    if modal.should_close() && choice.is_none() {
        choice = Some(Choice::Close);
    }
    choice
}

/// One version: device, time, its content and a button. Returns true when picked.
fn side(
    ui: &mut egui::Ui,
    p: &Palette,
    c: &Conflict,
    which: usize,
    button: &str,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let v = &c.versions[which];
    let newest = c.versions[which].at >= c.versions[1 - which].at;
    let in_use = which == 0;
    let mut picked = false;
    Frame::new()
        .fill(p.column)
        .stroke(Stroke::new(
            if in_use { 2.0 } else { 1.0 },
            if in_use { p.accent } else { p.line },
        ))
        .corner_radius(p.corner.dialog)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&v.name).bold(p));
                ui.label(RichText::new(local_datetime(v.at)).color(p.muted));
                let tag = match (newest, in_use) {
                    (true, true) => "Newest · in use",
                    (false, true) => "In use",
                    (true, false) => "Newest",
                    (false, false) => "",
                };
                if !tag.is_empty() {
                    ui.label(RichText::new(tag).size(p.size.small).color(p.success));
                }
            });
            ui.add_space(6.0);
            body(ui);
            ui.add_space(8.0);
            let mut pick = egui::Button::new(RichText::new(button).bold(p))
                .min_size(egui::vec2(ui.available_width(), 38.0));
            if p.style.coloured {
                // Some themes' buttons have the same colour as this box.
                pick = pick.stroke(Stroke::new(1.0, p.line));
            }
            // Columns are "justified", which would put the button's words to the left.
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                picked = ui.add(pick).clicked();
            });
        });
    picked
}

fn fields(ui: &mut egui::Ui, p: &Palette, board: &Board, open: &[&Conflict], which: usize) {
    for c in open {
        ui.label(
            RichText::new(field_label(&c.field))
                .size(p.size.small)
                .color(p.muted),
        );
        let (mine, theirs) = show_both(board, c, which);
        let parts = diff_words(&mine, &theirs);
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width();
        for (text, changed) in parts {
            job.append(
                &text,
                0.0,
                TextFormat {
                    font_id: FontId::proportional(p.size.item),
                    color: p.text,
                    background: if changed {
                        highlight(p)
                    } else {
                        Color32::TRANSPARENT
                    },
                    ..Default::default()
                },
            );
        }
        if mine.is_empty() {
            job.append(
                "(empty)",
                0.0,
                TextFormat {
                    font_id: FontId::proportional(p.size.item),
                    color: p.muted,
                    ..Default::default()
                },
            );
        }
        // Columns are "justified"; a plain layout keeps wrapped text from being stretched.
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.label(job);
        });
        ui.add_space(6.0);
    }
}

fn highlight(p: &Palette) -> Color32 {
    let [r, g, b, _] = p.warning.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, 90)
}

fn legend(ui: &mut egui::Ui, p: &Palette, text: &str) {
    Frame::new()
        .fill(highlight(p))
        .corner_radius(p.corner.mark)
        .inner_margin(Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(p.size.small));
        });
}

/// Split into words and the spaces between them.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (i, ch) in s.char_indices() {
        let is_space = ch.is_whitespace();
        if space.is_some_and(|w| w != is_space) {
            out.push(&s[start..i]);
            start = i;
        }
        space = Some(is_space);
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `mine` cut into pieces, each marked `true` if it isn't in `theirs`.
pub fn diff_words(mine: &str, theirs: &str) -> Vec<(String, bool)> {
    let a = tokens(mine);
    let b = tokens(theirs);
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (am, bm) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut marks = vec![true; am.len()];
    // Longest common subsequence on what's left, if it's small enough to be quick.
    if !am.is_empty() && !bm.is_empty() && am.len() * bm.len() <= 250_000 {
        let (n, m) = (am.len(), bm.len());
        let mut dp = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * (m + 1) + j] = if am[i] == bm[j] {
                    dp[(i + 1) * (m + 1) + j + 1] + 1
                } else {
                    dp[(i + 1) * (m + 1) + j].max(dp[i * (m + 1) + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if am[i] == bm[j] {
                marks[i] = false;
                i += 1;
                j += 1;
            } else if dp[(i + 1) * (m + 1) + j] >= dp[i * (m + 1) + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    // A space between two changed words is part of the change (one highlight, not two).
    // (Words and spaces alternate, so a space's neighbours are words.)
    let n = am.len();
    for i in 0..n {
        if am[i].trim().is_empty() {
            marks[i] = i > 0 && i + 1 < n && marks[i - 1] && marks[i + 1];
        }
    }
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut push = |t: &str, changed: bool| match out.last_mut() {
        Some((s, c)) if *c == changed => s.push_str(t),
        _ => out.push((t.to_owned(), changed)),
    };
    for t in &a[..pre] {
        push(t, false);
    }
    for (t, m) in am.iter().zip(marks) {
        push(t, m);
    }
    for t in &a[a.len() - suf..] {
        push(t, false);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_in_a_sentence() {
        assert_eq!(in_a_sentence(&["Title"]), "Title");
        assert_eq!(in_a_sentence(&["Title", "Tags"]), "Title and tags");
        assert_eq!(
            in_a_sentence(&["Title", "Status", "Tags"]),
            "Title, status and tags"
        );
    }

    #[test]
    fn word_diff() {
        let d = diff_words("notify after 3 visits today", "notify after 2 visits today");
        assert_eq!(
            d,
            vec![
                ("notify after ".to_string(), false),
                ("3".to_string(), true),
                (" visits today".to_string(), false)
            ]
        );
        assert_eq!(
            diff_words("same", "same"),
            vec![("same".to_string(), false)]
        );
        assert_eq!(diff_words("", "x"), Vec::<(String, bool)>::new());
        let d = diff_words("a b c", "a x c d");
        assert!(d.iter().any(|(t, c)| t == "b" && *c));
    }
}
