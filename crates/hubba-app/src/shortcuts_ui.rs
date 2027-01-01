//! Settings > Shortcuts: the commands with their keys, and the small window
//! that waits for new keys when one is clicked (T-101).

use eframe::egui::{self, CursorIcon, FontId, Frame, Margin, RichText, Sense, Stroke};
use hubba_core::shortcuts::{self, Bindings, Captured, Keys, Saved, Shortcut};
use hubba_core::theme::{self, text_button_first, FilledButton, Palette, ThemedText, Tone};
use hubba_core::JsonStore;

use crate::settings::{MouseButton, Settings, BACK, FORWARD};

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

/// The commands that work in one place.
pub struct Group {
    icon: &'static str,
    pub name: &'static str,
    /// Each with its name here: without the place.
    rows: Vec<(Shortcut, String)>,
}

impl Group {
    pub fn new(icon: &'static str, name: &'static str) -> Self {
        Self {
            icon,
            name,
            rows: Vec::new(),
        }
    }

    pub fn add(&mut self, s: Shortcut, name: &str) {
        let mut letters = name.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        self.rows.push((s, first.chain(letters).collect()));
    }
}

/// Settings > Shortcuts. `all` is every command, `groups` the ones to list (of switched-on
/// plugins), the ones that work everywhere first.
pub fn page(
    ui: &mut egui::Ui,
    p: &Palette,
    all: &[Shortcut],
    groups: &[Group],
    settings: &mut JsonStore<Settings>,
    editing: &mut Option<Editing>,
) {
    let now = Bindings::new(all, &settings.get().shortcuts);
    for (i, group) in groups
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.rows.is_empty())
    {
        let about = if i == 0 {
            "Click one to change its keys."
        } else {
            ""
        };
        theme::group(ui, p, group.icon, group.name, about, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (n, (s, name)) in group.rows.iter().enumerate() {
                if row(ui, p, now.get(s), name, n > 0, mouse_for(s, settings)) {
                    *editing = Some(Editing {
                        shortcut: *s,
                        tried: None,
                    });
                }
            }
            if i == 0 {
                fixed_row(ui, p, "Esc", "Close a panel, popup or the search");
            }
        });
    }
    if !settings.get().shortcuts.is_empty()
        && text_button_first(ui, "Reset all keys to default", p.size.note, Tone::Link).clicked()
    {
        settings.update(|s| s.shortcuts.clear());
    }
    window(ui, p, all, settings, editing);
}

/// The mouse button that does the same as `s`, to choose on its row.
fn mouse_for<'a>(
    s: &Shortcut,
    settings: &'a mut JsonStore<Settings>,
) -> Option<(bool, &'a mut JsonStore<Settings>)> {
    [(&BACK, true), (&FORWARD, false)]
        .into_iter()
        .find(|(x, _)| *x == s)
        .map(|(_, back)| (back, settings))
}

/// The box that says which mouse button goes back, or forward.
fn mouse_button(ui: &mut egui::Ui, back: bool, settings: &mut JsonStore<Settings>) {
    let s = settings.get();
    let now = if back {
        s.back_button
    } else {
        s.forward_button
    };
    let mut chosen = None;
    egui::ComboBox::from_id_salt(("mouse-button", back))
        .selected_text(now.name())
        .width(MOUSE_W)
        .show_ui(ui, |ui| {
            for b in MouseButton::ALL {
                if ui.selectable_label(b == now, b.name()).clicked() && b != now {
                    chosen = Some(b);
                }
            }
        })
        .response
        .on_hover_text("The mouse button that does the same")
        .on_hover_cursor(CursorIcon::PointingHand);
    let Some(b) = chosen else { return };
    settings.update(|s| {
        // A button the other one has: they change places.
        let (this, other) = if back {
            (&mut s.back_button, &mut s.forward_button)
        } else {
            (&mut s.forward_button, &mut s.back_button)
        };
        if *other == b && b != MouseButton::Off {
            *other = *this;
        }
        *this = b;
    });
}

const MOUSE_W: f32 = 180.0;
const ROW_H: f32 = 38.0;

/// The line over a row that isn't the first.
fn line_over(ui: &egui::Ui, p: &Palette, rect: egui::Rect) {
    let line = Stroke::new(1.0, p.line);
    ui.painter().hline(rect.x_range(), rect.top(), line);
}

