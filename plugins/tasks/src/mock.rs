//! Mockups of the board picker (T-270). Never merged.
use hubba_core::egui::{self, vec2, Color32, RichText, TextEdit};
use hubba_core::theme::{self, Palette};

const PAD: f32 = 8.0;
/// name, tasks, waiting, private. Most recently used first.
const B: [(&str, usize, usize, bool); 6] = [
    ("Hubba", 14, 0, false),
    ("TFM Leaderboard", 4, 0, false),
    ("Hubba Agenter", 5, 1, false),
    ("IDEAS", 1, 0, true),
    ("Privat", 1, 1, false),
    ("TFM Agenter", 0, 0, false),
];

fn row(ui: &mut egui::Ui, p: &Palette, i: usize, on: bool, dim: bool) {
    let (name, n, w, private) = B[i];
    let h = 30.0;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::click());
    if on {
        ui.painter()
            .rect_filled(r, p.corner.button, p.accent.gamma_multiply(0.28));
    }
    let y = r.center().y;
    let c = if dim { p.muted } else { p.text };
    let t = ui.painter().text(
        egui::pos2(r.left() + PAD, y),
        egui::Align2::LEFT_CENTER,
        name,
        p.bold_font(p.size.body),
        c,
    );
    if private {
        ui.painter().text(
            egui::pos2(t.right() + 8.0, y),
            egui::Align2::LEFT_CENTER,
            "🔒",
            egui::FontId::proportional(11.0),
            p.muted,
        );
    }
    let f = egui::TextStyle::Button.resolve(ui.style());
    let at = egui::pos2(r.right() - PAD, y);
    ui.painter()
        .text(at, egui::Align2::RIGHT_CENTER, n.to_string(), f, p.muted);
    if w > 0 {
        theme::waiting_count(ui.painter(), p, at - vec2(32.0, 0.0), w, 0.0);
    }
}

fn icon(ui: &mut egui::Ui, p: &Palette, s: &str, c: Color32, size: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(30.0, 28.0), egui::Sense::click());
    let f = egui::FontId::proportional(size);
    let _ = p;
    ui.painter()
        .text(r.center(), egui::Align2::CENTER_CENTER, s, f, c);
}

fn search(ui: &mut egui::Ui, w: f32) {
    let mut s = String::new();
    let e = TextEdit::singleline(&mut s)
        .hint_text("Find board…")
        .margin(vec2(PAD, 5.0));
    ui.add(e.desired_width(w - 2.0 * PAD));
}

/// "3 more", with what waits on the hidden ones.
fn more(ui: &mut egui::Ui, p: &Palette, text: &str, mark: bool, center: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), egui::Sense::click());
    let f = egui::FontId::proportional(p.size.note);
    let (at, al) = if center {
        (r.center(), egui::Align2::CENTER_CENTER)
    } else {
        (
            egui::pos2(r.left() + PAD, r.center().y),
            egui::Align2::LEFT_CENTER,
        )
    };
    ui.painter().text(at, al, text, f, p.muted);
    if mark {
        let at = egui::pos2(r.right() - PAD - 32.0, r.center().y);
        theme::waiting_count(ui.painter(), p, at, 1, 0.0);
    }
}

fn right(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let l = egui::Layout::right_to_left(egui::Align::Center);
    ui.with_layout(l, add);
}

fn text(ui: &mut egui::Ui, s: &str, size: f32, c: Color32) {
    ui.add_space(PAD);
    ui.label(RichText::new(s).size(size).color(c));
}

