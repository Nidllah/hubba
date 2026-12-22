//! The Tasks section on the Settings page ("Tags", T-143): pick a board at the top and
//! see its tags, most used first. Click a tag's name to rename it, the colour box to
//! pick a colour, ✕ to take it off the board. Below: the tag presets new boards can
//! start with ([`presets`]).

use hubba_core::edit::{self, Left};
use hubba_core::egui::{self, Color32, RichText};
use hubba_core::theme;

use crate::model::tag_key;
use crate::ui::TagRename;
use crate::TasksPlugin;

pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    let Some(board_name) = board_choice(plugin, ui, &p) else {
        ui.label(RichText::new("No boards yet.").color(p.muted));
        return;
    };
    ui.add_space(6.0);
    let tags = plugin.board().board_tags(&board_name);
    if tags.is_empty() {
        ui.label(RichText::new("No tags on this board yet.").color(p.muted));
    }
    let mut change = None;
    let mut delete = None;
    let mut rename = None;
    // Renamed by a click elsewhere: don't bring the field back if it fails.
    let mut away = false;
    let board = plugin.store.get();
    let confirm = &mut plugin.ui.confirm_tag_delete;
    let renaming = &mut plugin.ui.tag_rename;
    egui::Grid::new("tasks-tag-colors")
        .num_columns(3)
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
                        let same = tag_key(&r.new).is_empty() || r.new.trim() == r.old;
                        match edit::left(&e).filter(|_| !r.ask_join) {
                            None => {}
                            Some(Left::Esc) => cancel = true,
                            Some(_) if same => cancel = true,
                            Some(_) if board_merges(board, &board_name, &r.old, &r.new) => {
                                r.ask_join = true;
                            }
                            Some(how) => {
                                rename = Some((r.old.clone(), r.new.clone()));
                                away = how == Left::Away;
                            }
                        }
                        if let Some(e) = &r.error {
                            ui.label(RichText::new(e).size(12.0).color(p.warning));
                        }
                    });
                    if cancel {
                        *renaming = None;
                    }
                } else if crate::ui::tag_chip_editable(ui, &p, &t.name, t.color)
                    .on_hover_text("Click to rename (on this board)")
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
                ui.push_id(tag_key(&t.name), |ui| {
                    let b = theme::swatch_button(ui, crate::ui::rgb(t.color), None, None)
                        .on_hover_text(
                            "Pick a colour (also by right-clicking the tag on the board)",
                        );
                    egui::Popup::menu(&b).show(|ui| {
                        ui.spacing_mut().button_padding = egui::vec2(6.0, 4.0);
                        if let Some(c) = crate::ui::color_picker(ui, &p, t.color, t.custom) {
                            change = Some((t.name.clone(), c));
                            ui.close();
                        }
                    });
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
                            ui.label(match t.count {
                                0 => "Remove from this board?".to_owned(),
                                1 => "Remove from 1 task?".to_owned(),
                                n => format!("Remove from {n} tasks?"),
                            });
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
                            ui.allocate_ui_with_layout(
                                egui::vec2(74.0, 18.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_width(74.0);
                                    ui.label(
                                        RichText::new(uses(t.count)).size(12.0).color(p.muted),
                                    );
                                },
                            );
                            if theme::text_button(ui, "✕", 14.0, theme::Tone::Remove)
                                .on_hover_text("Take this tag off the board (and its tasks)")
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
    add_tag_field(plugin, ui, &p, &board_name);
    if let Some((old, new)) = rename {
        match plugin.rename_board_tag(&board_name, &old, &new) {
            Ok(_) => plugin.ui.tag_rename = None,
            Err(e) if away => {
                plugin.ui.tag_rename = None;
                plugin.ui.board_tag_error = Some(e);
            }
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
        crate::safety_ui::board_tag_removed(plugin, ui.ctx(), &board_name, &tag);
        plugin.ui.confirm_tag_delete = None;
    }
    ui.add_space(16.0);
    presets(plugin, ui, &p);
    crate::board_ui::show(plugin, ui, &p);
    crate::safety_ui::show(plugin, ui, &p);
}

/// "12 tasks", or "not used yet".
fn uses(n: usize) -> String {
    match n {
        0 => "not used yet".to_owned(),
        1 => "1 task".to_owned(),
        n => format!("{n} tasks"),
    }
}

/// Would renaming `old` to `new` on `board` join it with a tag the board already has?
fn board_merges(b: &crate::model::Board, board: &str, old: &str, new: &str) -> bool {
    let (fk, nk) = (tag_key(old), tag_key(new));
    fk != nk && !nk.is_empty() && b.board_tags(board).iter().any(|t| tag_key(&t.name) == nk)
}

/// "Board: [hubba ▾]" at the top: whose tags are shown. Starts on the open board.
/// Returns the chosen board's name.
fn board_choice(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &theme::Palette) -> Option<String> {
    let boards: Vec<String> = plugin
        .board()
        .board_list()
        .iter()
        .map(|b| b.name.clone())
        .collect();
    let chosen = plugin
        .ui
        .settings_board
        .clone()
        .or_else(|| plugin.view.get().board.clone())
        .and_then(|c| boards.iter().find(|b| tag_key(b) == tag_key(&c)).cloned())
        .or_else(|| boards.first().cloned())?;
    let mut pick = chosen.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Board").color(p.muted));
        egui::ComboBox::from_id_salt("hubba-tasks-settings-board")
            .selected_text(RichText::new(&pick).strong())
            .width(180.0)
            .show_ui(ui, |ui| {
                for b in &boards {
                    ui.selectable_value(&mut pick, b.clone(), b);
                }
            })
            .response
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if theme::text_button(ui, "⚙ Board settings…", 12.5, theme::Tone::Link)
            .on_hover_text("This board's name, tags, and whether your AI can see it")
            .clicked()
        {
            plugin.ui.board_settings = Some(crate::board_ui::BoardSettings::new(&pick));
        }
    });
    ui.label(
        RichText::new("Most used first. A colour is the same on every board.")
            .size(12.0)
            .color(p.muted),
    );
    if pick != chosen {
        plugin.ui.settings_board = Some(pick.clone());
        plugin.ui.tag_rename = None;
        plugin.ui.confirm_tag_delete = None;
    }
    Some(pick)
}

