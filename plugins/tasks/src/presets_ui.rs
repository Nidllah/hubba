//! The "Tag presets" window (T-174): sets of tags a new board can start with, shared by
//! all boards. Opens on top of Board settings, from "+ From a preset" → "Edit presets…".

use hubba_core::edit::{self, Left};
use hubba_core::egui::{self, Align, Layout, RichText};
use hubba_core::theme::{self, FilledButton, ThemedText};

use crate::model::tag_key;
use crate::TasksPlugin;

const WIDTH: f32 = 440.0;

/// Draw the window if it is open.
pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &theme::Palette) {
    if !plugin.ui.presets_open {
        return;
    }
    // Esc in a field only leaves the field. Asked before drawing.
    let typing = edit::typing(ui.ctx());
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("hubba-tasks-tag-presets"))
        .frame(crate::board_ui::modal_frame(p))
        .show(ui.ctx(), |ui| {
            ui.set_width(WIDTH);
            ui.label(
                RichText::new("Tag presets")
                    .size(p.size.dialog)
                    .title(p)
                    .color(p.text),
            );
            ui.label(
                RichText::new("Shared by all boards. A board keeps its own copy.")
                    .size(p.size.note)
                    .color(p.muted),
            );
            ui.add_space(12.0);
            // Many presets scroll, so "Done" is always in view.
            egui::ScrollArea::vertical()
                .max_height((ui.ctx().content_rect().height() - 220.0).max(160.0))
                .show(ui, |ui| presets(plugin, ui, p));
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = crate::board_ui::done_button(ui, p);
            });
        });
    if close || (!typing && modal.should_close()) {
        plugin.ui.presets_open = false;
        plugin.ui.preset_rename = None;
        plugin.ui.confirm_preset_delete = None;
        plugin.ui.preset_error = None;
    }
}

