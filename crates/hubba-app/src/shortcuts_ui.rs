//! Settings > Shortcuts > Keyboard: the commands with their keys, and the small window
//! that waits for new keys when one is clicked (T-101).

use eframe::egui::{
    self, Align, Align2, CursorIcon, FontId, Frame, Layout, Margin, RichText, Sense, Stroke,
};
use hubba_core::shortcuts::{self, Bindings, Captured, Keys, Saved, Shortcut};
use hubba_core::theme::{text_button, FilledButton, Palette, ThemedText, Tone};
use hubba_core::JsonStore;

use crate::settings::Settings;

/// The command whose new keys the small window waits for.
pub struct Editing {
    shortcut: Shortcut,
    tried: Option<Tried>,
}

/// What the user pressed that couldn't be saved at once.
enum Tried {
    /// Keys another command (this one) has.
    Clash(Wanted, &'static str),
    /// Keys no command can have, and why.
    Refused(String, &'static str),
}

#[derive(Clone, Copy)]
enum Wanted {
    Keys(Keys),
    Default,
}

/// All keys of a command in one text: "Backspace / Alt+↑".
fn label(keys: &[Keys]) -> String {
    let all: Vec<String> = keys.iter().map(Keys::label).collect();
    all.join(" / ")
}

/// Save new keys for `s`, unless another command has them: then return its name.
fn try_save(
    all: &[Shortcut],
    saved: &Saved,
    s: &Shortcut,
    wanted: Wanted,
) -> Result<Saved, &'static str> {
    let keys = match wanted {
        Wanted::Keys(k) => vec![k],
        Wanted::Default => s.default_keys(),
    };
    let now = Bindings::new(all, saved);
    match keys.iter().find_map(|k| now.clash(all, s, *k)) {
        Some(other) => Err(other.name),
        None => Ok(save(all, saved, s, wanted)),
    }
}

/// `saved` with new keys for `s`, taken from any command that has them.
fn save(all: &[Shortcut], saved: &Saved, s: &Shortcut, wanted: Wanted) -> Saved {
    let mut saved = saved.clone();
    match wanted {
        Wanted::Keys(k) => shortcuts::set(all, &mut saved, s, Some(k)),
        Wanted::Default => shortcuts::reset(all, &mut saved, s),
    }
    saved
}

/// The list. `all` is every command, `shown` the ones to list (of switched-on plugins).
pub fn list(
    ui: &mut egui::Ui,
    p: &Palette,
    all: &[Shortcut],
    shown: &[Shortcut],
    settings: &mut JsonStore<Settings>,
    editing: &mut Option<Editing>,
) {
    let now = Bindings::new(all, &settings.get().shortcuts);
    for s in shown {
        if row(ui, p, &label(now.get(s)), s.name, true) {
            *editing = Some(Editing {
                shortcut: *s,
                tried: None,
            });
        }
    }
    row(ui, p, "Esc", "Close a panel, popup or the search", false);
    if !settings.get().shortcuts.is_empty() {
        ui.add_space(6.0);
        if text_button(ui, "Reset all to default", p.size.note, Tone::Link).clicked() {
            settings.update(|s| s.shortcuts.clear());
        }
    }
    window(ui, p, all, settings, editing);
}

/// One command. Returns `true` when it was clicked.
fn row(ui: &mut egui::Ui, p: &Palette, keys: &str, name: &str, can_change: bool) -> bool {
    let sense = if can_change {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), sense);
    let hot = can_change && (resp.hovered() || resp.has_focus());
    let painter = ui.painter();
    if hot {
        painter.rect_filled(rect, p.corner.button, p.chip.gamma_multiply(0.5));
    }
    let keys = if keys.is_empty() { "None" } else { keys };
    let galley =
        painter.layout_no_wrap(keys.to_owned(), FontId::proportional(p.size.note), p.muted);
    let pill = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 4.0, rect.center().y - 13.0),
        egui::vec2(galley.size().x + 20.0, 26.0),
    );
    if can_change {
        painter.rect_filled(pill, p.corner.pill, p.chip);
        if hot {
            painter.rect_stroke(
                pill,
                p.corner.pill,
                Stroke::new(1.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
    }
    painter.galley(pill.center() - galley.size() / 2.0, galley, p.muted);
    painter.text(
        egui::pos2(rect.left() + 170.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(p.size.row),
        if can_change { p.text } else { p.muted },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_change, name));
    if can_change {
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    } else {
        resp.on_hover_text("Esc can't be changed");
        false
    }
}

/// The small window that waits for the keys. Keys nobody has are saved at once and it
/// closes; otherwise it says why not and keeps waiting.
fn window(
    ui: &mut egui::Ui,
    p: &Palette,
    all: &[Shortcut],
    settings: &mut JsonStore<Settings>,
    editing: &mut Option<Editing>,
) {
    let Some(edit) = editing else {
        return;
    };
    let s = edit.shortcut;
    let saved = settings.get().shortcuts.clone();
    let mut done: Option<Saved> = None;
    let mut close = false;
    let mut attempt = None;
    match shortcuts::capture(ui.ctx()) {
        Some(Captured::Keys(k)) => match k.allowed_for(&s) {
            Ok(()) => attempt = Some(Wanted::Keys(k)),
            Err(why) => edit.tried = Some(Tried::Refused(k.label(), why)),
        },
        Some(Captured::Refused(why)) => {
            edit.tried = Some(Tried::Refused("Press keys…".to_owned(), why));
        }
        Some(Captured::Cancel) => close = true,
        None => {}
    }

    let current = Bindings::new(all, &saved).get(&s).to_vec();
    let modal = egui::Modal::new(egui::Id::unique("hubba-new-keys"))
        .frame(
            Frame::new()
                .fill(p.panel)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(p.corner.dialog)
                .inner_margin(Margin::same(18)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(s.name)
                        .size(p.size.group)
                        .title(p)
                        .color(p.text),
                );
                ui.add_space(10.0);
                let (big, note, warn) = match &edit.tried {
                    None => (
                        "Press keys…".to_owned(),
                        match label(&current) {
                            k if k.is_empty() => "It has no keys now".to_owned(),
                            k => format!("Now: {k}"),
                        },
                        false,
                    ),
                    Some(Tried::Refused(keys, why)) => (keys.clone(), (*why).to_owned(), true),
                    Some(Tried::Clash(wanted, other)) => (
                        match wanted {
                            Wanted::Keys(k) => k.label(),
                            Wanted::Default => label(&s.default_keys()),
                        },
                        format!("Used by “{other}”"),
                        true,
                    ),
                };
                Frame::new()
                    .fill(p.accent.gamma_multiply(0.18))
                    .stroke(Stroke::new(1.0, p.accent))
                    .corner_radius(p.corner.card)
                    .inner_margin(Margin::symmetric(12, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(big).size(p.size.big).color(p.text));
                    });
                ui.add_space(6.0);
                let color = if warn { p.warning } else { p.muted };
                ui.label(RichText::new(note).size(p.size.note).color(color));
            });
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = |ui: &mut egui::Ui, b: egui::Button<'_>| {
                    ui.add(b.corner_radius(p.corner.button))
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                };
                if let Some(Tried::Clash(wanted, _)) = &edit.tried {
                    let text = RichText::new("Use here").color(p.on_fill);
                    if button(ui, egui::Button::new(text).filled(p, p.accent)) {
                        done = Some(save(all, &saved, &s, *wanted));
                    }
                }
                if current != s.default_keys() && button(ui, egui::Button::new("Default")) {
                    attempt = Some(Wanted::Default);
                }
                if !current.is_empty() && button(ui, egui::Button::new("No keys")) {
                    let mut without = saved.clone();
                    shortcuts::set(all, &mut without, &s, None);
                    done = Some(without);
                }
                if button(ui, egui::Button::new("Cancel")) {
                    close = true;
                }
            });
        });
    close |= modal.should_close();
    if let Some(wanted) = attempt {
        match try_save(all, &saved, &s, wanted) {
            Ok(new) => done = Some(new),
            Err(other) => {
                edit.tried = Some(Tried::Clash(wanted, other));
                ui.ctx().request_repaint();
            }
        }
    }
    if let Some(new) = done {
        if new != saved {
            settings.update(|s| s.shortcuts = new);
        }
        close = true;
    }
    if close {
        *editing = None;
        ui.ctx().request_repaint();
    }
}