/// "+ Add tag" under the list: gives the board a tag before any task has it.
fn add_tag_field(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &theme::Palette, board: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let e = ui.add(
            egui::TextEdit::singleline(&mut plugin.ui.new_board_tag)
                .hint_text("+ Add tag")
                .desired_width(140.0),
        );
        if e.changed() {
            plugin.ui.board_tag_error = None;
        }
        if let Some(how) = edit::left(&e) {
            let tag = std::mem::take(&mut plugin.ui.new_board_tag);
            if how != Left::Esc && !tag.trim().is_empty() {
                let board = board.to_owned();
                if let Err(e) = plugin.store.update(|b| b.add_board_tag(&board, &tag)) {
                    plugin.ui.board_tag_error = Some(e);
                }
            }
        }
        if let Some(e) = &plugin.ui.board_tag_error {
            ui.label(RichText::new(e).size(12.0).color(p.warning));
        }
    });
}

/// "Tag presets": sets of tags a new board can start with. Click one to see and change
/// its tags; ✎ renames it, ✕ deletes it (boards made from it keep their tags).
fn presets(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &theme::Palette) {
    ui.label(
        RichText::new("Tag presets")
            .size(14.0)
            .strong()
            .color(p.text),
    );
    ui.label(
        RichText::new(
            "Ready-made sets of tags to start a new board with. A board keeps its own copy.",
        )
        .size(12.0)
        .color(p.muted),
    );
    ui.add_space(6.0);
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
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().min(520.0));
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
                            13.5,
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
                            .size(12.0)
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
                            let btn =
                                egui::Button::new(RichText::new("Delete").color(Color32::WHITE))
                                    .fill(p.warning);
                            if ui.add(btn).clicked() {
                                delete = Some(preset.name.clone());
                            }
                            ui.label(RichText::new("Delete this preset?").size(12.5));
                        } else {
                            if theme::text_button(ui, "✕", 14.0, theme::Tone::Remove)
                                .on_hover_text("Delete this preset (boards keep their tags)")
                                .clicked()
                            {
                                plugin.ui.confirm_preset_delete = Some(preset.name.clone());
                            }
                            if theme::text_button(ui, "✎", 13.0, theme::Tone::Quiet)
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
                                crate::ui::red_cross(ui, &r, &text);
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
            ui.label(RichText::new(e).size(12.0).color(p.warning));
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
