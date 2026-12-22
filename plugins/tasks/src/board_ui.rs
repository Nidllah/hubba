//! The two board windows (T-144): "New board" (a name, what tags it starts with, and
//! who works on it) and "Board settings" (its name, its tags, who works on it, and
//! deleting it). Board settings opens from the "···" next to the board's name and from
//! Settings → Tags.

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, Align, Color32, CornerRadius, Frame, Key, Layout, Margin, RichText, Sense, Stroke,
};
use hubba_core::theme::{self, Palette};

use crate::archive_ui;
use crate::model::tag_key;
use crate::TasksPlugin;

/// The "New board" window while it is open.
#[derive(Default)]
pub struct NewBoard {
    name: String,
    /// The start of its tasks' keys ("WEB" for WEB-1, WEB-2…). Follows the name until
    /// the person changes it.
    prefix: String,
    prefix_edited: bool,
    /// The presets picked (by name); more than one adds them all.
    presets: Vec<String>,
    /// "Copy a board" is picked, from this board.
    copy_from: Option<String>,
    private: bool,
    error: Option<String>,
    focus: bool,
}

impl NewBoard {
    /// Starts with the first preset picked (Development, unless the person changed it).
    pub fn new(first_preset: Option<String>) -> Self {
        Self {
            presets: first_preset.into_iter().collect(),
            focus: true,
            ..Self::default()
        }
    }
}

/// The "Board settings" window while it is open.
pub struct BoardSettings {
    /// The board, as it was called when the window opened (follows renames).
    board: String,
    name: String,
    new_tag: String,
    error: Option<String>,
}

impl BoardSettings {
    pub fn new(board: &str) -> Self {
        Self {
            board: board.to_owned(),
            name: board.to_owned(),
            new_tag: String::new(),
            error: None,
        }
    }
}

/// A box that can be picked, with a title and a muted line under it. Returns true when
/// clicked. Picked boxes get the accent border; every box lights up on hover.
fn tile(ui: &mut egui::Ui, p: &Palette, on: bool, title: &str, sub: &str, width: f32) -> bool {
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let fill = if on {
        p.accent.gamma_multiply(0.14)
    } else if hovered {
        p.chip
    } else {
        p.column
    };
    let stroke = if on {
        Stroke::new(1.5, p.accent)
    } else if hovered {
        Stroke::new(1.0, p.muted)
    } else {
        Stroke::new(1.0, p.line)
    };
    let r = Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.set_min_height(46.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).strong().color(p.text));
                ui.add(egui::Label::new(RichText::new(sub).size(11.5).color(p.muted)).wrap());
            });
        })
        .response;
    ui.interact(r.rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// "Who works here": You + AI, or Private. Returns the new choice when one is clicked.
fn who_works_here(ui: &mut egui::Ui, p: &Palette, private: bool, width: f32) -> Option<bool> {
    let w = (width - 8.0) / 2.0 - 20.0;
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if tile(
            ui,
            p,
            !private,
            "🤝 You + AI",
            "Your AI can read and update tasks here",
            w,
        ) {
            pick = Some(false);
        }
        if tile(
            ui,
            p,
            private,
            "🔒 Private",
            "Only you. Your AI can't see this board",
            w,
        ) {
            pick = Some(true);
        }
    });
    pick
}

fn label(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(10.5).color(p.muted));
}

fn modal_frame(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(20))
}

/// Draw whichever board window is open. Call once per frame from the page.
pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    if plugin.ui.new_board.is_some() {
        new_board(plugin, ui, p);
    }
    if plugin.ui.board_settings.is_some() {
        board_settings(plugin, ui, p);
    }
}

const WIDTH: f32 = 520.0;
/// The "Task key" field next to the name in "New board".
const KEY_W: f32 = 96.0;

