//! How the assistant writes, as a sentence with gaps to fill in: the first time a chat is
//! opened, from the chat's own top line, and in Settings (T-32).

use std::path::Path;

use eframe::egui::{self, vec2, Frame, Margin, RichText, TextEdit};
use hubba_core::chat::{Manner, GAPS, LONGEST_WISH};
use hubba_core::storage::JsonStore;
use hubba_core::theme::{self, Palette, ThemedText as _};

use super::{manner, ollama};

/// The sentence and the person's own words. Returns whether anything changed.
/// `size`: of the sentence's text.
fn show(ui: &mut egui::Ui, p: &Palette, manner: &mut Manner, size: f32) -> bool {
    let picked = sentence(ui, p, manner, size);
    ui.add_space(4.0);
    ui.label(
        RichText::new("One thing in your own words")
            .size(p.size.note)
            .color(p.muted),
    );
    let field = TextEdit::singleline(&mut manner.own)
        .hint_text("For example: call me captain")
        .char_limit(LONGEST_WISH)
        .margin(Margin::symmetric(10, 7))
        .desired_width(f32::INFINITY);
    let written = ui.add(field).changed();
    picked || written
}

fn sentence(ui: &mut egui::Ui, p: &Palette, manner: &mut Manner, size: f32) -> bool {
    let mut picked = false;
    // Every line as high as the buttons, or a word that begins one stands too high.
    let text = ui.fonts_mut(|f| f.row_height(&p.bold_font(size)));
    let line = text + 2.0 * ui.spacing().button_padding.y;
    let before = std::mem::replace(&mut ui.spacing_mut().interact_size.y, line);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
        let word = |text: &str| RichText::new(text).size(size).color(p.text);
        for (gap, (about, pick)) in GAPS.iter().zip(manner.picks()).enumerate() {
            // Word by word, so that a line can end anywhere.
            for part in about.before.split_inclusive(' ') {
                new_line_if_needed(ui, &word(part.trim_end()), 0.0);
                ui.label(word(part));
            }
            let text = RichText::new(format!("{} ▾", about.words[usize::from(pick)]));
            let text = text.size(size).bold(p).color(p.accent);
            // The comma or full stop after it never begins a line.
            let beside = 2.0 * ui.spacing().button_padding.x + size / 2.0;
            new_line_if_needed(ui, &text, beside);
            let button = egui::Button::new(text)
                .fill(p.nav_on)
                .corner_radius(p.corner.button);
            let button = ui
                .add(button)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            egui::Popup::menu(&button).show(|ui| {
                ui.spacing_mut().button_padding = vec2(10.0, 6.0);
                for (n, words) in about.words.iter().enumerate() {
                    let this = n == 1;
                    let row = ui.selectable_label(this == pick, *words);
                    if row
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        manner.pick(gap, this);
                        picked = true;
                        ui.close();
                    }
                }
            });
        }
        ui.label(word("."));
    });
    ui.spacing_mut().interact_size.y = before;
    picked
}

/// A text that doesn't fit on the line begins the next one. (A label that wraps by itself
/// begins it too high beside buttons.) `beside`: room for what is around the text.
fn new_line_if_needed(ui: &mut egui::Ui, text: &RichText, beside: f32) {
    let text = egui::WidgetText::from(text.clone());
    let text = text.into_galley(ui, None, f32::INFINITY, egui::TextStyle::Body);
    if text.size().x + beside > ui.available_size_before_wrap().x {
        ui.end_row();
    }
}

/// The same small answer, written in the way that is picked.
fn example(ui: &mut egui::Ui, p: &Palette, manner: &Manner) {
    theme::card(p, false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        let quiet = |text: &str| RichText::new(text).size(p.size.note).color(p.muted);
        ui.label(quiet("So it could sound"));
        for line in example_text(manner).lines() {
            ui.add(egui::Label::new(RichText::new(line).color(p.text)).wrap());
        }
        if !manner.own.trim().is_empty() {
            ui.add(egui::Label::new(quiet(&format!("+ {}", manner.own.trim()))).wrap());
        }
    });
}

