//! The two board windows (T-144): "New board" (a name, what tags it starts with, and
//! who works on it) and "Board settings" (its name, its tags, who works on it, and
//! deleting it). Board settings opens from the "···" next to the board's name and from
//! the ⚙ by a task's tags. A click on a tag there renames or recolours it (T-174).

use hubba_core::edit::{self, Left};
use hubba_core::egui::{self, Align, Color32, Frame, Key, Layout, Margin, RichText, Sense, Stroke};
use hubba_core::theme::{FilledButton, Palette, ThemedText};

use crate::archive_ui;
use crate::model::{tag_key, TagInfo};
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
    /// The tag that was clicked: its little window with name and colour is open.
    tag: Option<TagEdit>,
    /// Why a tag couldn't be added or renamed.
    tag_error: Option<String>,
}

/// A tag being changed in Board settings (T-174).
struct TagEdit {
    /// What it is called now (follows renames).
    old: String,
    new: String,
    /// The new name is another tag here: "Join them?" is showing.
    ask_join: bool,
    error: Option<String>,
    /// Focus the text field (only on the first frame).
    focus: bool,
    /// Where the tag was when clicked. The window stays there, also when a new name
    /// moves the tag, so nothing slides away under the mouse.
    at: egui::Rect,
}

/// What was done in a [`TagEdit`] window.
enum TagChange {
    Rename(String, Left),
    Join(String),
    Color(Option<u32>),
}