fn new_board(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let presets = plugin.board().presets();
    let data = plugin.store.get();
    let boards: Vec<String> = plugin
        .board()
        .board_list()
        .iter()
        .map(|b| b.name.clone())
        .collect();
    let Some(st) = plugin.ui.new_board.as_mut() else {
        return;
    };
    let mut create = false;
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("hubba-tasks-new-board"))
        .frame(modal_frame(p))
        .show(ui.ctx(), |ui| {
            ui.set_width(WIDTH);
            ui.label(RichText::new("New board").size(17.0).strong().color(p.text));
            ui.label(
                RichText::new("A separate workspace, e.g. one per project.")
                    .size(12.5)
                    .color(p.muted),
            );
            ui.add_space(12.0);
            // The name, and next to it the start of its tasks' keys (T-158).
            let mut enter = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.vertical(|ui| {
                    ui.set_width(WIDTH - KEY_W - 10.0);
                    label(ui, p, "NAME");
                    let e = ui.add(
                        egui::TextEdit::singleline(&mut st.name)
                            .hint_text("e.g. the project's name")
                            .background_color(p.column)
                            .desired_width(f32::INFINITY)
                            .margin(egui::vec2(8.0, 6.0)),
                    );
                    if std::mem::take(&mut st.focus) {
                        e.request_focus();
                    }
                    if e.changed() {
                        st.error = None;
                        if !st.prefix_edited {
                            st.prefix = if st.name.trim().is_empty() {
                                String::new()
                            } else {
                                data.suggest_prefix(&st.name)
                            };
                        }
                    }
                    enter |= e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
                ui.vertical(|ui| {
                    ui.set_width(KEY_W);
                    label(ui, p, "TASK KEY");
                    let e = ui
                        .add(
                            egui::TextEdit::singleline(&mut st.prefix)
                                .hint_text("WEB")
                                .char_limit(crate::keys::MAX_PREFIX)
                                .font(egui::TextStyle::Monospace)
                                .background_color(p.column)
                                .desired_width(f32::INFINITY)
                                .margin(egui::vec2(8.0, 6.0)),
                        )
                        .on_hover_text(
                            "Tasks on this board are numbered with it, e.g. WEB-1, WEB-2",
                        );
                    if e.changed() {
                        st.prefix = st.prefix.to_ascii_uppercase();
                        st.prefix_edited = true;
                        st.error = None;
                    }
                    enter |= e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
            });
            if enter {
                create = true;
            }
            let key_problem = (!st.prefix.trim().is_empty())
                .then(|| match crate::keys::clean_prefix(&st.prefix) {
                    Err(e) => Some(e),
                    Ok(x) if data.prefix_taken(&x, &st.name) => {
                        Some(format!("another board already uses {x}: pick another one"))
                    }
                    Ok(_) => None,
                })
                .flatten();
            if let Some(err) = st.error.as_ref().or(key_problem.as_ref()) {
                ui.label(RichText::new(err).size(12.0).color(p.warning));
            } else if !st.prefix.trim().is_empty() {
                let x = st.prefix.trim();
                ui.label(
                    RichText::new(format!("Tasks here are numbered {x}-1, {x}-2, {x}-3 …"))
                        .size(12.0)
                        .color(p.muted),
                );
            }
            ui.add_space(12.0);
            label(ui, p, "START WITH TAGS · PICK ONE OR MORE");
            // Presets, "Copy a board" and "No tags", four to a row.
            let mut cells: Vec<(String, String, bool)> = presets
                .iter()
                .map(|preset| {
                    let on = st
                        .presets
                        .iter()
                        .any(|x| tag_key(x) == tag_key(&preset.name));
                    let sub = if preset.tags.is_empty() {
                        "no tags yet".to_owned()
                    } else {
                        preset.tags.join(", ")
                    };
                    (preset.name.clone(), sub, on)
                })
                .collect();
            cells.push((
                "Copy a board".to_owned(),
                match &st.copy_from {
                    Some(b) => format!("same tags as {b}"),
                    None => "same tags as another board".to_owned(),
                },
                st.copy_from.is_some(),
            ));
            cells.push((
                "No tags".to_owned(),
                "start empty".to_owned(),
                st.presets.is_empty() && st.copy_from.is_none(),
            ));
            let per_row = 4.min(cells.len());
            let w = (WIDTH - 8.0 * (per_row as f32 - 1.0)) / per_row as f32 - 20.0;
            let mut clicked = None;
            for (r, row) in cells.chunks(per_row).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (i, (title, sub, on)) in row.iter().enumerate() {
                        if tile(ui, p, *on, title, sub, w) {
                            clicked = Some(r * per_row + i);
                        }
                    }
                });
                ui.add_space(4.0);
            }
            match clicked {
                Some(i) if i < presets.len() => {
                    let name = &presets[i].name;
                    if cells[i].2 {
                        st.presets.retain(|x| tag_key(x) != tag_key(name));
                    } else {
                        st.presets.push(name.clone());
                    }
                }
                Some(i) if i == presets.len() => {
                    st.copy_from = if cells[i].2 {
                        None
                    } else {
                        boards.first().cloned()
                    };
                }
                Some(_) => {
                    st.presets.clear();
                    st.copy_from = None;
                }
                None => {}
            }
            if let Some(from) = st.copy_from.clone() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Copy the tags of").size(12.5).color(p.muted));
                    let mut pick = from.clone();
                    egui::ComboBox::from_id_salt("hubba-tasks-copy-board")
                        .selected_text(&pick)
                        .show_ui(ui, |ui| {
                            for b in &boards {
                                ui.selectable_value(&mut pick, b.clone(), b);
                            }
                        });
                    if pick != from {
                        st.copy_from = Some(pick);
                    }
                });
            }
            ui.add_space(12.0);
            label(ui, p, "WHO WORKS HERE");
            if let Some(private) = who_works_here(ui, p, st.private, WIDTH) {
                st.private = private;
            }
            ui.label(
                RichText::new("You can change this and add single tags later in Board settings.")
                    .size(12.0)
                    .color(p.muted),
            );
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ok = !st.name.trim().is_empty() && key_problem.is_none();
                let b = egui::Button::new(RichText::new("Create board").color(Color32::WHITE))
                    .fill(if ok {
                        p.accent
                    } else {
                        p.accent.gamma_multiply(0.4)
                    })
                    .corner_radius(CornerRadius::same(8));
                if ui
                    .add_enabled(ok, b)
                    .on_disabled_hover_text(if st.name.trim().is_empty() {
                        "Give it a name first"
                    } else {
                        "Pick another task key first"
                    })
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    create = true;
                }
                if ui
                    .add(egui::Button::new("Cancel").corner_radius(CornerRadius::same(8)))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    close = true;
                }
            });
        });
    if modal.should_close() {
        close = true;
    }
    if create {
        let st = plugin.ui.new_board.as_ref().expect("open");
        let b = plugin.board();
        let mut tags: Vec<String> = Vec::new();
        for name in &st.presets {
            if let Some(preset) = b.find_preset(name) {
                tags.extend(preset.tags);
            }
        }
        if let Some(from) = &st.copy_from {
            tags.extend(b.board_tags(from).into_iter().map(|t| t.name));
        }
        let (name, private) = (st.name.clone(), st.private);
        let prefix = Some(st.prefix.clone()).filter(|x| !x.trim().is_empty());
        match plugin
            .store
            .update(|b| b.create_board_with(&name, &tags, private, prefix.as_deref()))
        {
            Ok(n) => {
                plugin.ui.new_board = None;
                plugin.ui.safety.trash_open = false;
                plugin.ui.archive_open = false;
                plugin.view.update(|v| v.board = Some(n));
            }
            Err(e) => {
                if let Some(st) = plugin.ui.new_board.as_mut() {
                    st.error = Some(e);
                }
            }
        }
    } else if close {
        plugin.ui.new_board = None;
    }
}