pub fn show(ui: &mut egui::Ui, p: &Palette, v: &str) {
    ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
    ui.spacing_mut().button_padding = vec2(PAD, 5.0);
    ui.set_width(if v == "8" { 252.0 } else { 236.0 });
    let red = p.danger.gamma_multiply(0.7);
    let w = ui.available_width();
    let three = |ui: &mut egui::Ui| (0..3).for_each(|i| row(ui, p, i, i == 0, false));
    let foot = |ui: &mut egui::Ui| {
        ui.separator();
        ui.horizontal(|ui| {
            icon(ui, p, "+", p.accent, 18.0);
            right(ui, |ui| icon(ui, p, "🗑", red, 14.0));
        });
    };
    match v {
        // Search, three, arrow row, two icons at the bottom.
        "1" => {
            search(ui, w);
            ui.add_space(4.0);
            three(ui);
            more(ui, p, "⏷  3 more", true, false);
            foot(ui);
        }
        // Everything small in one bottom bar, the arrow in the middle.
        "2" => {
            three(ui);
            ui.separator();
            ui.horizontal(|ui| {
                icon(ui, p, "+", p.accent, 18.0);
                ui.add_space(w / 2.0 - 53.0);
                icon(ui, p, "⏷", p.muted, 14.0);
                right(ui, |ui| icon(ui, p, "🗑", red, 14.0));
            });
        }
        // "+" beside the search field, trash at the bottom with the arrow.
        "3" => {
            ui.horizontal(|ui| {
                search(ui, w - 34.0);
                icon(ui, p, "+", p.accent, 18.0);
            });
            ui.add_space(4.0);
            three(ui);
            ui.separator();
            ui.horizontal(|ui| {
                text(ui, "⏷  All boards", p.size.note, p.muted);
                let at = ui.cursor().left_center() + vec2(16.0, 6.0);
                theme::waiting_count(ui.painter(), p, at, 1, 0.0);
                right(ui, |ui| icon(ui, p, "🗑", red, 14.0));
            });
        }
        // Headings, no search until opened.
        "4" => {
            text(ui, "RECENT", p.size.small, p.muted);
            three(ui);
            more(ui, p, "⏷  3 more", true, false);
            ui.separator();
            ui.horizontal(|ui| {
                text(ui, "+  New board", p.size.note, p.accent);
                right(ui, |ui| icon(ui, p, "🗑", red, 14.0));
            });
        }
        // The open board is in the title already: only the others.
        "5" => {
            search(ui, w);
            ui.add_space(4.0);
            (1..4).for_each(|i| row(ui, p, i, false, false));
            more(ui, p, "⏷  2 more", true, false);
            foot(ui);
        }
        // Search at the bottom, between the icons.
        "6" => {
            three(ui);
            more(ui, p, "⏷  3 more", true, false);
            ui.separator();
            ui.horizontal(|ui| {
                icon(ui, p, "+", p.accent, 18.0);
                search(ui, w - 72.0);
                icon(ui, p, "🗑", red, 14.0);
            });
        }
        // "+" and trash in the search row, nothing at the bottom.
        "7" => {
            ui.horizontal(|ui| {
                search(ui, w - 68.0);
                icon(ui, p, "+", p.accent, 18.0);
                icon(ui, p, "🗑", red, 14.0);
            });
            ui.add_space(4.0);
            three(ui);
            more(ui, p, "⏷  3 more", true, false);
        }
        // Tiles.
        "8" => {
            search(ui, w);
            ui.add_space(4.0);
            for pair in [[0, 1], [2, 3]] {
                ui.horizontal(|ui| {
                    for i in pair {
                        let (r, _) =
                            ui.allocate_exact_size(vec2(124.0, 58.0), egui::Sense::click());
                        let fill = if i == 0 {
                            p.accent.gamma_multiply(0.28)
                        } else {
                            p.chip
                        };
                        ui.painter().rect_filled(r, p.corner.button, fill);
                        let a = r.left_top() + vec2(9.0, 9.0);
                        let f = p.bold_font(p.size.note);
                        ui.painter()
                            .text(a, egui::Align2::LEFT_TOP, B[i].0, f, p.text);
                        let n = egui::FontId::proportional(p.size.small);
                        let s = format!("{} tasks", B[i].1);
                        ui.painter().text(
                            a + vec2(0.0, 23.0),
                            egui::Align2::LEFT_TOP,
                            s,
                            n,
                            p.muted,
                        );
                        if B[i].2 > 0 {
                            let at = r.right_bottom() - vec2(16.0, 16.0);
                            theme::waiting_count(ui.painter(), p, at, 1, 0.0);
                        }
                    }
                });
            }
            more(ui, p, "⏷  2 more", true, false);
            foot(ui);
        }
        // Round two: 5 with a grey bin and a lower footer; 11 with words; 13 opened.
        "10" | "11" | "13" => {
            search(ui, w);
            ui.add_space(4.0);
            if v == "13" {
                (0..6).for_each(|i| row(ui, p, i, i == 0, false));
                more(ui, p, "⏶  Fewer", false, false);
            } else {
                (1..4).for_each(|i| row(ui, p, i, false, false));
                more(ui, p, "⏷  2 more", true, false);
            }
            ui.add(egui::Separator::default().spacing(4.0));
            ui.horizontal(|ui| {
                if v == "11" {
                    text(ui, "+  New board", p.size.note, p.accent);
                } else {
                    icon(ui, p, "+", p.accent, 18.0);
                }
                right(ui, |ui| icon(ui, p, "🗑", p.muted, 14.0));
            });
        }
        "12" => {
            ui.horizontal(|ui| {
                search(ui, w - 68.0);
                icon(ui, p, "+", p.accent, 18.0);
                icon(ui, p, "🗑", p.muted, 14.0);
            });
            ui.add_space(4.0);
            (1..4).for_each(|i| row(ui, p, i, false, false));
            more(ui, p, "⏷  2 more", true, false);
        }
        // Version 1 after a press on the arrow.
        _ => {
            search(ui, w);
            ui.add_space(4.0);
            (0..6).for_each(|i| row(ui, p, i, i == 0, false));
            more(ui, p, "⏶  Fewer", false, false);
            foot(ui);
        }
    }
}
