//! Networks: the strip that says whether hubba hides here, the page with every network this
//! computer has been on, and the question before trusting one or stopping (T-152, T-173).

use hubba_core::egui::{self, Align, Button, Frame, Layout, Margin, RichText, Stroke};
use hubba_core::theme::{self, FilledButton, Palette, ThemedText};
use hubba_core::time::{local_datetime, relative};
use hubba_core::{Banner, BannerTone, Mark};

use crate::service::{Command, NetworkView, Service, Status, Whereabouts};
use crate::ui::{UiState, View};

/// The wifi sign in the corner: always there, whatever page is shown.
pub fn mark(place: Whereabouts, n: &NetworkView) -> Mark {
    let (tone, what) = match place {
        Whereabouts::Trusted => (BannerTone::Good, "You trust this network."),
        Whereabouts::New => (
            BannerTone::Ask,
            "New network. hubba is hiding until you say if you trust it.",
        ),
        Whereabouts::NotTrusted => (
            BannerTone::Bad,
            "You don't trust this network, so hubba is hiding.",
        ),
    };
    Mark {
        tone,
        text: n.label.clone(),
        hover: format!("{}\n{what}\nClick to see your networks.", n.label),
    }
}

/// The strip along the top, only where hubba hides: one that is always there is soon not
/// seen anymore.
pub fn banner(place: Whereabouts, n: &NetworkView) -> Option<Banner> {
    let (tone, title, text, button) = match place {
        Whereabouts::Trusted => return None,
        Whereabouts::New => (
            BannerTone::Ask,
            "New network",
            "hubba is hiding until you answer. Your devices are paused.",
            "Is it yours?",
        ),
        Whereabouts::NotTrusted => (
            BannerTone::Bad,
            "Not trusted",
            "hubba is hiding. Your devices are paused.",
            "Trust…",
        ),
    };
    Some(Banner {
        tone,
        title: format!("{title}: {}", n.label),
        text: text.into(),
        button: button.into(),
    })
}

/// The page: where you are, then the others by what you said about them.
pub fn show(ui: &mut egui::Ui, p: &Palette, st: &Status, st_ui: &mut UiState) {
    ui.horizontal(|ui| {
        if ui
            .button("←  Devices")
            .on_hover_text("Back to Devices")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            st_ui.view = View::List;
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Networks").size(p.size.page).title(p));
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "hubba only works on networks you trust. On all others it hides and pauses contact with your devices.",
        )
        .color(p.muted),
    );
    let here = |n: &&NetworkView| n.here;
    let trusted = |n: &&NetworkView| !n.here && n.trusted == Some(true);
    let rest = |n: &&NetworkView| !n.here && n.trusted != Some(true);
    let all = &st.networks;
    section(
        ui,
        p,
        st_ui,
        "You are on",
        all.iter().filter(here).collect(),
    );
    if !all.iter().any(|n| n.here) {
        ui.add_space(14.0);
        ui.label(RichText::new("This computer isn't on a network.").color(p.muted));
    }
    section(
        ui,
        p,
        st_ui,
        "Trusted",
        all.iter().filter(trusted).collect(),
    );
    section(
        ui,
        p,
        st_ui,
        "Not trusted",
        all.iter().filter(rest).collect(),
    );
}

fn section(
    ui: &mut egui::Ui,
    p: &Palette,
    st_ui: &mut UiState,
    title: &str,
    list: Vec<&NetworkView>,
) {
    if list.is_empty() {
        return;
    }
    ui.add_space(14.0);
    theme::section_label(ui, p, title);
    ui.add_space(4.0);
    for n in list {
        theme::card(p, false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let (mark, color) = match n.trusted {
                                Some(true) => ("✓ Trusted", p.success),
                                Some(false) => ("✕ Not trusted", p.danger),
                                None if n.ask => ("? New", p.warning),
                                None => ("✕ Not used", p.muted),
                            };
                            ui.label(RichText::new(&n.label).bold(p));
                            ui.label(RichText::new(mark).size(p.size.note).color(color));
                        });
                        ui.label(RichText::new(about(n)).size(p.size.note).color(p.muted));
                    });
                },
                |ui| {
                    let trust = n.trusted != Some(true);
                    let label = if trust { "Trust…" } else { "Don't trust…" };
                    if ui
                        .button(label)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        st_ui.trust = Some((n.id.clone(), trust));
                    }
                },
            );
        });
        ui.add_space(8.0);
    }
}