/// What a command is called, at the left of its row, and the row's height: a long name takes
/// two lines in a narrow window.
fn name_of(
    ui: &egui::Ui,
    name: &str,
    size: f32,
    color: egui::Color32,
    taken: f32,
) -> (std::sync::Arc<egui::Galley>, f32) {
    let room = (ui.available_width() - taken - 12.0).max(80.0);
    let font = FontId::proportional(size);
    let text = ui.painter().layout(name.to_owned(), font, color, room);
    let height = ROW_H.max(text.size().y + 12.0);
    (text, height)
}

/// One command: its name, and its keys to the right. Returns `true` when it was clicked.
fn row(
    ui: &mut egui::Ui,
    p: &Palette,
    keys: &[Keys],
    name: &str,
    line: bool,
    mouse: Option<(bool, &mut JsonStore<Settings>)>,
) -> bool {
    const AIR: f32 = 10.0;
    const APART: f32 = 6.0;
    let small = FontId::proportional(p.size.note);
    let pills: Vec<_> = keys
        .iter()
        .map(|k| {
            let text = k.label();
            ui.painter().layout_no_wrap(text, small.clone(), p.text)
        })
        .collect();
    let add = (pills.is_empty()).then(|| {
        let text = "Add keys".to_owned();
        ui.painter()
            .layout_no_wrap(text, small.clone(), egui::Color32::PLACEHOLDER)
    });
    let wide: f32 = pills.iter().map(|g| g.size().x + 2.0 * AIR + APART).sum();
    let wide = wide + add.as_ref().map_or(0.0, |g| g.size().x);
    // In a narrow window the mouse button goes under the keys.
    let below = mouse.is_some() && ui.available_width() < wide + MOUSE_W + 130.0;
    let mouse_w = if mouse.is_some() && !below {
        MOUSE_W + 24.0
    } else {
        0.0
    };
    let (text, height) = name_of(ui, name, p.size.row, p.text, wide + mouse_w);
    let extra = if below { ROW_H } else { 0.0 };
    let size = egui::vec2(ui.available_width(), height + extra);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if line {
        line_over(ui, p, rect);
    }
    let hot = resp.hovered() || resp.has_focus();
    let painter = ui.painter();
    if hot {
        let around = rect.expand2(egui::vec2(6.0, 0.0));
        painter.rect_filled(around, p.corner.button, p.chip.gamma_multiply(0.5));
    }
    let y = rect.top() + height / 2.0;
    let at = egui::pos2(rect.left(), y - text.size().y / 2.0);
    painter.galley(at, text, p.text);
    let mut right = rect.right() - mouse_w;
    if let Some(add) = add {
        let color = if hot { p.accent } else { p.muted };
        let at = egui::pos2(right - add.size().x, y - add.size().y / 2.0);
        painter.galley(at, add, color);
    }
    for galley in pills.into_iter().rev() {
        let size = egui::vec2(galley.size().x + 2.0 * AIR, 26.0);
        let pill = egui::Rect::from_min_size(egui::pos2(right - size.x, y - 13.0), size);
        painter.rect_filled(pill, p.corner.pill, p.chip);
        if hot {
            let line = Stroke::new(1.0, p.accent);
            painter.rect_stroke(pill, p.corner.pill, line, egui::StrokeKind::Inside);
        }
        painter.galley(pill.center() - galley.size() / 2.0, galley, p.text);
        right = pill.left() - APART;
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let clicked = resp.on_hover_cursor(CursorIcon::PointingHand).clicked();
    if let Some((back, settings)) = mouse {
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let mut at = rect;
        if below {
            at.min.y += height - 4.0;
        }
        let place = egui::UiBuilder::new().max_rect(at).layout(layout);
        mouse_button(&mut ui.new_child(place), back, settings);
    }
    clicked
}

/// Keys that can't be changed.
fn fixed_row(ui: &mut egui::Ui, p: &Palette, keys: &str, name: &str) {
    let font = FontId::proportional(p.size.note);
    let keys = (ui.painter()).layout_no_wrap(keys.to_owned(), font, p.muted);
    let (text, height) = name_of(ui, name, p.size.row, p.muted, keys.size().x);
    let size = egui::vec2(ui.available_width(), height);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    line_over(ui, p, rect);
    let y = rect.center().y;
    let right = rect.right() - 10.0 - keys.size().x;
    let painter = ui.painter();
    painter.galley(
        egui::pos2(rect.left(), y - text.size().y / 2.0),
        text,
        p.muted,
    );
    painter.galley(egui::pos2(right, y - keys.size().y / 2.0), keys, p.muted);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
    resp.on_hover_text("Esc can't be changed");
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
    let modal = theme::Dialog::new("hubba-new-keys", 340.0).show(ui.ctx(), |ui| {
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
        theme::answers(ui, |ui| {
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
