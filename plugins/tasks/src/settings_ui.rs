//! The Tasks section on the Settings page: every tag with its colour.

use hubba_core::egui::{self, RichText};
use hubba_core::theme;

use crate::model::tag_key;
use crate::TasksPlugin;

pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    ui.label(
        RichText::new(
            "Tag colours. Tags get a colour automatically (issue red, feature blue); pick \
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
    egui::Grid::new("tasks-tag-colors")
        .num_columns(3)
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
                ui.end_row();
            }
        });
    if let Some((tag, c)) = change {
        plugin.store.update(|b| b.set_tag_color(&tag, c));
    }
}
