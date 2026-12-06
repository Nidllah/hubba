//! The Tasks section on the Settings page: every tag with its colour, ✎ to rename it
//! and ✕ to delete it.

use hubba_core::egui::{self, Color32, RichText};
use hubba_core::theme;

use crate::model::tag_key;
use crate::ui::TagRename;
use crate::TasksPlugin;

pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    ui.label(
        RichText::new(
            "Tags get a colour automatically (issue red, feature blue); pick \
             another here or by right-clicking a tag on the board.",
        )
        .color(p.muted),
    );
    ui.add_space(4.0);
    let tags = plugin.board().tags();
    if tags.is_empty() {
        ui.label(RichText::new("No tags yet.").color(p.muted));
        return;
    }
    let mut change = None;
    let mut delete = None;
    let mut rename = None;
    let board = plugin.store.get();
    let confirm = &mut plugin.ui.confirm_tag_delete;
    let renaming = &mut plugin.ui.tag_rename;
    egui::Grid::new("tasks-tag-colors")
        .num_columns(4)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for t in &tags {
                let editing = renaming
                    .as_mut()
                    .filter(|r| tag_key(&r.old) == tag_key(&t.name));
                if let Some(r) = editing {
                    let mut cancel = false;
                    ui.vertical(|ui| {
                        let e = ui.add_enabled(
                            !r.ask_join,
                            egui::TextEdit::singleline(&mut r.new).desired_width(140.0),
                        );
                        if std::mem::take(&mut r.focus) {
                            e.request_focus();
                        }
                        if e.changed() {
                            r.error = None;
                        }
                        if e.lost_focus() && !r.ask_join {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                if board.rename_merges(&r.old, &r.new) {
                                    r.ask_join = true;
                                } else {
                                    rename = Some((r.old.clone(), r.new.clone()));
                                }
                            } else {
                                cancel = true;
                            }
                        }
                        if let Some(e) = &r.error {
                            ui.label(RichText::new(e).size(12.0).color(p.warning));
                        }
                    });
                    if cancel {
                        *renaming = None;
                    }
                } else {
                    crate::ui::tag_chip(ui, &p, &t.name, t.color, false);
                }
                ui.label(
                    RichText::new(if t.count == 1 {
                        "1 task".to_owned()
                    } else {
                        format!("{} tasks", t.count)
                    })
                    .size(12.0)
                    .color(p.muted),
                );
                ui.push_id(tag_key(&t.name), |ui| {
                    if let Some(c) = crate::ui::color_picker(ui, &p, t.color, t.custom) {
                        change = Some((t.name.clone(), c));
                    }
                });
                ui.push_id(("delete", tag_key(&t.name)), |ui| {
                    let asking = confirm
                        .as_deref()
                        .is_some_and(|c| tag_key(c) == tag_key(&t.name));
                    let joining = renaming
                        .as_ref()
                        .filter(|r| r.ask_join && tag_key(&r.old) == tag_key(&t.name));
                    if let Some(r) = joining {
                        let (old, new) = (r.old.clone(), r.new.clone());
                        ui.horizontal(|ui| {
                            ui.label(format!("“{}” already exists. Join them?", new.trim()));
                            let btn =
                                egui::Button::new(RichText::new("Join").color(Color32::WHITE))
                                    .fill(p.accent);
                            if ui.add(btn).clicked() {
                                rename = Some((old, new));
                            }
                            if ui.button("Cancel").clicked() {
                                *renaming = None;
                            }
                        });
                    } else if asking {
                        ui.horizontal(|ui| {
                            let n = if t.count == 1 {
                                "1 task".to_owned()
                            } else {
                                format!("{} tasks", t.count)
                            };
                            ui.label(format!("Remove from {n}?"));
                            let btn =
                                egui::Button::new(RichText::new("Remove").color(Color32::WHITE))
                                    .fill(p.warning);
                            if ui.add(btn).clicked() {
                                delete = Some(t.name.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                *confirm = None;
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("✎").color(p.muted))
                                        .frame(false),
                                )
                                .on_hover_text("Rename this tag (on every task)")
                                .clicked()
                            {
                                *confirm = None;
                                *renaming = Some(TagRename {
                                    old: t.name.clone(),
                                    new: t.name.clone(),
                                    ask_join: false,
                                    error: None,
                                    focus: true,
                                });
                            }
                            // A board's tag goes with the board (T-59), not here.
                            if ui
                                .add_enabled(
                                    !board.is_board(&t.name),
                                    egui::Button::new(RichText::new("✕").color(p.muted))
                                        .frame(false),
                                )
                                .on_hover_text("Delete this tag (removes it from every task)")
                                .on_disabled_hover_text(
                                    "This tag is a board. Remove the board in the Tasks \
                                     board menu instead.",
                                )
                                .clicked()
                            {
                                *confirm = Some(t.name.clone());
                            }
                        });
                    }
                });
                ui.end_row();
            }
        });
    if let Some((tag, c)) = change {
        plugin.store.update(|b| b.set_tag_color(&tag, c));
    }
    if let Some((old, new)) = rename {
        match plugin.rename_tag(&old, &new) {
            Ok(_) => plugin.ui.tag_rename = None,
            Err(e) => {
                if let Some(r) = &mut plugin.ui.tag_rename {
                    r.error = Some(e);
                    r.ask_join = false;
                    r.focus = true;
                }
            }
        }
    }
    if let Some(tag) = delete {
        crate::safety_ui::tag_removed(plugin, ui.ctx(), &tag);
        plugin.ui.confirm_tag_delete = None;
    }
    crate::safety_ui::show(plugin, ui, &p);
}