fn board_settings(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    let Some(st) = plugin.ui.board_settings.as_ref() else {
        return;
    };
    let Some(def) = plugin.board().find_board(&st.board).cloned() else {
        // Deleted (maybe on another device) while open.
        plugin.ui.board_settings = None;
        return;
    };
    let tags = plugin.board().board_tags(&def.name);
    let presets = plugin.board().presets();
    let count = plugin
        .board()
        .tasks
        .iter()
        .filter(|t| plugin.board().on_board(t, &tag_key(&def.name)))
        .count();
    let last = plugin.board().board_list().len() < 2;
    let days = plugin.board().archive_days(&def.name);
    let st = plugin.ui.board_settings.as_mut().expect("checked above");
    // How the name field was left, and its id.
    let mut name_left = None;
    // Esc left a field, so it doesn't close the window too.
    let mut esc = false;
    let mut close = false;
    let mut remove_tag = None;
    let mut add_tags: Vec<String> = Vec::new();
    let mut private = None;
    let mut new_days = days;
    let mut delete = false;
    let modal = egui::Modal::new(egui::Id::unique("hubba-tasks-board-settings"))
        .frame(modal_frame(p))
        .show(ui.ctx(), |ui| {
            ui.set_width(WIDTH);
            ui.label(RichText::new("Board settings").size(17.0).strong().color(p.text));
            ui.label(
                RichText::new(match count {
                    1 => format!("{} · 1 task", def.name),
                    n => format!("{} · {n} tasks", def.name),
                })
                .size(12.5)
                .color(p.muted),
            );
            ui.add_space(12.0);
            label(ui, p, "NAME");
            let e = ui.add(
                egui::TextEdit::singleline(&mut st.name)
                    .background_color(p.column)
                    .desired_width(f32::INFINITY)
                    .margin(egui::vec2(8.0, 6.0)),
            );
            if e.changed() {
                st.error = None;
            }
            name_left = edit::left(&e).map(|how| (how, e.id));
            if let Some(err) = &st.error {
                ui.label(RichText::new(err).size(12.0).color(p.warning));
            }
            ui.add_space(12.0);
            label(ui, p, "TAGS ON THIS BOARD · MOST USED FIRST");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for t in &tags {
                    let text = format!("{}  ✕", t.name);
                    let r = crate::ui::tag_button(ui, p, &text, t.color);
                    if r.hovered() {
                        crate::ui::red_cross(ui, &r, &text);
                    }
                    let hint = match t.count {
                        0 => "Not used yet. Click to take it off the board".to_owned(),
                        1 => "On 1 task. Click to take it off the board".to_owned(),
                        n => format!("On {n} tasks. Click to take it off the board"),
                    };
                    if r.on_hover_text(hint).clicked() {
                        remove_tag = Some(t.name.clone());
                    }
                }
                let e = ui.add(
                    egui::TextEdit::singleline(&mut st.new_tag)
                        .hint_text("+ Add tag")
                        .desired_width(100.0),
                );
                match edit::left(&e) {
                    None => {}
                    Some(Left::Esc) => {
                        st.new_tag.clear();
                        esc = true;
                    }
                    Some(how) => {
                        add_tags = crate::model::parse_tags(&std::mem::take(&mut st.new_tag));
                        if how == Left::Enter {
                            e.request_focus();
                        }
                    }
                }
                let more = ui
                    .add(
                        egui::Button::new(RichText::new("+ From a preset").size(12.0).color(p.accent))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, p.line))
                            .corner_radius(CornerRadius::same(99)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Add all the tags of a preset");
                egui::Popup::menu(&more).show(|ui| {
                    for preset in &presets {
                        if ui
                            .button(format!("{}  ({})", preset.name, preset.tags.len()))
                            .on_hover_text(preset.tags.join(", "))
                            .clicked()
                        {
                            add_tags.clone_from(&preset.tags);
                            ui.close();
                        }
                    }
                });
            });
            ui.add_space(12.0);
            label(ui, p, "ARCHIVE DONE TASKS");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("board-archive-days")
                    .selected_text(archive_ui::days_label(days))
                    .show_ui(ui, |ui| {
                        for d in archive_ui::DAYS {
                            ui.selectable_value(&mut new_days, d, archive_ui::days_label(d));
                        }
                    })
                    .response
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.label(
                    RichText::new("Keeps Done short. Nothing is deleted.")
                        .size(12.0)
                        .color(p.muted),
                );
            });
            ui.add_space(12.0);
            label(ui, p, "WHO WORKS HERE");
            private = who_works_here(ui, p, def.private, WIDTH);
            ui.add_space(14.0);
            // Deleting: one step further away, in red, with its own warning.
            Frame::new()
                .fill(theme::DANGER.gamma_multiply(0.08))
                .stroke(Stroke::new(1.0, theme::DANGER.gamma_multiply(0.45)))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Delete board").strong().color(theme::DANGER));
                    ui.label(
                        RichText::new(match count {
                            0 => "The board goes to the trash. You can restore it for 30 days."
                                .to_owned(),
                            1 => "The board and its task go to the trash. You can restore them for 30 days."
                                .to_owned(),
                            n => format!(
                                "The board and its {n} tasks go to the trash. You can restore them for 30 days."
                            ),
                        })
                        .size(12.0)
                        .color(p.muted),
                    );
                    ui.add_space(4.0);
                    let b = egui::Button::new(
                        RichText::new("🗑  Delete board…").color(theme::DANGER),
                    )
                    .fill(theme::DANGER.gamma_multiply(0.15))
                    .corner_radius(CornerRadius::same(8));
                    if ui
                        .add_enabled(!last, b)
                        .on_disabled_hover_text("The last board can't be deleted (make another one first)")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        delete = true;
                    }
                });
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = egui::Button::new(RichText::new("Done").color(Color32::WHITE))
                    .fill(p.accent)
                    .corner_radius(CornerRadius::same(8));
                if ui
                    .add(b)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    close = true;
                }
            });
        });
    esc |= name_left.is_some_and(|(how, _)| how == Left::Esc);
    if !esc && modal.should_close() {
        close = true;
    }
    let board = def.name.clone();
    if let Some(private) = private {
        let key = tag_key(&board);
        plugin.store.update(|b| b.set_board_private(&key, private));
    }
    if new_days != days {
        plugin
            .store
            .update(|b| b.set_archive_days(&board, new_days));
    }
    for tag in add_tags {
        if let Err(e) = plugin.store.update(|b| b.add_board_tag(&board, &tag)) {
            if let Some(st) = plugin.ui.board_settings.as_mut() {
                st.error = Some(e);
            }
        }
    }
    if let Some(tag) = remove_tag {
        crate::safety_ui::board_tag_removed(plugin, ui.ctx(), &board, &tag);
    }
    if delete {
        plugin.ui.board_settings = None;
        plugin
            .ui
            .safety
            .request(crate::safety_ui::Removal::Board(board));
        return;
    }
    if let Some((how, field)) = name_left {
        save_name(plugin, ui.ctx(), &board, how, field);
    }
    if close {
        plugin.ui.board_settings = None;
    }
}

