//! The Tasks section on the Settings page: every tag with its colour, and ✕ to delete it.

use hubba_core::egui::{self, Color32, RichText};
use hubba_core::theme;

use crate::model::tag_key;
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
    let confirm = &mut plugin.ui.confirm_tag_delete;
    egui::Grid::new("tasks-tag-colors")
        .num_columns(4)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for t in &tags {
                crate::ui::tag_chip(ui, &p, &t.name, t.color, false);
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
                    if asking {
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
                    } else if ui
                        .add(egui::Button::new(RichText::new("✕").color(p.muted)).frame(false))
                        .on_hover_text("Delete this tag (removes it from every task)")
                        .clicked()
                    {
                        *confirm = Some(t.name.clone());
                    }
                });
                ui.end_row();
            }
        });
    if let Some((tag, c)) = change {
        plugin.store.update(|b| b.set_tag_color(&tag, c));
    }
    if let Some(tag) = delete {
        crate::safety_ui::tag_removed(plugin, ui.ctx(), &tag);
        plugin.ui.confirm_tag_delete = None;
    }
    crate::safety_ui::show(plugin, ui, &p);
}