fn example_text(manner: &Manner) -> String {
    let [tap, dentist] = if manner.in_detail {
        [
            "Fix the tap: you have started on it",
            "Book the dentist: it takes five minutes",
        ]
    } else {
        ["Fix the tap", "Book the dentist"]
    };
    let [wrench, day, ask] = if manner.emojis {
        ["🔧 ", "📅 ", "💬 "]
    } else {
        [""; 3]
    };
    let cheer = if manner.cheerful {
        "Good question!\n"
    } else {
        ""
    };
    let tasks = match (manner.sentences, manner.in_detail) {
        (false, _) => format!("• {wrench}{tap}\n• {day}{dentist}"),
        (true, false) => format!("{wrench}Fix the tap first, then book the dentist."),
        (true, true) => format!(
            "{wrench}Fix the tap first, since you have started on it. Then book the dentist, which \
             takes five minutes."
        ),
    };
    let more = if manner.all_questions {
        " Are you at home today? Do you have the parts for the tap?"
    } else {
        ""
    };
    format!("{cheer}{tasks}\n{ask}How much time do you have?{more}")
}

/// The sentence in Settings, for the assistant on this computer.
pub struct Page {
    saved: JsonStore<manner::Saved>,
    now: Manner,
    /// Does it run on this computer? Looked up once.
    here: bool,
}

impl Page {
    pub fn new(data_dir: &Path) -> Self {
        let saved = manner::open(data_dir);
        Self {
            now: saved.get().manner.clone().unwrap_or_default(),
            saved,
            here: ollama::is_installed(),
        }
    }

    /// `host`: the other computer whose assistant is used from here.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, host: Option<&str>) {
        if let Some(host) = host.filter(|_| !self.here) {
            let text = format!(
                "It runs on {host}, and writes the same way on all your devices. Change it with \
                 “How it writes” in the chat."
            );
            ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
            return;
        }
        // Changed in a chat meanwhile.
        if self.saved.reload_if_changed() {
            self.now = self.saved.get().manner.clone().unwrap_or_default();
        }
        let changed = show(ui, p, &mut self.now, p.size.question);
        ui.add_space(4.0);
        example(ui, p, &self.now);
        if changed {
            let new = self.now.clone().tidy();
            if self.saved.get().manner.as_ref() != Some(&new) {
                self.saved.update(|s| s.manner = Some(new));
            }
        }
    }
}

/// The sentence in the chat, on top of what was said. Returns whether the person is done.
pub fn in_chat(ui: &mut egui::Ui, p: &Palette, manner: &mut Manner, first: bool) -> bool {
    let title = if first {
        "How should I write to you?"
    } else {
        "How I write to you"
    };
    ui.label(
        RichText::new(title)
            .size(p.size.question)
            .title(p)
            .color(p.text),
    );
    ui.add_space(2.0);
    // Smaller than in Settings, so that all of it can be seen at once.
    let size = egui::TextStyle::Body.resolve(ui.style()).size;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.spacing_mut().button_padding = vec2(8.0, 3.0);
        ui.spacing_mut().interact_size.y = 24.0;
        show(ui, p, manner, size);
    });
    ui.add_space(4.0);
    // Above the example, which can be long.
    let done = ui.horizontal(|ui| {
        let done = theme::main_button(ui, p, "Save").clicked();
        if first {
            let text = "Change it at any time, here or in Settings.";
            ui.label(RichText::new(text).size(p.size.note).color(p.muted));
        }
        done
    });
    ui.add_space(4.0);
    example(ui, p, manner);
    done.inner
}

/// Buttons with answers. Returns what the clicked one says.
pub fn choices(
    ui: &mut egui::Ui,
    p: &Palette,
    choices: &[hubba_core::chat::Choice],
) -> Option<String> {
    let mut said = None;
    let mut button = |ui: &mut egui::Ui, choice: &hubba_core::chat::Choice, width: f32| {
        let text = RichText::new(&choice.label).color(p.text);
        let button = egui::Button::new(text)
            .truncate()
            .min_size(vec2(width, 34.0))
            .corner_radius(p.corner.button);
        let button = ui
            .add(button)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if button.clicked() {
            said = Some(choice.say.clone());
        }
    };
    let longest = choices.iter().map(|c| c.label.chars().count()).max();
    if longest.unwrap_or(0) > 16 {
        // One on each line, as wide as the chat.
        Frame::new().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for choice in choices {
                let width = ui.available_width();
                ui.horizontal(|ui| button(ui, choice, width));
            }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            for choice in choices {
                button(ui, choice, 64.0);
            }
        });
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pick_changes_the_example() {
        let mut seen = vec![example_text(&Manner::default())];
        for (gap, about) in GAPS.iter().enumerate() {
            let mut manner = Manner::default();
            manner.pick(gap, true);
            let text = example_text(&manner);
            assert!(!seen.contains(&text), "{}", about.name);
            seen.push(text);
        }
    }
}