/// The presets themselves. Click one to see and change
/// its tags; ✎ renames it, ✕ deletes it (boards made from it keep their tags).
fn presets(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &theme::Palette) {
    let list = plugin.board().presets();
    let mut save: Option<(String, String, Vec<String>)> = None;
    let mut delete = None;
    for preset in &list {
        let open = plugin
            .ui
            .preset_open
            .as_deref()
            .is_some_and(|o| tag_key(o) == tag_key(&preset.name));
        egui::Frame::new()
            .fill(p.column)
            .stroke(egui::Stroke::new(1.0, p.line))
            .corner_radius(p.corner.button)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let renaming = plugin
                        .ui
                        .preset_rename
                        .as_mut()
                        .filter(|(o, _)| tag_key(o) == tag_key(&preset.name));
                    if let Some((old, new)) = renaming {
                        let e = ui.add(egui::TextEdit::singleline(new).desired_width(160.0));
                        if !e.has_focus() && !e.lost_focus() {
                            e.request_focus();
                        }
                        if let Some(how) = edit::left(&e) {
                            let unchanged = tag_key(new).is_empty() || new.trim() == old;
                            if how != Left::Esc && !unchanged {
                                save = Some((old.clone(), new.clone(), preset.tags.clone()));
                            }
                            plugin.ui.preset_rename = None;
                        }
                    } else {
                        let arrow = if open { "▾" } else { "▸" };
                        let head = theme::text_button(
                            ui,
                            &format!("{arrow}  {}", preset.name),
                            p.size.row,
                            theme::Tone::Quiet,
                        )
                        .on_hover_text(if open {
                            "Fold"
                        } else {
                            "Show its tags"
                        });
                        if head.clicked() {
                            plugin.ui.preset_open = (!open).then(|| preset.name.clone());
                        }
                        ui.label(
                            RichText::new(match preset.tags.len() {
                                1 => "1 tag".to_owned(),
                                n => format!("{n} tags"),
                            })
                            .size(p.size.small)
                            .color(p.muted),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let asking = plugin
                            .ui
                            .confirm_preset_delete
                            .as_deref()
                            .is_some_and(|c| tag_key(c) == tag_key(&preset.name));
                        if asking {
                            if ui.button("Cancel").clicked() {
                                plugin.ui.confirm_preset_delete = None;
                            }
                            let btn = egui::Button::new(RichText::new("Delete").color(p.on_fill))
                                .filled(p, p.warning);
                            if ui.add(btn).clicked() {
                                delete = Some(preset.name.clone());
                            }
                            ui.label(RichText::new("Delete this preset?").size(p.size.note));
                        } else {
                            if theme::text_button(ui, "✕", p.size.item, theme::Tone::Remove)
                                .on_hover_text("Delete this preset (boards keep their tags)")
                                .clicked()
                            {
                                plugin.ui.confirm_preset_delete = Some(preset.name.clone());
                            }
                            if theme::text_button(ui, "✎", p.size.body, theme::Tone::Quiet)
                                .on_hover_text("Rename")
                                .clicked()
                            {
                                plugin.ui.preset_rename =
                                    Some((preset.name.clone(), preset.name.clone()));
                            }
                        }
                    });
                });
                if open {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for tag in &preset.tags {
                            let color = plugin.board().tag_color(tag);
                            let text = format!("{tag}  ✕");
                            let r = crate::ui::tag_button(ui, p, &text, color);
                            if r.hovered() {
                                crate::ui::red_cross(ui, p, &r, &text);
                            }
                            if r.on_hover_text("Click to remove").clicked() {
                                let mut tags = preset.tags.clone();
                                tags.retain(|x| tag_key(x) != tag_key(tag));
                                save = Some((preset.name.clone(), preset.name.clone(), tags));
                            }
                        }
                        let e = ui.add(
                            egui::TextEdit::singleline(&mut plugin.ui.preset_new_tag)
                                .hint_text("+ Add")
                                .desired_width(90.0),
                        );
                        if let Some(how) = edit::left(&e) {
                            let typed = std::mem::take(&mut plugin.ui.preset_new_tag);
                            let new = crate::model::parse_tags(&typed);
                            if how != Left::Esc && !new.is_empty() {
                                let mut tags = preset.tags.clone();
                                tags.extend(new);
                                save = Some((preset.name.clone(), preset.name.clone(), tags));
                            }
                            if how == Left::Enter {
                                e.request_focus();
                            }
                        }
                    });
                }
            });
        ui.add_space(6.0);
    }
    ui.horizontal(|ui| {
        let e = ui.add(
            egui::TextEdit::singleline(&mut plugin.ui.new_preset)
                .hint_text("+ New preset")
                .desired_width(160.0),
        );
        if e.changed() {
            plugin.ui.preset_error = None;
        }
        if let Some(how) = edit::left(&e) {
            let name = std::mem::take(&mut plugin.ui.new_preset);
            if how != Left::Esc && !name.trim().is_empty() {
                match plugin.store.update(|b| b.save_preset(None, &name, &[])) {
                    Ok(n) => plugin.ui.preset_open = Some(n),
                    Err(e) => plugin.ui.preset_error = Some(e),
                }
            }
        }
        if let Some(e) = &plugin.ui.preset_error {
            ui.label(RichText::new(e).size(p.size.small).color(p.warning));
        }
    });
    if let Some((old, name, tags)) = save {
        match plugin
            .store
            .update(|b| b.save_preset(Some(&old), &name, &tags))
        {
            Ok(n) => {
                if plugin
                    .ui
                    .preset_open
                    .as_deref()
                    .is_some_and(|o| tag_key(o) == tag_key(&old))
                {
                    plugin.ui.preset_open = Some(n);
                }
                plugin.ui.preset_error = None;
            }
            Err(e) => plugin.ui.preset_error = Some(e),
        }
    }
    if let Some(name) = delete {
        plugin.store.update(|b| b.delete_preset(&name));
        plugin.ui.confirm_preset_delete = None;
    }
}
