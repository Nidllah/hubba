//! The board: three columns of cards and a detail panel for the selected task.

use hubba_core::egui::{
    self, Align, Color32, CornerRadius, Frame, Key, Layout, Margin, RichText, ScrollArea, Sense,
    Stroke, TextEdit,
};
use hubba_core::theme::{self, Palette};
use hubba_core::time::{now_unix, relative};

use crate::conflict_ui::Choice;
use crate::model::{parse_tags, Note, Priority, Status, Task};
use crate::TasksPlugin;

#[derive(Default)]
pub struct UiState {
    pub selected: Option<u64>,
    /// Set when another process changed the data, so text drafts get refreshed.
    pub external_change: bool,
    new_title: String,
    draft: Draft,
    confirm_delete: bool,
    /// The task whose "changed on two devices" dialog is open.
    conflict: Option<u64>,
}

/// Text being edited in the detail panel. Saved on every change.
#[derive(Default)]
struct Draft {
    id: Option<u64>,
    title: String,
    description: String,
    tags: String,
    new_note: String,
}

impl Draft {
    fn load(&mut self, t: &Task) {
        let keep_note = if self.id == Some(t.id) {
            std::mem::take(&mut self.new_note)
        } else {
            String::new()
        };
        *self = Draft {
            id: Some(t.id),
            title: t.title.clone(),
            description: t.description.clone(),
            tags: t.tags.join(", "),
            new_note: keep_note,
        };
    }
}

fn status_color(p: &Palette, s: Status) -> Color32 {
    match s {
        Status::Todo => p.muted,
        Status::InProgress => p.accent,
        Status::Done => p.success,
    }
}

fn priority_color(p: &Palette, pr: Priority) -> Color32 {
    match pr {
        Priority::High => p.warning,
        _ => p.muted,
    }
}

pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());

    // Forget a selection whose task was deleted (maybe by an agent).
    if let Some(id) = plugin.ui.selected {
        if plugin.board().get(id).is_none() {
            plugin.ui.selected = None;
        }
    }

    if plugin.ui.selected.is_some() {
        egui::Panel::right("tasks-detail")
            .resizable(true)
            .default_size(380.0)
            .size_range(300.0..=600.0)
            .frame(
                Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::same(20))
                    .stroke(Stroke::new(1.0, p.line)),
            )
            .show(ui, |ui| detail_panel(plugin, ui, &p));
    }

    Frame::new()
        .inner_margin(Margin::symmetric(24, 20))
        .show(ui, |ui| {
            header(plugin, ui, &p);
            ui.add_space(12.0);
            board(plugin, ui, &p);
        });

    if let Some(id) = plugin.ui.conflict {
        let choice = match plugin.board().get(id) {
            Some(task) => crate::conflict_ui::dialog(ui, &p, plugin.board(), task),
            None => Some(Choice::Close),
        };
        match choice {
            Some(Choice::Keep(keep)) => {
                if let Err(e) = plugin.store.update(|b| crate::sync::resolve(b, id, keep)) {
                    eprintln!("hubba: {e}");
                }
                plugin.ui.conflict = None;
                plugin.ui.external_change = true;
            }
            Some(Choice::Close) => plugin.ui.conflict = None,
            None => {}
        }
    }
}

fn header(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Tasks").size(22.0).strong());
        ui.label(RichText::new(format!("{} tasks", plugin.board().tasks.len())).color(p.muted));
        let first = plugin
            .board()
            .tasks
            .iter()
            .filter(|t| plugin.board().has_conflict(t))
            .map(|t| t.id)
            .collect::<Vec<_>>();
        if let Some(&id) = first.first() {
            let text = if first.len() == 1 {
                "⚠ 1 task changed on two devices".to_owned()
            } else {
                format!("⚠ {} tasks changed on two devices", first.len())
            };
            let b = egui::Button::new(RichText::new(text).color(Color32::WHITE))
                .fill(p.warning)
                .corner_radius(CornerRadius::same(99));
            if ui
                .add(b)
                .on_hover_text("Compare the versions and choose")
                .clicked()
            {
                plugin.ui.conflict = Some(id);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let add = ui.add(
                egui::Button::new(RichText::new("+ New task").strong().color(Color32::WHITE))
                    .fill(p.accent)
                    .corner_radius(CornerRadius::same(10)),
            );
            let edit = ui.add(
                TextEdit::singleline(&mut plugin.ui.new_title)
                    .hint_text("New task title…")
                    .desired_width(260.0)
                    .margin(Margin::symmetric(10, 6)),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (add.clicked() || enter) && !plugin.ui.new_title.trim().is_empty() {
                let title = std::mem::take(&mut plugin.ui.new_title);
                let id = plugin.store.update(|b| b.create(&title).id);
                plugin.ui.selected = Some(id);
            } else if add.clicked() {
                edit.request_focus();
            }
        });
    });
}