impl BoardSettings {
    pub fn new(board: &str) -> Self {
        Self {
            board: board.to_owned(),
            name: board.to_owned(),
            new_tag: String::new(),
            error: None,
            tag: None,
            tag_error: None,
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
        .corner_radius(p.corner.choice)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.set_min_height(46.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).bold(p).color(p.text));
                ui.add(
                    egui::Label::new(RichText::new(sub).size(p.size.caption).color(p.muted)).wrap(),
                );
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
    ui.label(RichText::new(text).size(p.size.fine).color(p.muted));
}

pub(crate) fn modal_frame(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(p.corner.dialog)
        .inner_margin(Margin::same(20))
}

/// The blue "Done" that closes a window (everything is saved already).
pub(crate) fn done_button(ui: &mut egui::Ui, p: &Palette) -> bool {
    let b = egui::Button::new(RichText::new("Done").color(p.on_fill))
        .filled(p, p.accent)
        .corner_radius(p.corner.button);
    ui.add(b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// How much of a tag's right end is its ✕.
const CROSS_W: f32 = 26.0;

/// The board's tags. A click on a tag opens its [`TagEdit`] window, a click on its ✕
/// returns it, to be taken off the board. Also returns the tag clicked just now.
fn tag_chips(
    ui: &mut egui::Ui,
    p: &Palette,
    tags: &[TagInfo],
    edit: Option<&TagEdit>,
) -> (Option<String>, Option<TagEdit>) {
    let (mut remove, mut open) = (None, None);
    for t in tags {
        let text = format!("{}  ✕", t.name);
        let r = crate::ui::tag_button(ui, p, &text, t.color);
        let on_cross = r
            .interact_pointer_pos()
            .or(r.hover_pos())
            .is_some_and(|q| q.x > r.rect.right() - CROSS_W);
        if r.hovered() && on_cross {
            crate::ui::red_cross(ui, p, &r, &text);
        }
        let is_open = edit.is_some_and(|e| tag_key(&e.old) == tag_key(&t.name));
        if is_open || (r.hovered() && !on_cross) {
            ui.painter().rect_stroke(
                r.rect,
                p.corner.tag(r.rect.height()),
                Stroke::new(1.5, crate::ui::rgb(t.color)),
                egui::StrokeKind::Inside,
            );
        }
        let r = r.on_hover_text(if on_cross {
            format!("{}. Click to take it off the board", uses(t.count))
        } else {
            "Click to rename it or pick a colour".to_owned()
        });
        if r.clicked() && on_cross {
            remove = Some(t.name.clone());
        } else if r.clicked() && !is_open {
            open = Some(TagEdit {
                old: t.name.clone(),
                new: t.name.clone(),
                ask_join: false,
                error: None,
                focus: true,
                at: r.rect,
            });
        }
    }
    (remove, open)
}

/// "On 12 tasks", or "Not used yet".
fn uses(n: usize) -> String {
    match n {
        0 => "Not used yet".to_owned(),
        1 => "On 1 task".to_owned(),
        n => format!("On {n} tasks"),
    }
}

fn tag_window_id() -> egui::Id {
    egui::Id::unique("hubba-tasks-tag-edit")
}

/// The little window under a clicked tag: its name, its colour, how much it is used.
fn tag_window(
    ui: &egui::Ui,
    p: &Palette,
    e: &mut TagEdit,
    t: &TagInfo,
    all: &[TagInfo],
    just_opened: bool,
) -> Option<TagChange> {
    let mut change = None;
    egui::Popup::new(
        tag_window_id(),
        ui.ctx().clone(),
        egui::PopupAnchor::ParentRect(e.at),
        ui.layer_id(),
    )
    .open_memory(just_opened.then_some(egui::SetOpenCommand::Bool(true)))
    // A question stays until it is answered (or Esc).
    .close_behavior(if e.ask_join {
        egui::PopupCloseBehavior::IgnoreClicks
    } else {
        egui::PopupCloseBehavior::CloseOnClickOutside
    })
    .gap(6.0)
    .frame(Frame::popup(ui.style()).inner_margin(Margin::same(12)))
    .show(|ui| {
        ui.set_width(290.0);
        let field = ui.add_enabled(
            !e.ask_join,
            egui::TextEdit::singleline(&mut e.new)
                .background_color(p.column)
                .desired_width(f32::INFINITY)
                .margin(egui::vec2(8.0, 6.0)),
        );
        if std::mem::take(&mut e.focus) {
            field.request_focus();
        }
        if field.changed() {
            e.error = None;
        }
        let new = tag_key(&e.new);
        match edit::left(&field).filter(|_| !e.ask_join) {
            None => {}
            // Esc, an empty name or the same one: nothing changes.
            Some(Left::Esc) => e.new.clone_from(&e.old),
            Some(_) if new.is_empty() => e.new.clone_from(&e.old),
            Some(how) if e.new.trim() == e.old => {
                if how == Left::Enter {
                    ui.close();
                }
            }
            Some(_) if new != tag_key(&e.old) && all.iter().any(|x| tag_key(&x.name) == new) => {
                e.ask_join = true;
            }
            Some(how) => change = Some(TagChange::Rename(e.new.clone(), how)),
        }
        if let Some(err) = &e.error {
            ui.label(RichText::new(err).size(p.size.small).color(p.warning));
        }
        if e.ask_join {
            ui.label(format!("“{}” already exists. Join them?", e.new.trim()));
            ui.horizontal(|ui| {
                let b =
                    egui::Button::new(RichText::new("Join").color(p.on_fill)).filled(p, p.accent);
                if ui.add(b).clicked() {
                    change = Some(TagChange::Join(e.new.clone()));
                }
                if ui.button("Cancel").clicked() {
                    e.ask_join = false;
                    e.new.clone_from(&e.old);
                }
            });
            return;
        }
        if let Some(c) = crate::ui::color_picker(ui, p, t.color, t.custom) {
            change = Some(TagChange::Color(c));
        }
        ui.label(
            RichText::new(format!(
                "{}. The colour is the same on every board.",
                uses(t.count)
            ))
            .size(p.size.small)
            .color(p.muted),
        );
    });
    change
}

/// Do what was chosen in the tag's window.
fn change_tag(plugin: &mut TasksPlugin, ctx: &egui::Context, board: &str, change: TagChange) {
    let Some(old) = tag_edit(plugin).map(|e| e.old.clone()) else {
        return;
    };
    let (new, how) = match change {
        TagChange::Color(c) => {
            plugin.store.update(|b| b.set_tag_color(&old, c));
            return;
        }
        TagChange::Rename(new, how) => (new, how),
        TagChange::Join(new) => (new, Left::Enter),
    };
    let done = plugin.rename_board_tag(board, &old, &new);
    let Some(st) = plugin.ui.board_settings.as_mut() else {
        return;
    };
    let Some(e) = st.tag.as_mut() else { return };
    e.ask_join = false;
    match done {
        Ok(r) => {
            st.tag_error = None;
            e.old.clone_from(&r.name);
            e.new = r.name;
            if how == Left::Enter {
                egui::Popup::close_id(ctx, tag_window_id());
                st.tag = None;
            }
        }
        // Left with a click elsewhere: the old name is back, and the reason shows below.
        Err(err) if how == Left::Away => {
            e.new.clone_from(&e.old);
            st.tag_error = Some(err);
        }
        Err(err) => {
            e.error = Some(err);
            e.focus = true;
        }
    }
}

fn tag_edit(plugin: &mut TasksPlugin) -> Option<&mut TagEdit> {
    plugin.ui.board_settings.as_mut()?.tag.as_mut()
}

/// Draw whichever board window is open. Call once per frame from the page.
pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui, p: &Palette) {
    if plugin.ui.new_board.is_some() {
        new_board(plugin, ui, p);
    }
    if plugin.ui.board_settings.is_some() {
        board_settings(plugin, ui, p);
    }
    crate::presets_ui::show(plugin, ui, p);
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
            ui.label(
                RichText::new("New board")
                    .size(p.size.dialog)
                    .title(p)
                    .color(p.text),
            );
            ui.label(
                RichText::new("A separate workspace, e.g. one per project.")
                    .size(p.size.note)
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
                ui.label(RichText::new(err).size(p.size.small).color(p.warning));
            } else if !st.prefix.trim().is_empty() {
                let x = st.prefix.trim();
                ui.label(
                    RichText::new(format!("Tasks here are numbered {x}-1, {x}-2, {x}-3 …"))
                        .size(p.size.small)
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
                    ui.label(
                        RichText::new("Copy the tags of")
                            .size(p.size.note)
                            .color(p.muted),
                    );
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
                    .size(p.size.small)
                    .color(p.muted),
            );
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ok = !st.name.trim().is_empty() && key_problem.is_none();
                let b = egui::Button::new(RichText::new("Create board").color(p.on_accent(ok)))
                    .fill(if ok {
                        p.accent
                    } else {
                        p.accent.gamma_multiply(0.4)
                    })
                    .corner_radius(p.corner.button);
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
                    .add(egui::Button::new("Cancel").corner_radius(p.corner.button))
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
                plugin.ui.versions = None;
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
    let mut tag_opened = false;
    let mut tag_change = None;
    let mut edit_presets = false;
    let tag_was_open = st.tag.is_some();
    let mut add_tags: Vec<String> = Vec::new();
    let mut private = None;
    let mut new_days = days;
    let mut delete = false;
    let modal = egui::Modal::new(egui::Id::unique("hubba-tasks-board-settings"))
        .frame(modal_frame(p))
        .show(ui.ctx(), |ui| {
            ui.set_width(WIDTH);
            ui.label(RichText::new("Board settings").size(p.size.dialog).title(p).color(p.text));
            ui.label(
                RichText::new(match count {
                    1 => format!("{} · 1 task", def.name),
                    n => format!("{} · {n} tasks", def.name),
                })
                .size(p.size.note)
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
                ui.label(RichText::new(err).size(p.size.small).color(p.warning));
            }
            ui.add_space(12.0);
            label(ui, p, "TAGS ON THIS BOARD · MOST USED FIRST");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                let (remove, open) = tag_chips(ui, p, &tags, st.tag.as_ref());
                remove_tag = remove;
                if open.is_some() {
                    tag_opened = true;
                    st.tag = open;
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
                        egui::Button::new(RichText::new("+ From a preset").size(p.size.small).color(p.accent))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, p.line))
                            .corner_radius(p.corner.pill),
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
                    ui.separator();
                    if ui
                        .button("✎  Edit presets…")
                        .on_hover_text("Rename them, change their tags, or make a new one")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        edit_presets = true;
                        ui.close();
                    }
                });
            });
            if let Some(err) = &st.tag_error {
                ui.label(RichText::new(err).size(p.size.small).color(p.warning));
            }
            if let Some(e) = st.tag.as_mut() {
                let info = tags.iter().find(|t| tag_key(&t.name) == tag_key(&e.old));
                if let Some(t) = info {
                    tag_change = tag_window(ui, p, e, t, &tags, tag_opened);
                }
                // Closed, or the tag is gone (maybe removed on another device).
                if info.is_none() || !egui::Popup::is_id_open(ui.ctx(), tag_window_id()) {
                    st.tag = None;
                }
            }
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
                        .size(p.size.small)
                        .color(p.muted),
                );
            });
            ui.add_space(12.0);
            label(ui, p, "WHO WORKS HERE");
            private = who_works_here(ui, p, def.private, WIDTH);
            ui.add_space(14.0);
            // Deleting: one step further away, in red, with its own warning.
            Frame::new()
                .fill(p.danger.gamma_multiply(0.08))
                .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.45)))
                .corner_radius(p.corner.choice)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Delete board").bold(p).color(p.danger));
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
                        .size(p.size.small)
                        .color(p.muted),
                    );
                    ui.add_space(4.0);
                    let b = egui::Button::new(
                        RichText::new("🗑  Delete board…").color(p.danger),
                    )
                    .fill(p.danger.gamma_multiply(0.15))
                    .corner_radius(p.corner.button);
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
                close = done_button(ui, p);
            });
        });
    esc |= name_left.is_some_and(|(how, _)| how == Left::Esc);
    // With a tag's window open, Esc or a click beside it closes only that.
    if !esc && !tag_was_open && modal.should_close() {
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
        let failed = plugin.store.update(|b| b.add_board_tag(&board, &tag)).err();
        if let Some(st) = plugin.ui.board_settings.as_mut() {
            st.tag_error = failed;
        }
    }
    if let Some(change) = tag_change {
        change_tag(plugin, ui.ctx(), &board, change);
    }
    plugin.ui.presets_open |= edit_presets;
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
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Event, Pos2, Rect};
    use hubba_core::{Plugin, PluginContext};

    struct Page {
        p: TasksPlugin,
        ctx: egui::Context,
        dir: std::path::PathBuf,
    }

    impl Page {
        /// The board "Web" with the tags "api" (on one task) and "docs", its settings open.
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("hubba-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut p = TasksPlugin::new(&PluginContext::new(&dir));
            let tags = ["api".to_owned(), "docs".to_owned()];
            p.store
                .update(|b| b.create_board_with("Web", &tags, false, None))
                .unwrap();
            let task = serde_json::json!({ "title": "A", "board": "Web", "tags": ["api"] });
            p.call_tool("create_task", task).unwrap();
            p.view.update(|v| v.board = Some("Web".into()));
            p.ui.board_settings = Some(BoardSettings::new("Web"));
            let ctx = egui::Context::default();
            edit::install(&ctx);
            let mut page = Self { p, ctx, dir };
            page.frame(vec![]);
            page.frame(vec![]);
            page
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1300.0, 900.0))),
                events,
                ..Default::default()
            };
            let p = &mut self.p;
            let mut full = self.ctx.run_ui(input, |ui| {
                p.ui(ui);
                edit::end_frame(ui.ctx());
            });
            full.textures_delta.clear();
        }

        fn click(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            self.frame(vec![]);
        }

        fn key(&mut self, key: Key) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            self.frame(vec![]);
        }

        /// Click the first tag ("api"), found by trying down the window's left side.
        fn open_first_tag(&mut self) -> Rect {
            for y in (200..600).step_by(12) {
                // A click above the window closes it.
                if self.p.ui.board_settings.is_none() {
                    self.p.ui.board_settings = Some(BoardSettings::new("Web"));
                    self.frame(vec![]);
                }
                self.click(pos2(400.0, y as f32));
                if let Some(e) = self.edit() {
                    assert_eq!(e.old, "api");
                    return e.at;
                }
            }
            panic!("no tag was opened");
        }

        fn edit(&self) -> Option<&TagEdit> {
            self.p.ui.board_settings.as_ref()?.tag.as_ref()
        }

        fn retype(&mut self, text: &str) {
            tag_edit(&mut self.p).unwrap().new.clear();
            self.frame(vec![Event::Text(text.into())]);
            assert_eq!(self.edit().unwrap().new, text, "the name field has focus");
        }

        fn tags(&self) -> Vec<String> {
            let tags = self.p.board().board_tags("Web");
            tags.into_iter().map(|t| t.name).collect()
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_clicked_tag_is_renamed_by_enter_or_a_click_beside_it() {
        let mut page = Page::new("tag-rename");
        page.open_first_tag();
        page.retype("backend");
        page.key(Key::Enter);
        assert_eq!(page.tags(), ["backend", "docs"]);
        assert!(page.edit().is_none(), "Enter closes the little window");

        let at = page.p.ui.board_settings.as_ref().map(|s| s.board.clone());
        assert_eq!(at.as_deref(), Some("Web"));
        page.p
            .store
            .update(|b| b.rename_board_tag("Web", "backend", "api"))
            .unwrap();
        page.open_first_tag();
        page.retype("server");
        // Outside both windows: only the little one closes, and the name is saved.
        page.click(pos2(20.0, 880.0));
        assert_eq!(page.tags(), ["server", "docs"]);
        assert!(page.edit().is_none());
        assert!(page.p.ui.board_settings.is_some());
    }

    #[test]
    fn esc_puts_the_tags_name_back_and_keeps_board_settings_open() {
        let mut page = Page::new("tag-esc");
        page.open_first_tag();
        page.retype("backend");
        page.key(Key::Escape);
        assert_eq!(page.tags(), ["api", "docs"]);
        assert!(page.edit().is_none());
        assert!(page.p.ui.board_settings.is_some());
        page.key(Key::Escape);
        assert!(page.p.ui.board_settings.is_none());
    }

    #[test]
    fn a_name_that_is_taken_asks_before_joining() {
        let mut page = Page::new("tag-join");
        page.open_first_tag();
        page.retype("docs");
        // Leaving the field by a click elsewhere keeps the question on screen.
        page.click(pos2(20.0, 880.0));
        assert!(page.edit().unwrap().ask_join);
        assert_eq!(page.tags(), ["api", "docs"]);
        let ctx = page.ctx.clone();
        change_tag(&mut page.p, &ctx, "Web", TagChange::Join("docs".into()));
        assert_eq!(page.tags(), ["docs"]);
    }

    #[test]
    fn the_cross_takes_a_tag_off_and_another_tag_can_be_clicked_right_away() {
        let mut page = Page::new("tag-cross");
        let at = page.open_first_tag();
        page.click(pos2(at.right() + 20.0, at.center().y));
        assert_eq!(page.edit().unwrap().old, "docs");
        page.key(Key::Escape);
        page.click(pos2(at.right() - 12.0, at.center().y));
        assert_eq!(page.tags(), ["docs"]);
        assert!(page.edit().is_none());
    }

    #[test]
    fn a_colour_is_picked_for_the_new_name() {
        let mut page = Page::new("tag-colour");
        page.open_first_tag();
        page.retype("backend");
        let ctx = page.ctx.clone();
        for change in [
            TagChange::Rename("backend".into(), Left::Away),
            TagChange::Color(Some(0x3f_b27f)),
        ] {
            change_tag(&mut page.p, &ctx, "Web", change);
        }
        assert_eq!(page.p.board().tag_color("backend"), 0x3f_b27f);
        assert!(page.edit().is_some(), "picking a colour keeps it open");
    }
}