/// The small line under a network's name.
fn about(n: &NetworkView) -> String {
    let mut parts = Vec::new();
    match n.router {
        // Without a name the label already says it.
        Some(r) if n.named => parts.push(format!("Router {r}")),
        Some(_) => {}
        None => parts.push("Nearly always something inside this computer".into()),
    }
    if n.trusted == Some(true) {
        // Only the day: "22 Dec 14:02", or with the year if it isn't this one.
        let at = local_datetime(n.since);
        let day: Vec<&str> = at.split(' ').filter(|w| !w.contains(':')).collect();
        parts.push(format!("Trusted since {}", day.join(" ")));
    }
    if !n.here {
        parts.push(format!("Last used {}", relative(n.last_seen)));
    }
    parts.join(" · ")
}

/// What others can do on a network where hubba shows itself, and what they can't.
const RISKS: [&str; 3] = [
    "see this computer's name and that it runs hubba",
    "ask to pair, hoping you click yes",
    "try to disturb the connection between your devices",
];
const SAFE: &str = "They can't read your tasks, files or clipboard: everything is encrypted, and only devices you paired get in. Say yes only at home, or where you trust everyone on the network.";

/// The second click: "are you sure?", on top of whatever page is shown.
pub fn dialogs(ui: &mut egui::Ui, service: &Service, st_ui: &mut UiState) {
    let focused = ui.input(|i| i.focused);
    if let Some((Whereabouts::New, n)) = service.whereabouts().filter(|_| focused) {
        // The strip asks: no notification needed.
        service.sees_question(&n.id);
    }
    let Some((id, trust)) = st_ui.trust.clone() else {
        return;
    };
    let st = service.status();
    let Some(n) = st.networks.iter().find(|n| n.id == id) else {
        st_ui.trust = None;
        return;
    };
    let p = theme::palette(ui.ctx());
    // `Some(true)`: do it. `Some(false)`: the other button.
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("hubba-trust-network"))
        .frame(
            Frame::new()
                .fill(p.panel)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(p.corner.dialog)
                .inner_margin(Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            let title = if trust {
                format!("Do you trust {}?", n.in_words())
            } else {
                format!("Stop trusting {}?", n.in_words())
            };
            ui.label(RichText::new(title).size(p.size.section).title(&p));
            ui.add_space(8.0);
            if trust {
                ui.label("If you do, others on this network can:");
                ui.add_space(4.0);
                for r in RISKS {
                    ui.label(format!("  •  {r}"));
                }
                ui.add_space(6.0);
                ui.label(RichText::new(SAFE).color(p.muted));
            } else {
                let what = if n.here {
                    "hubba hides on this network at once, and pauses contact with your other devices. You can trust it again later."
                } else {
                    "Next time you are on this network hubba hides, and pauses contact with your other devices. You can trust it again later."
                };
                ui.label(RichText::new(what).color(p.muted));
            }
            ui.add_space(14.0);
            let (stay, go) = if trust {
                ("No, stay hidden", "Yes, I trust it")
            } else {
                ("Cancel", "Stop trusting it")
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let order = if trust {
                    [(stay, false), (go, true)]
                } else {
                    [(go, true), (stay, false)]
                };
                for (label, yes) in order {
                    // The safe answer is the one that stands out.
                    let strong = yes != trust;
                    let b = if strong {
                        Button::new(
                            RichText::new(label)
                                .color(p.on_fill)
                                .bold(&p),
                        )
                        .filled(&p, p.accent)
                    } else {
                        Button::new(label)
                    };
                    if ui
                        .add(b.corner_radius(p.corner.button))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        answer = Some(yes);
                    }
                }
            });
        });
    match answer {
        Some(true) => service.send(Command::TrustNetwork(id, trust)),
        // "No" to a new network is an answer too: hubba doesn't ask again.
        Some(false) if trust && n.trusted.is_none() => {
            service.send(Command::TrustNetwork(id, false));
        }
        _ => {}
    }
    if answer.is_some() || modal.should_close() {
        st_ui.trust = None;
    }
}