fn board(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let mut moved: Option<(u64, Status)> = None;
    let mut clicked: Option<u64> = None;
    let selected = plugin.ui.selected;
    let board = plugin.board();

    ui.columns(Status::ALL.len(), |cols| {
        for (col, status) in cols.iter_mut().zip(Status::ALL) {
            let frame = Frame::new()
                .fill(p.column)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12));
            let (_, dropped) = col.dnd_drop_zone::<u64, _>(frame, |ui| {
                ui.set_min_height(ui.available_height().max(200.0));
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 4.0, status_color(p, status));
                    ui.label(RichText::new(status.label()).strong());
                    ui.label(RichText::new(board.count(status).to_string()).color(p.muted));
                });
                ScrollArea::vertical()
                    .id_salt(("tasks-col", status))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for t in board.column(status) {
                            let conflict = board.has_conflict(t);
                            if card(ui, p, t, selected == Some(t.id), conflict) {
                                clicked = Some(t.id);
                            }
                        }
                    });
            });
            if let Some(id) = dropped {
                moved = Some((*id, status));
            }
        }
    });

    if let Some((id, status)) = moved {
        plugin.store.update(|b| {
            if let Some(t) = b.get_mut(id) {
                if t.status != status {
                    t.status = status;
                    t.touch();
                }
            }
        });
    }
    if let Some(id) = clicked {
        plugin.ui.selected = if selected == Some(id) { None } else { Some(id) };
        plugin.ui.confirm_delete = false;
    }
}

/// Draws one card. Returns true if it was clicked. Cards can be dragged to another column.
fn card(ui: &mut egui::Ui, p: &Palette, t: &Task, selected: bool, conflict: bool) -> bool {
    let inner = theme::card(p, selected).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(t.key()).monospace().size(12.0).color(p.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(t.priority.label())
                        .size(12.0)
                        .color(priority_color(p, t.priority)),
                );
                if conflict {
                    ui.label(RichText::new("⚠").color(p.warning))
                        .on_hover_text("Changed on two devices: open the task to choose");
                }
                if !t.notes.is_empty() {
                    ui.label(
                        RichText::new(format!("💬 {}", t.notes.len()))
                            .size(12.0)
                            .color(p.muted),
                    );
                }
            });
        });
        // Columns use a "justified" layout; switch to a plain one so wrapped text isn't stretched.
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.add(egui::Label::new(RichText::new(&t.title).size(14.5)).wrap());
        });
        if !t.tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for tag in &t.tags {
                    theme::chip(ui, p, tag);
                }
            });
        }
    });
    let resp = ui.interact(
        inner.response.rect,
        egui::Id::unique(("hubba-task-card", t.id)),
        Sense::click_and_drag(),
    );
    resp.dnd_set_drag_payload(t.id);
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // A small "ghost" of the card follows the mouse while dragging.
        if let Some(pos) = ui.ctx().pointer_interact_pos() {
            egui::Area::new(egui::Id::unique("hubba-task-drag-ghost"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos + egui::vec2(12.0, 8.0))
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    theme::card(p, true).show(ui, |ui| {
                        ui.set_max_width(240.0);
                        ui.label(RichText::new(format!("{}  {}", t.key(), t.title)).size(13.0));
                    });
                });
        }
    } else if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.add_space(2.0);
    resp.clicked()
}