/// The name field in Board settings was left: save the name, or put the old one back.
fn save_name(
    plugin: &mut TasksPlugin,
    ctx: &egui::Context,
    board: &str,
    how: Left,
    field: egui::Id,
) {
    let Some(new) = plugin.ui.board_settings.as_ref().map(|s| s.name.clone()) else {
        return;
    };
    let saved = if how == Left::Esc {
        Ok(board.to_owned())
    } else {
        rename_board(plugin, board, &new)
    };
    let Some(st) = plugin.ui.board_settings.as_mut() else {
        return;
    };
    match saved {
        Ok(name) => {
            st.board.clone_from(&name);
            if st.name != name {
                st.name = name;
            }
        }
        Err(e) => {
            st.error = Some(e);
            if how == Left::Enter {
                ctx.memory_mut(|m| m.request_focus(field));
            } else {
                board.clone_into(&mut st.name);
            }
        }
    }
}

/// Give a board another name and keep showing it where it is shown. An empty name (or the
/// same one) changes nothing. Returns the board's name.
pub fn rename_board(plugin: &mut TasksPlugin, old: &str, new: &str) -> Result<String, String> {
    if tag_key(new).is_empty() || new.trim() == old {
        return Ok(old.to_owned());
    }
    let name = plugin.store.update(|b| b.rename_board(old, new))?;
    let shows = |b: &Option<String>| b.as_deref().is_some_and(|b| tag_key(b) == tag_key(old));
    if shows(&plugin.view.get().board) {
        plugin.view.update(|v| v.board = Some(name.clone()));
    }
    if shows(&plugin.ui.settings_board) {
        plugin.ui.settings_board = Some(name.clone());
    }
    Ok(name)
}