fn detail_panel(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(id) = plugin.ui.selected else { return };
    let Some(task) = plugin.board().get(id).cloned() else {
        return;
    };

    let typing = ui.ctx().memory(|m| m.focused().is_some());
    if plugin.ui.draft.id != Some(id) || (plugin.ui.external_change && !typing) {
        plugin.ui.draft.load(&task);
        plugin.ui.external_change = false;
    }
    let conflict = plugin.board().has_conflict(&task);
    let draft = &mut plugin.ui.draft;
    let store = &mut plugin.store;
    let open_conflict = &mut plugin.ui.conflict;

    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(task.key()).monospace().color(p.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("✕").on_hover_text("Close").clicked() {
                        plugin.ui.selected = None;
                    }
                });
            });

            if conflict {
                Frame::new()
                    .stroke(Stroke::new(1.0, p.warning))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("⚠ Changed on two devices at the same time")
                                .color(p.warning)
                                .strong(),
                        );
                        ui.label(
                            RichText::new("The newest version is shown. Compare and choose:")
                                .color(p.muted),
                        );
                        if ui.button("Compare versions…").clicked() {
                            *open_conflict = Some(id);
                        }
                    });
                ui.add_space(8.0);
            }

            let title = ui.add(
                // Multiline so long titles wrap; Enter doesn't add a line break.
                TextEdit::multiline(&mut draft.title)
                    .desired_rows(1)
                    .return_key(None)
                    .font(egui::FontId::proportional(19.0))
                    .frame(Frame::NONE)
                    .desired_width(f32::INFINITY),
            );
            if title.changed() && !draft.title.trim().is_empty() {
                let v = draft.title.replace('\n', " ").trim().to_owned();
                store.update(|b| {
                    b.get_mut(id).map(|t| {
                        t.title = v;
                        t.touch();
                    })
                });
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for s in Status::ALL {
                    let on = task.status == s;
                    let btn = egui::Button::new(RichText::new(s.label()).color(if on {
                        Color32::WHITE
                    } else {
                        p.text
                    }))
                    .fill(if on {
                        status_color(p, s)
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::new(
                        1.0,
                        if on { status_color(p, s) } else { p.line },
                    ))
                    .corner_radius(CornerRadius::same(99));
                    if ui.add(btn).clicked() && !on {
                        store.update(|b| {
                            b.get_mut(id).map(|t| {
                                t.status = s;
                                t.touch();
                            })
                        });
                    }
                }
            });

            ui.add_space(8.0);
            egui::Grid::new("task-fields")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Priority").color(p.muted));
                    let mut pr = task.priority;
                    egui::ComboBox::from_id_salt("task-priority")
                        .selected_text(pr.label())
                        .show_ui(ui, |ui| {
                            for x in Priority::ALL {
                                ui.selectable_value(&mut pr, x, x.label());
                            }
                        });
                    if pr != task.priority {
                        store.update(|b| {
                            b.get_mut(id).map(|t| {
                                t.priority = pr;
                                t.touch();
                            })
                        });
                    }
                    ui.end_row();

                    ui.label(RichText::new("Tags").color(p.muted));
                    let tags = ui.add(
                        TextEdit::singleline(&mut draft.tags)
                            .hint_text("rust, ui, agent")
                            .desired_width(f32::INFINITY),
                    );
                    if tags.changed() {
                        let v = parse_tags(&draft.tags);
                        store.update(|b| {
                            b.get_mut(id).map(|t| {
                                t.tags = v;
                                t.touch();
                            })
                        });
                    }
                    ui.end_row();
                });

            ui.add_space(12.0);
            theme::section_label(ui, p, "Description");
            let desc = ui.add(
                TextEdit::multiline(&mut draft.description)
                    .hint_text("What needs to be done? Links, acceptance criteria…")
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            );
            if desc.changed() {
                let v = draft.description.clone();
                store.update(|b| {
                    b.get_mut(id).map(|t| {
                        t.description = v;
                        t.touch();
                    })
                });
            }

            ui.add_space(12.0);
            theme::section_label(ui, p, &format!("Notes ({})", task.notes.len()));
            for n in task.notes.iter().rev() {
                note_view(ui, p, n);
            }
            let note = ui.add(
                TextEdit::multiline(&mut draft.new_note)
                    .hint_text("Write a note… (Ctrl+Enter to add)")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            let ctrl_enter =
                note.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
            if (ui.button("Add note").clicked() || ctrl_enter) && !draft.new_note.trim().is_empty()
            {
                let text = std::mem::take(&mut draft.new_note).trim().to_owned();
                store.update(|b| {
                    b.get_mut(id).map(|t| {
                        t.notes.push(Note {
                            at: now_unix(),
                            author: "me".into(),
                            text,
                        });
                        t.touch();
                    })
                });
            }

            ui.add_space(16.0);
            ui.label(
                RichText::new(format!(
                    "Created {} · updated {}",
                    relative(task.created_at),
                    relative(task.updated_at)
                ))
                .size(12.0)
                .color(p.muted),
            );
            ui.add_space(8.0);
            if plugin.ui.confirm_delete {
                ui.horizontal(|ui| {
                    ui.label("Delete this task?");
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Delete").color(Color32::WHITE))
                                .fill(p.warning),
                        )
                        .clicked()
                    {
                        store.update(|b| b.remove(id));
                        plugin.ui.selected = None;
                        plugin.ui.confirm_delete = false;
                    }
                    if ui.button("Cancel").clicked() {
                        plugin.ui.confirm_delete = false;
                    }
                });
            } else if ui
                .add(egui::Button::new(RichText::new("Delete task").color(p.warning)).frame(false))
                .clicked()
            {
                plugin.ui.confirm_delete = true;
            }
        });
}

fn note_view(ui: &mut egui::Ui, p: &Palette, n: &Note) {
    Frame::new()
        .fill(p.column)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let who = if n.author == "me" {
                "You".to_owned()
            } else {
                n.author.clone()
            };
            ui.label(
                RichText::new(format!("{who} · {}", relative(n.at)))
                    .size(12.0)
                    .color(p.muted),
            );
            ui.add(egui::Label::new(&n.text).wrap());
        });
    ui.add_space(4.0);
}
