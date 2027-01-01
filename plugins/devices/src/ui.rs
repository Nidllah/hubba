//! The Devices page: this computer, paired devices (settings in a panel from the right),
//! devices found on the network, transfers. Only draws and sends commands; all decisions are in
//! `service.rs`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hubba_core::edit::{self, Left};
use hubba_core::egui::{
    self, Align, Button, Color32, CornerRadius, Frame, Layout, Margin, ProgressBar, Rect, RichText,
    ScrollArea, Sense, Stroke, TextEdit, UiBuilder,
};
use hubba_core::signs;
use hubba_core::theme::{self, FilledButton, Palette, ThemedText};
use hubba_core::time::relative;

use crate::battery::Battery;
use crate::commands::{self, Run};
use crate::model::{human_size, Access, Script};
use crate::service::{
    Command, Compat, DeviceView, FailedLink, Notice, Pairing, Service, Status, TransferState,
    TransferView, Whereabouts,
};
use crate::wire::ScriptInfo;

/// Which page of Devices is open.
#[derive(Default, Clone, PartialEq, Debug)]
pub enum View {
    #[default]
    List,
    ThisComputer,
    Device(String),
    /// Browsing a paired device's files (the folder is [`UiState::files_path`]).
    Files(String),
    /// The networks this computer has been on (see `networks_ui`).
    Networks,
}

#[derive(Default)]
pub struct UiState {
    pub view: View,
    /// What the side panel showed last, so it can slide out after closing.
    panel_last: View,
    /// Files dropped where it wasn't clear which device should get them.
    dropped: Vec<PathBuf>,
    /// Where each paired card was drawn last frame, to know which card files land on.
    card_rects: Vec<(String, Rect)>,
    address: String,
    show_address: bool,
    /// "Add a device" was clicked: show what was found, also while that is nothing.
    adding: bool,
    renaming: Option<String>,
    confirm_unpair: Option<String>,
    /// The device being paired, until the person is done with [`paired_dialog`].
    pairing: Option<String>,
    /// "Restart …?": the device and the command waiting for an answer.
    confirm_run: Option<(String, Run)>,
    /// "Are you sure?" about a network: its id, and whether to trust it or stop.
    pub trust: Option<(String, bool)>,
    /// The network sign's box asks "Stop trusting it?".
    pub stop_trusting: bool,
    /// "Open link there" field: (device id, what is typed).
    link: (String, String),
    /// The link sent last, as `link`, and [`FailedLink::count`] then: it goes back in the
    /// field if it couldn't be opened.
    link_sent: Option<(String, String, u64)>,
    /// "Add a command" form: name and what to run.
    new_script: (String, String),
    /// "My commands" in this computer's settings is unfolded.
    commands_open: bool,
    /// "Refresh" was clicked: show that we're looking until then.
    searching_until: Option<Instant>,
    /// This computer's addresses on the network, and when they were read.
    addresses: Option<(Instant, Vec<String>)>,
    /// The "Arrange screens" window is open.
    arrange_open: bool,
    /// A device's screen being dragged there: its id, top-left corner (desktop px), and
    /// where on it the pointer grabbed it (canvas points from its corner).
    arrange_drag: Option<(String, egui::Pos2, egui::Vec2)>,
    /// Where a screen was just dropped, shown until the service has it.
    arrange_dropped: Option<(String, (i32, i32), Instant)>,
    /// The canvas' scale and origin, kept still while dragging (it would otherwise
    /// re-fit around the moving screen and run away from the pointer).
    arrange_view: Option<(f32, egui::Pos2)>,
    /// The Files page: the folders shown on each side, and how the user got there.
    pub(crate) files: crate::files_ui::FilesState,
}

impl UiState {
    /// Put the link that was sent back in its field if it couldn't be opened, unless
    /// something else is written there by now.
    fn link_back(&mut self, failed: &FailedLink) {
        let ours = |(device, url, count): &mut (String, String, u64)| {
            failed.count > *count && *device == failed.device && *url == failed.url
        };
        if let Some((device, url, _)) = self.link_sent.take_if(ours) {
            if self.link.1.trim().is_empty() {
                self.link = (device, url);
            }
        }
    }

    /// Open a paired device's page (from the global search).
    pub fn open_device(&mut self, id: &str) {
        self.go_to_location(id);
    }

    /// Where the page is, for back/forward (T-71): "" = list, "@this" = this computer.
    pub fn location(&self) -> String {
        match &self.view {
            View::List => String::new(),
            View::ThisComputer => "@this".into(),
            View::Networks => "@networks".into(),
            View::Device(id) => id.clone(),
            View::Files(id) => format!("@files:{id}:{}", self.files.location()),
        }
    }

    /// Show a folder on a device's Files page.
    pub(crate) fn open_folder(&mut self, id: &str, path: String) {
        self.view = View::Files(id.to_owned());
        self.files.open(id, path);
    }

    pub fn go_to_location(&mut self, location: &str) {
        if let Some((id, path)) = location
            .strip_prefix("@files:")
            .and_then(|rest| rest.split_once(':'))
        {
            self.files.go_to_location(id, path);
            self.view = View::Files(id.to_owned());
            return;
        }
        self.view = match location {
            "" => View::List,
            "@this" => View::ThisComputer,
            "@networks" => View::Networks,
            id => View::Device(id.to_owned()),
        };
    }

    fn addresses(&mut self) -> String {
        let stale = self
            .addresses
            .as_ref()
            .is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(10));
        if stale {
            self.addresses = Some((Instant::now(), local_addresses()));
        }
        self.addresses
            .as_ref()
            .map_or_default(|(_, a)| a.join(", "))
    }
}

/// Files are being dragged over the window: how many, and where the pointer is (if the
/// system can tell us, see `cursor.rs`).
#[derive(Clone, Copy)]
pub(crate) struct Drag {
    pub files: usize,
    pub pos: Option<egui::Pos2>,
}

fn drag_state(ctx: &egui::Context) -> Option<Drag> {
    let files = ctx.input(|i| i.raw.hovered_files.len());
    if files == 0 {
        return None;
    }
    // The window gets no events while a file hovers, so keep looking.
    ctx.request_repaint_after(Duration::from_millis(50));
    Some(Drag {
        files,
        pos: crate::cursor::pointer_in_window(ctx),
    })
}

pub(crate) fn local_addresses() -> Vec<String> {
    let mut v: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() && !a.ip.is_link_local() => {
                Some(a.ip.to_string())
            }
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn not_running(ui: &mut egui::Ui, error: Option<&str>) {
    let p = theme::palette(ui.ctx());
    page(ui, |ui| {
        ui.label(RichText::new("Devices").size(p.size.page).title(&p));
        ui.add_space(8.0);
        match error {
            Some(e) => ui.label(RichText::new(format!("Could not start: {e}")).color(p.warning)),
            None => ui.label(RichText::new("Starting…").color(p.muted)),
        };
    });
}

fn page(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(28, 22))
            .show(ui, |ui| {
                // The space we get can be wider than the window: stay inside what's visible.
                let visible = ui.clip_rect().right() - ui.max_rect().left() - 28.0;
                ui.set_max_width(visible.clamp(200.0, 900.0));
                add(ui);
            });
        hubba_core::focus::follow(ui);
    });
}
pub fn show(ui: &mut egui::Ui, service: &Service, st_ui: &mut UiState) {
    let p = theme::palette(ui.ctx());
    let st = service.status();
    let send = |c: Command| service.send(c);
    let page_rect = ui.max_rect().intersect(ui.clip_rect());

    // A device that went away (unpaired, maybe by an agent): close its panel.
    if let View::Device(id) | View::Files(id) = &st_ui.view {
        if !st.devices.iter().any(|d| d.paired && &d.id == id) {
            st_ui.view = View::List;
        }
    }
    // Asked before drawing: what closes on Esc is up to what was open.
    let esc = edit::esc_closes(ui.ctx());
    if st_ui.view == View::Networks && esc {
        st_ui.view = View::List;
    }
    if st_ui.view == View::Networks {
        pairing_dialogs(ui, &p, &st, st_ui, &send);
        page(ui, |ui| crate::networks_ui::show(ui, &p, &st, st_ui));
        return;
    }
    let drag = drag_state(ui.ctx());
    handle_drops(ui, &st, st_ui, &send);
    if let View::Files(id) = st_ui.view.clone() {
        if let Some(d) = st.devices.iter().find(|d| d.id == id) {
            pairing_dialogs(ui, &p, &st, st_ui, &send);
            crate::files_ui::show(ui, &p, &st, d, st_ui, drag, &send);
            return;
        }
    }
    pairing_dialogs(ui, &p, &st, st_ui, &send);
    drop_chooser(ui, &st, st_ui, &send);
    arrange_dialog(ui, &p, &st, st_ui, &send);
    let asking = st_ui.confirm_run.is_some();
    run_dialog(ui, &p, &st, st_ui, &send);

    let before = st_ui.view.clone();
    page(ui, |ui| list(ui, &p, &st, st_ui, drag, &send));
    let panel = Panel {
        page: page_rect,
        before,
        esc,
        // Clicks belong to the question, also the one that answered it.
        asking: asking || st_ui.confirm_run.is_some(),
    };
    side_panel(ui, &p, &st, st_ui, &panel, &send);
}

/// What the side panel needs to know from before the page was drawn.
struct Panel {
    /// Where the page is.
    page: Rect,
    /// What was open.
    before: View,
    /// Esc was pressed, and is the panel's to act on.
    esc: bool,
    /// "Restart …?" is showing.
    asking: bool,
}

/// This computer's or a paired device's settings, in a panel sliding in from the right
/// over the list (like a task on the Tasks page). ✕, Esc or a click beside it closes it.
fn side_panel(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    panel: &Panel,
    send: &dyn Fn(Command),
) {
    let page_rect = panel.page;
    let open = st_ui.view != View::List;
    if open {
        st_ui.panel_last = st_ui.view.clone();
    }
    let shown = ui
        .ctx()
        .animate_bool(egui::Id::unique("devices-panel-slide"), open);
    if shown <= 0.0 {
        return;
    }
    ui.painter().rect_filled(
        page_rect,
        0.0,
        Color32::from_black_alpha((70.0 * shown) as u8),
    );
    let w = (page_rect.width() * 0.9).clamp(300.0, 420.0);
    let x = page_rect.right() - w * shown;
    hubba_core::plugin::side_panel(ui.ctx(), w * shown);
    let rect = Rect::from_min_size(
        egui::pos2(x, page_rect.top()),
        egui::vec2(w, page_rect.height()),
    );
    // While a question is up, clicks belong to it.
    let dialog = st_ui.confirm_unpair.is_some() || panel.asking;
    let mut close = false;
    egui::Area::new(egui::Id::unique("devices-panel"))
        .order(egui::Order::Middle)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            let frame = Frame::new()
                .fill(p.side)
                .inner_margin(Margin::same(20))
                .stroke(Stroke::new(1.0, p.line))
                .shadow(egui::Shadow {
                    offset: [-6, 0],
                    blur: 18,
                    spread: 0,
                    color: p.shadow,
                });
            theme::pane(ui, p, frame, |ui| {
                ui.set_width(w - 40.0);
                ui.set_height(page_rect.height() - 40.0);
                ui.visuals_mut().extreme_bg_color = p.field_on_panel();
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    match st_ui.panel_last.clone() {
                        View::ThisComputer => {
                            close = this_computer_page(ui, p, st, st_ui, send);
                        }
                        View::Device(id) => {
                            if let Some(d) = st.devices.iter().find(|d| d.id == id) {
                                close = device_page(ui, p, st, d, st_ui, send);
                            }
                        }
                        View::List | View::Files(_) | View::Networks => {}
                    }
                    hubba_core::focus::follow(ui);
                });
            });
        });
    // A click beside the panel closes it, unless that click opened another device.
    let clicked_beside = ui.input(|i| {
        i.pointer.primary_clicked()
            && i.pointer
                .interact_pos()
                .is_some_and(|pos| page_rect.contains(pos) && !rect.contains(pos))
    });
    if open && (close || panel.esc || (clicked_beside && !dialog && st_ui.view == panel.before)) {
        st_ui.view = View::List;
        st_ui.confirm_unpair = None;
        st_ui.renaming = None;
    }
}

/// How long a notice shows, in seconds.
const NOTICE_SHOWS: i64 = 20;
/// The same for "Clipboard from Laptop".
const CLIPBOARD_SHOWS: i64 = 60;

/// Is `n` still to be shown? Then the page is drawn again when it no longer is.
fn is_fresh(ctx: &egui::Context, n: &Notice, shows: i64) -> bool {
    let left = shows - (hubba_core::time::now_unix() - n.at);
    if left > 0 {
        ctx.request_repaint_after(Duration::from_secs(left.unsigned_abs()));
    }
    left > 0
}

fn fresh_clipboard<'a>(ctx: &egui::Context, st: &'a Status) -> Option<&'a Notice> {
    let n = st.last_clipboard_from.as_ref()?;
    is_fresh(ctx, n, CLIPBOARD_SHOWS).then_some(n)
}

/// "Clipboard from Laptop 5 s ago".
fn clipboard_text(n: &Notice) -> String {
    format!("{} {}", n.text, relative(n.at))
}

/// What goes wrong right now, and stays until it is put right.
fn problems(ui: &mut egui::Ui, p: &Palette, st: &Status) {
    for problem in &st.problems {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("⚠ {problem}")).color(p.warning));
    }
}

/// Warnings and short-lived notices ("Sent photo.jpg to Laptop"), below a page.
pub(crate) fn notices(ui: &mut egui::Ui, p: &Palette, st: &Status) {
    problems(ui, p, st);
    let newest = st.notices.last();
    if let Some(n) = newest.filter(|n| is_fresh(ui.ctx(), n, NOTICE_SHOWS)) {
        ui.add_space(6.0);
        ui.label(RichText::new(&n.text).color(p.muted));
    }
    if let Some(n) = fresh_clipboard(ui.ctx(), st) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(clipboard_text(n))
                .size(p.size.note)
                .color(p.muted),
        );
    }
}

/// Is `n` shown on its device's card? Only a connected device's card has a line for it.
fn on_a_card(st: &Status, n: &Notice) -> bool {
    let shows = |d: &DeviceView| d.paired && d.connected && n.about.as_ref() == Some(&d.id);
    st.devices.iter().any(shows)
}

/// What a connected device's card says instead of "Drop files here to send them": the
/// newest notice about that device, for a while.
fn card_notice(ctx: &egui::Context, st: &Status, id: &str) -> Option<String> {
    let about = |n: &&Notice| n.about.as_deref() == Some(id);
    let newest = st.notices.iter().rev().find(about);
    let newest = newest.filter(|n| is_fresh(ctx, n, NOTICE_SHOWS));
    match (newest, fresh_clipboard(ctx, st).filter(about)) {
        (Some(n), Some(clip)) if clip.at > n.at => Some(clipboard_text(clip)),
        (Some(n), _) => Some(n.text.clone()),
        (None, clip) => clip.map(clipboard_text),
    }
}

/// One line of text in a place that is kept for it: takes no room, so nothing moves when
/// it comes and goes. Cut off if it is too long, and whole when pointed at.
fn notice_line(ui: &mut egui::Ui, rect: Rect, align: Align, text: RichText) {
    let layout = match align {
        Align::Max => Layout::right_to_left(Align::Center),
        _ => Layout::left_to_right(Align::Center),
    };
    let mut line = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    line.add(egui::Label::new(text).truncate());
}

/// Room for "Refresh", also while it says "Searching…".
const REFRESH_W: f32 = 100.0;
/// Room for the heading "This computer".
const HEADING_W: f32 = 130.0;

fn list(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    drag: Option<Drag>,
    send: &dyn Fn(Command),
) {
    egui::Sides::new().show(
        ui,
        |ui| ui.label(RichText::new("Devices").size(p.size.page).title(p)),
        |ui| {
            // Its own button (T-108): arranging is setup for all your devices, not a
            // setting of this computer.
            let b = ui
                .button(RichText::new("Arrange screens").size(p.size.row))
                .on_hover_text("Where your devices' screens sit next to each other")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if b.clicked() {
                st_ui.arrange_open = true;
            }
        },
    );
    if let Some((id, name)) = &st.controlled_by {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("●").color(p.accent));
            ui.label(format!("{name} is controlling this computer"));
            let stop = ui
                .button("Stop")
                .on_hover_text(format!("{name} may not control this computer anymore (you can turn it on again on its page)"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if stop.clicked() {
                send(Command::SetAccess(id.clone(), Access::Control, false));
            }
        });
    }
    problems(ui, p, st);

    ui.add_space(14.0);
    let top = ui.cursor().top();
    theme::section_label(ui, p, "This computer");
    // What isn't about a device with a card stands to the right of that heading.
    let newest = st.notices.iter().rev().find(|n| !on_a_card(st, n));
    if let Some(n) = newest.filter(|n| is_fresh(ui.ctx(), n, NOTICE_SHOWS)) {
        let row = Rect::from_x_y_ranges(
            ui.max_rect().left() + HEADING_W..=ui.max_rect().right(),
            top..=ui.min_rect().bottom(),
        );
        let text = RichText::new(&n.text).size(p.size.note).color(p.text);
        notice_line(ui, row, Align::Max, text);
    }
    ui.add_space(4.0);
    this_computer_card(ui, p, st, st_ui);

    ui.add_space(14.0);
    theme::section_label(ui, p, "Paired");
    ui.add_space(4.0);
    let paired: Vec<&DeviceView> = st.devices.iter().filter(|d| d.paired).collect();
    if paired.is_empty() {
        ui.label(
            RichText::new(if is_hiding(st) {
                "No paired devices yet."
            } else {
                "No paired devices yet. Open hubba on your other computer, then pair with it below."
            })
            .color(p.muted),
        );
    }
    st_ui.card_rects.clear();
    for d in &paired {
        let rect = paired_card(ui, p, d, st, st_ui, drag, send);
        st_ui.card_rects.push((d.id.clone(), rect));
        ui.add_space(8.0);
    }

    transfers(ui, p, st, send);

    ui.add_space(14.0);
    let found: Vec<&DeviceView> = st.devices.iter().filter(|d| !d.paired).collect();
    let hiding = is_hiding(st);
    // Everything is paired and nothing new is there: only a way to start.
    let trusted = matches!(st.whereabouts(), Some((Whereabouts::Trusted, _)));
    if trusted && found.is_empty() && !paired.is_empty() && !st_ui.adding {
        ui.horizontal(|ui| {
            let add = Button::new("+  Add a device");
            if ui
                .add(add)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                st_ui.adding = true;
                send(Command::Rescan);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh_button(ui, p, st_ui, send);
            });
        });
        return;
    }
    theme::section_label(ui, p, "Found on this network");
    ui.add_space(4.0);
    if found.is_empty() {
        let text = match st.whereabouts() {
            Some((Whereabouts::Trusted, _)) => {
                "Looking… Open hubba on the other computer, and it shows up here."
            }
            None => "This computer isn't on a network.",
            _ => "hubba is hiding, so it doesn't look for other computers here.",
        };
        ui.label(RichText::new(text).color(p.muted));
    }
    for d in found {
        found_row(ui, p, d, send);
        ui.add_space(6.0);
    }
    ui.add_space(4.0);
    if hiding {
        // Nothing to search for until the person trusts the network.
        let link = "Choose which networks hubba may use";
        if theme::text_button_first(ui, link, p.size.note, theme::Tone::Link).clicked() {
            st_ui.view = View::Networks;
        }
        return;
    }
    let mut refresh_fits = true;
    ui.horizontal(|ui| {
        if st_ui.show_address {
            ui.label(RichText::new("Connect by address:").color(p.muted))
                .on_hover_text(
                    "Use the address shown under This computer on the other computer. If \
                     that doesn't work either, check the firewall (see the README).",
                );
            let field = ui.add(
                TextEdit::singleline(&mut st_ui.address)
                    .hint_text("192.168.1.20")
                    .desired_width(140.0),
            );
            let left = edit::left(&field);
            let entered = left == Some(Left::Enter);
            if (ui.button("Connect").clicked() || entered) && !st_ui.address.trim().is_empty() {
                send(Command::ConnectTo(std::mem::take(&mut st_ui.address)));
            }
            if ui.button("Cancel").clicked() || left == Some(Left::Esc) {
                st_ui.show_address = false;
            }
        } else if theme::text_button_first(
            ui,
            "Not showing up? Connect by address",
            p.size.note,
            theme::Tone::Link,
        )
        .clicked()
        {
            st_ui.show_address = true;
        }
        // In a narrow window the address takes the whole line: then it goes below.
        refresh_fits = ui.available_width() >= REFRESH_W;
        if refresh_fits {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh_button(ui, p, st_ui, send);
            });
        }
    });
    if !refresh_fits {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                refresh_button(ui, p, st_ui, send);
            });
        });
    }
}

/// Is this computer only on networks the person doesn't trust (or hasn't answered about)?
fn is_hiding(st: &Status) -> bool {
    matches!(
        st.whereabouts(),
        Some((Whereabouts::New | Whereabouts::NotTrusted, _))
    )
}

fn refresh_button(ui: &mut egui::Ui, p: &Palette, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    let searching = st_ui.searching_until.is_some_and(|t| Instant::now() < t);
    if searching {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        ui.label(RichText::new("Searching…").size(p.size.note).color(p.muted));
        ui.spinner();
        return;
    }
    // It lies out on the page, where a theme's picture can have a line right behind it.
    let back = ui.painter().add(egui::Shape::Noop);
    let refresh = theme::text_button(ui, "⟳  Refresh", p.size.note, theme::Tone::Quiet);
    if p.glass.is_some() {
        let shape = p.panel_back(refresh.rect, p.corner.button, p.button);
        ui.painter().set(back, shape);
    }
    if refresh
        .on_hover_text(
            "Look for your other computers again and reconnect to paired ones. \
             Use it if a computer with hubba open doesn't show up.",
        )
        .clicked()
    {
        send(Command::Rescan);
        st_ui.searching_until = Some(Instant::now() + Duration::from_secs(4));
    }
}

/// A card that opens something when clicked anywhere that isn't one of its buttons.
/// Returns the card's rect and whether it was clicked.
fn clickable_card(
    ui: &mut egui::Ui,
    p: &Palette,
    fill: Color32,
    selected: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> (Rect, bool) {
    let r = ui.scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
        let hovered = ui.response().contains_pointer();
        let stroke = if selected {
            p.accent
        } else if hovered {
            p.muted
        } else {
            p.sheet_line
        };
        let frame = Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(p.corner.card)
            .inner_margin(Margin::symmetric(14, 10));
        theme::pane(ui, p, frame, |ui| {
            ui.set_width(ui.available_width());
            // A click on a text is a click on the card.
            ui.style_mut().interaction.selectable_labels = false;
            add(ui);
        });
    });
    let clicked = r.response.clicked();
    let rect = r.response.rect;
    if r.response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (rect, clicked)
}

/// The arrow at the end of a card: it can be opened (T-268).
fn opens_arrow(ui: &mut egui::Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 16.0), Sense::hover());
    theme::chevron(ui.painter(), rect.center(), false, p.muted);
}

/// The network this computer is on and what the person said about it, in a few words: a
/// mark with its colour, and the text after it.
fn network_in_short(p: &Palette, st: &Status) -> (Option<(&'static str, Color32)>, String) {
    match st.whereabouts() {
        Some((Whereabouts::Trusted, n)) => {
            (Some(("✔", p.success)), format!("{}, trusted", n.label))
        }
        Some((Whereabouts::New, n)) => (Some(("?", p.warning)), format!("{}, new", n.label)),
        Some((Whereabouts::NotTrusted, n)) => {
            (Some(("✕", p.danger)), format!("{}, not trusted", n.label))
        }
        None => (None, "not on a network".into()),
    }
}

fn this_computer_card(ui: &mut egui::Ui, p: &Palette, st: &Status, st_ui: &mut UiState) {
    let dir = st.download_dir.display().to_string();
    let selected = st_ui.view == View::ThisComputer;
    let (_, clicked) = clickable_card(ui, p, p.sheet, selected, |ui| {
        ui.horizontal(|ui| {
            device_icon(ui, p, None);
            ui.vertical(|ui| {
                name_row(ui, p, &st.my_name, st.battery);
                let font = egui::FontId::proportional(p.size.note);
                let fmt = |color| egui::TextFormat::simple(font.clone(), color);
                let mut line = egui::text::LayoutJob::default();
                let (mark, place) = network_in_short(p, st);
                if let Some((mark, color)) = mark {
                    line.append(mark, 0.0, fmt(color));
                    line.append(" ", 0.0, fmt(p.muted));
                }
                let files = format!("{place} · files go to {}", short_path(&dir));
                line.append(&files, 0.0, fmt(p.muted));
                ui.label(line).on_hover_text(&dir);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                opens_arrow(ui, p);
            });
        });
    });
    if clicked {
        st_ui.view = View::ThisComputer;
    }
}

/// "…/Downloads/hubba" instead of the whole path.
pub(crate) fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        return path.to_owned();
    }
    format!("…/{}", parts[parts.len() - 2..].join("/"))
}

/// One paired device: status, the quick actions (send files, send clipboard, ··· for
/// commands and links) and a drop target for files. Clicking it opens its panel.
fn paired_card(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    st: &Status,
    st_ui: &mut UiState,
    drag: Option<Drag>,
    send: &dyn Fn(Command),
) -> Rect {
    let fill = if d.connected { p.sheet } else { p.column };
    let mut open = false;
    let compact = ui.available_width() < 600.0;
    let selected = st_ui.view == View::Device(d.id.clone());
    let notice = card_notice(ui.ctx(), st, &d.id);
    let (rect, clicked) = clickable_card(ui, p, fill, selected, |ui| {
        ui.horizontal(|ui| {
            let mut line = None;
            device_icon(ui, p, Some(d.connected));
            ui.vertical(|ui| {
                name_row(ui, p, &d.name, d.battery);
                status_line(ui, p, d);
                if d.connected {
                    let hint = RichText::new("Drop files here to send them")
                        .size(p.size.caption)
                        .color(p.muted.gamma_multiply(0.75));
                    let hint = ui.add_visible(notice.is_none(), egui::Label::new(hint));
                    line = Some(hint.rect);
                }
            });
            let buttons = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                opens_arrow(ui, p);
                // Not reachable: nothing to press, so no dead buttons either.
                if d.connected {
                    if let Some(a) = more_menu(ui, p, d) {
                        match a {
                            More::Run(run) => run_or_ask(d, run, st_ui, send),
                            More::OpenPanel => open = true,
                            More::Browse => st_ui.open_folder(&d.id, String::new()),
                        }
                    }
                    quick_actions(ui, p, d, compact, send);
                }
                ui.min_rect().left()
            });
            if let (Some(text), Some(line)) = (notice, line) {
                let end = buttons.inner - ui.spacing().item_spacing.x;
                let text = RichText::new(text).size(p.size.caption).color(p.text);
                notice_line(ui, line.with_max_x(end), Align::Min, text);
            }
        });
    });
    if clicked || open {
        st_ui.view = View::Device(d.id.clone());
    }
    if let Some(drag) = drag {
        if drag.pos.is_some_and(|pos| rect.contains(pos)) {
            drop_overlay(ui, p, rect, d, drag.files);
        } else if d.connected {
            // Files are on their way: show every card that can take them.
            dashed_outline(ui, p, rect);
        }
    }
    rect
}

/// A dashed accent border around a card that files can be dropped on.
pub(crate) fn dashed_outline(ui: &egui::Ui, p: &Palette, rect: Rect) {
    let r = rect.shrink(1.0);
    let points = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    ui.painter().extend(egui::Shape::dashed_line(
        &points,
        Stroke::new(1.5, p.accent),
        6.0,
        4.0,
    ));
}

/// A device's name, with its battery next to it when it has one.
fn name_row(ui: &mut egui::Ui, p: &Palette, name: &str, battery: Option<Battery>) {
    // A row is normally as tall as a button: keep it as tall as the name, so the card
    // doesn't grow when a battery is shown.
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(name).bold(p));
            if let Some(b) = battery {
                battery_badge(ui, p, b);
            }
        });
    });
}

/// A small pill: a battery drawn filled to its level, a bolt while plugged in, and the
/// percent. Red when it runs low ([`Battery::is_low`]).
fn battery_badge(ui: &mut egui::Ui, p: &Palette, b: Battery) {
    const H: f32 = 16.0;
    const PAD: f32 = 6.0;
    const GAP: f32 = 4.0;
    const BODY: egui::Vec2 = egui::vec2(16.0, 8.0);
    const BOLT_W: f32 = 6.0;
    let low = b.is_low();
    let ink = if low { p.danger } else { p.muted };
    let galley = ui.painter().layout_no_wrap(
        format!("{} %", b.percent),
        egui::FontId::proportional(p.size.caption),
        ink,
    );
    let bolt = if b.charging { GAP - 1.0 + BOLT_W } else { 0.0 };
    // The battery's nub sticks out 2 px past its body.
    let w = PAD + BODY.x + 2.0 + bolt + GAP + galley.size().x + PAD;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, H), Sense::hover());
    let ppp = ui.ctx().pixels_per_point();
    let painter = ui.painter();
    let fill = if low {
        p.danger.gamma_multiply(0.16)
    } else {
        p.chip
    };
    painter.rect_filled(rect, p.corner.tag(H), fill);

    let body = egui::emath::GuiRounding::round_to_pixels(
        Rect::from_min_size(
            egui::pos2(rect.left() + PAD, rect.center().y - BODY.y / 2.0),
            BODY,
        ),
        ppp,
    );
    painter.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(1.0, ink),
        egui::StrokeKind::Inside,
    );
    let nub = Rect::from_min_size(
        egui::pos2(body.right(), body.center().y - 2.0),
        egui::vec2(2.0, 4.0),
    );
    painter.rect_filled(nub, CornerRadius::same(1), ink);
    let level = if low {
        p.danger
    } else if b.charging {
        p.success
    } else {
        p.text.gamma_multiply(0.8)
    };
    let inner = body.shrink(2.0);
    let filled = (inner.width() * f32::from(b.percent) / 100.0).max(1.5);
    painter.rect_filled(
        Rect::from_min_size(inner.min, egui::vec2(filled, inner.height())),
        CornerRadius::same(1),
        level,
    );

    let mut x = nub.right();
    if b.charging {
        // A lightning bolt: a zigzag line, 6 px wide and 10 px tall.
        let o = egui::pos2(x + GAP - 1.0, rect.center().y - 5.0);
        let pts = [(4.5, 0.0), (1.0, 5.5), (5.0, 4.5), (1.5, 10.0)]
            .map(|(dx, dy)| o + egui::vec2(dx, dy));
        painter.line(pts.to_vec(), Stroke::new(1.4, p.success));
        x += GAP - 1.0 + BOLT_W;
    }
    let text_pos = egui::pos2(x + GAP, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_pos, galley, ink);

    resp.on_hover_text(battery_text(b));
}

/// "Battery 64 %, charging" for the badge's tooltip.
fn battery_text(b: Battery) -> String {
    let state = if b.charging {
        "plugged in"
    } else if b.is_low() {
        "running low"
    } else {
        "on battery"
    };
    format!("Battery {} %, {state}", b.percent)
}

/// "Connected" (and the version when it isn't this computer's: "Connected · hubba 0.2.6 ·
/// older…"), or "Not reachable · last seen 2 h ago".
fn status_line(ui: &mut egui::Ui, p: &Palette, d: &DeviceView) {
    if d.connected {
        let font = egui::FontId::proportional(p.size.note);
        let fmt = |color| egui::TextFormat::simple(font.clone(), color);
        let mut job = egui::text::LayoutJob::default();
        job.append("Connected", 0.0, fmt(p.success));
        if !d.app.is_empty() && d.compat != Compat::Same {
            let (text, warn) = version_text(d);
            job.append(" · ", 0.0, fmt(p.muted));
            job.append(&text, 0.0, fmt(if warn { p.warning } else { p.muted }));
            ui.label(job).on_hover_text(
                "Computers with different hubba versions still share what both know \
                 (clipboard, files, tasks). Update to get new features on both.",
            );
        } else {
            ui.label(job);
        }
    } else {
        let text = if d.last_seen > 0 {
            format!("Not reachable · last seen {}", relative(d.last_seen))
        } else {
            "Not reachable".to_string()
        };
        ui.label(RichText::new(text).size(p.size.note).color(p.muted));
    }
}

/// The highlighted card while files hover over it.
fn drop_overlay(ui: &egui::Ui, p: &Palette, rect: Rect, d: &DeviceView, files: usize) {
    let text = if !d.connected {
        format!("{} is not connected", d.name)
    } else if files == 1 {
        format!("⬇  Drop to send it to {}", d.name)
    } else {
        format!("⬇  Drop to send {files} files to {}", d.name)
    };
    let fill = p.accent.gamma_multiply(0.25).to_opaque();
    let fill = Color32::from_rgb(
        fill.r().saturating_add(p.panel.r() / 2),
        fill.g().saturating_add(p.panel.g() / 2),
        fill.b().saturating_add(p.panel.b() / 2),
    );
    let painter = ui.painter();
    painter.rect(
        rect,
        p.corner.card,
        fill,
        Stroke::new(2.0, p.accent),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(p.size.group),
        p.on_fill,
    );
}

/// "Send files…" and "Send clipboard" (icons only when the window is narrow).
fn quick_actions(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    compact: bool,
    send: &dyn Fn(Command),
) {
    let label = |icon: &str, text: &str| {
        if compact {
            icon.to_owned()
        } else {
            format!("{icon}  {text}")
        }
    };
    let clip = Button::new(RichText::new(label(signs::CLIPBOARD, "Send clipboard")));
    if ui
        .add_enabled(d.connected, clip)
        .on_hover_text("Put what you copied on this computer on that device's clipboard")
        .clicked()
    {
        send(Command::SendClipboard(d.id.clone()));
    }
    let files = Button::new(
        RichText::new(label(signs::FOLDER, "Send files…"))
            .color(p.on_accent(d.connected))
            .bold(p),
    )
    .filled(p, p.accent);
    if ui
        .add_enabled(d.connected, files)
        .on_hover_text("Pick files to send, or drop them on this card")
        .clicked()
    {
        #[cfg(not(feature = "phone"))]
        if let Some(files) = rfd::FileDialog::new().pick_files() {
            send(Command::SendFiles(d.id.clone(), files));
        }
    }
}

enum More {
    Run(Run),
    OpenPanel,
    Browse,
}

/// "⋯": the device's name, browse its files, open a link there, then lock, sleep, restart,
/// shut down and that computer's own commands.
fn more_menu(ui: &mut egui::Ui, p: &Palette, d: &DeviceView) -> Option<More> {
    let b = theme::more_button(ui, p)
        .on_hover_text("Browse its files, open a link there, lock, sleep, restart, shut down");
    let mut picked = None;
    egui::Popup::menu(&b).show(|ui| {
        ui.set_min_width(190.0);
        // Which device this is about: its card may be hidden behind the menu.
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().button_padding.x);
            ui.label(RichText::new(&d.name).bold(p));
        });
        ui.separator();
        let browse = ui.add_enabled(
            d.files_browsable == Some(true),
            theme::icon_row(signs::FOLDER_OPEN, "Browse files"),
        );
        if browse.clicked() {
            picked = Some(More::Browse);
        }
        if let Some(why) = browse_off_reason(d) {
            browse.on_disabled_hover_text(why);
        }
        if ui
            .add(theme::icon_row(signs::LINK, "Open link there…"))
            .clicked()
        {
            picked = Some(More::OpenPanel);
        }
        ui.separator();
        let (built_in, scripts) = menu_actions(&d.scripts);
        let allowed = d.commands_allowed == Some(true);
        let why = commands_off_reason(d);
        for a in built_in {
            let r = ui.add_enabled(allowed, theme::icon_row(a.icon(), a.button_text()));
            if r.clicked() {
                picked = Some(More::Run(a));
            }
            if let Some(why) = why {
                r.on_disabled_hover_text(why);
            }
        }
        if allowed && !scripts.is_empty() {
            ui.separator();
            for (a, name) in scripts {
                if ui.add(theme::icon_row(a.icon(), name)).clicked() {
                    picked = Some(More::Run(a));
                }
            }
        }
    });
    picked
}

/// Run a command there; restart and shut down ask first (see [`run_dialog`]).
fn run_or_ask(d: &DeviceView, run: Run, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    if run.asks_first() {
        st_ui.confirm_run = Some((d.id.clone(), run));
    } else {
        send(Command::RunOn(d.id.clone(), run));
    }
}

/// "Restart Travel laptop?" (T-172): hubba only asks about what can't be undone.
fn run_dialog(
    ui: &egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let Some((id, run)) = st_ui.confirm_run.clone() else {
        return;
    };
    let device = st.devices.iter().find(|d| d.id == id);
    // It disconnected meanwhile: nothing left to ask.
    let Some(d) = device.filter(|d| d.paired && d.connected) else {
        st_ui.confirm_run = None;
        return;
    };
    let mut answer = None;
    let modal = theme::Dialog::new("hubba-run-there", 340.0).show(ui.ctx(), |ui| {
        let title = format!("{} {}?", run.label(), d.name);
        ui.label(
            RichText::new(title)
                .size(p.size.question)
                .title(p)
                .color(p.text),
        );
        ui.label(RichText::new("Unsaved work on it may be lost.").color(p.muted));
        ui.add_space(10.0);
        theme::answers(ui, |ui| {
            let yes = Button::new(RichText::new(run.label()).color(p.on_fill))
                .filled(p, p.accent)
                .corner_radius(p.corner.button);
            if ui.add(yes).clicked() {
                answer = Some(true);
            }
            let no = Button::new("Cancel").corner_radius(p.corner.button);
            if ui.add(no).clicked() {
                answer = Some(false);
            }
        });
    });
    if modal.should_close() {
        answer.get_or_insert(false);
    }
    if let Some(yes) = answer {
        st_ui.confirm_run = None;
        if yes {
            send(Command::RunOn(id, run));
        }
    }
}

/// Why that device's files can't be browsed from here, if they can't.
fn browse_off_reason(d: &DeviceView) -> Option<String> {
    match (d.connected, d.files_browsable) {
        (false, _) => Some("Not connected right now".into()),
        (true, Some(true)) => None,
        (true, Some(false)) => Some(format!(
            "Turn on \"See my files\" for this computer in hubba on {}",
            d.name
        )),
        (true, None) => Some("Update hubba on that computer to browse its files".into()),
    }
}

fn commands_off_reason(d: &DeviceView) -> Option<&'static str> {
    match d.commands_allowed {
        Some(true) => None,
        Some(false) => Some("Commands are turned off on that computer"),
        None => Some("Update hubba on that computer to use commands"),
    }
}

/// The built-in actions, then that computer's own scripts, in menu order.
fn menu_actions(scripts: &[ScriptInfo]) -> (Vec<Run>, Vec<(Run, String)>) {
    let built_in = Run::BUILT_IN.to_vec();
    let scripts = scripts
        .iter()
        .map(|s| (Run::Script(s.id.clone()), s.name.clone()))
        .collect();
    (built_in, scripts)
}

/// The panel's title and its ✕. Returns true when ✕ was clicked.
fn panel_title(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut close = false;
    egui::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| {
            ui.vertical(add);
        },
        |ui| {
            close = theme::text_button(ui, "✕", p.size.item, theme::Tone::Remove)
                .on_hover_text("Close (Esc)")
                .clicked();
        },
    );
    ui.add_space(10.0);
    close
}

/// A settings box: rows separated by thin lines.
fn settings_box(ui: &mut egui::Ui, _p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(add);
}

/// Title (and a grey explanation) on the left, a control on the right.
fn row(ui: &mut egui::Ui, p: &Palette, title: &str, help: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    egui::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).bold(p));
                if !help.is_empty() {
                    ui.label(RichText::new(help).size(p.size.note).color(p.muted));
                }
            });
        },
        right,
    );
    ui.add_space(8.0);
}

/// A row that opens something when clicked anywhere: a page, or (`open` says if it is)
/// what belongs under it. `mark`: a sign with its colour before the grey text.
fn opening_row(
    ui: &mut egui::Ui,
    p: &Palette,
    title: &str,
    mark: Option<(&str, Color32)>,
    help: &str,
    open: bool,
) -> bool {
    let r = ui.scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
        ui.style_mut().interaction.selectable_labels = false;
        let hovered = ui.response().contains_pointer();
        ui.add_space(8.0);
        egui::Sides::new().shrink_left().wrap().show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(title).bold(p));
                    let fmt = |color| {
                        egui::TextFormat::simple(egui::FontId::proportional(p.size.note), color)
                    };
                    let mut line = egui::text::LayoutJob::default();
                    if let Some((mark, color)) = mark {
                        line.append(mark, 0.0, fmt(color));
                        line.append(" ", 0.0, fmt(p.muted));
                    }
                    line.append(help, 0.0, fmt(p.muted));
                    ui.label(line);
                });
            },
            |ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
                let color = if hovered { p.accent } else { p.muted };
                theme::chevron(ui.painter(), rect.center(), open, color);
            },
        );
        // The room under a row comes from the whole of it here.
        ui.add_space((8.0 - ui.spacing().item_spacing.y).max(0.0));
    });
    let what = || egui::WidgetInfo::labeled(egui::Role::Button, true, title);
    r.response.widget_info(what);
    r.response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// A row with an on/off switch. Returns the new value when it was flipped.
fn toggle_row(ui: &mut egui::Ui, p: &Palette, title: &str, help: &str, on: bool) -> Option<bool> {
    let mut v = on;
    ui.add_space(8.0);
    let changed = theme::setting_switch(ui, p, title, help, &mut v);
    ui.add_space(8.0);
    changed.then_some(v)
}

fn line(ui: &mut egui::Ui, p: &Palette) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, p.line);
}

fn device_page(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    d: &DeviceView,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) -> bool {
    let close = panel_title(ui, p, |ui| {
        ui.label(RichText::new(&d.name).size(p.size.section).title(p));
        status_line(ui, p, d);
    });

    theme::section_label(ui, p, "It may, on this computer");
    access_rows(ui, p, st, d, send);

    ui.add_space(14.0);
    theme::section_label(ui, p, "Both ways");
    if let Some(on) = toggle_row(
        ui,
        p,
        "Sync tasks",
        "Both computers need it on",
        d.sync_tasks,
    ) {
        send(Command::SetSyncTasks(d.id.clone(), on));
    }

    ui.add_space(14.0);
    settings_box(ui, p, |ui| {
        link_row(ui, p, d, &st.failed_link, st_ui, send);
        ui.add_space(14.0);
        let mut info = format!("id {}", crate::crypto::short_id(&d.id));
        if !d.address.is_empty() {
            info = format!("{} · {info}", d.address);
        }
        ui.label(RichText::new(info).size(p.size.small).color(p.muted));
        ui.add_space(6.0);
        if theme::text_button_first(ui, "Unpair…", p.size.item, theme::Tone::Danger)
            .on_hover_text("Stop trusting this device, or forget it everywhere if it's lost")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            st_ui.confirm_unpair = Some(d.id.clone());
        }
        if st_ui.confirm_unpair.as_deref() == Some(d.id.as_str()) {
            remove_dialog(ui, p, d, st_ui, send);
        }
    });
    close
}

/// "Remove …?": just unpair, or (lost or stolen) forget it on all devices (T-148).
fn remove_dialog(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let red = p.danger;
    let name = &d.name;
    let mut chosen = None;
    let modal = theme::Dialog::new(("hubba-remove-device", &d.id), 440.0)
        .danger()
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new(format!("Remove {name}?"))
                    .size(p.size.question)
                    .title(p)
                    .color(p.text),
            );
            ui.add_space(10.0);
            let options = [
                (
                    false,
                    "Just unpair".to_owned(),
                    format!(
                        "{name} and this computer stop trusting each other. Your other devices keep it."
                    ),
                    "Unpair",
                ),
                (
                    true,
                    "It's lost or stolen".to_owned(),
                    format!(
                        "Forget {name} on ALL your devices, also those that are off now (they get it when they connect). It can only come back by pairing again with the code."
                    ),
                    "Forget everywhere",
                ),
            ];
            for (lost, title, sub, label) in options {
                Frame::new()
                    .fill(p.column)
                    .stroke(if lost {
                        Stroke::new(1.0, red.gamma_multiply(0.5))
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(p.corner.card)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - 146.0);
                                ui.label(RichText::new(title).bold(p).color(if lost {
                                    red
                                } else {
                                    p.text
                                }));
                                ui.label(RichText::new(sub).size(p.size.note).color(p.muted));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let b = if lost {
                                    Button::new(RichText::new(label).color(p.on_fill))
                                        .filled(p, red)
                                } else {
                                    Button::new(label)
                                };
                                if ui
                                    .add(b.corner_radius(p.corner.button))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    chosen = Some(lost);
                                }
                            });
                        });
                    });
                ui.add_space(8.0);
            }
            theme::answers(ui, |ui| {
                if ui
                    .add(Button::new("Cancel").corner_radius(p.corner.button))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.close();
                }
            });
        });
    match chosen {
        Some(lost) => {
            send(if lost {
                Command::ForgetLost(d.id.clone())
            } else {
                Command::Unpair(d.id.clone())
            });
            st_ui.confirm_unpair = None;
            st_ui.view = View::List;
        }
        None if modal.should_close() => st_ui.confirm_unpair = None,
        None => {}
    }
}

/// What device `d` may do on this computer, a switch each. All are off for a new device
/// (T-145), and only the person can turn them on.
fn access_rows(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    d: &DeviceView,
    send: &dyn Fn(Command),
) {
    let set = |what: Access| move |on: bool| Command::SetAccess(d.id.clone(), what, on);
    // A Steam Deck (or Wayland) can never send its mouse anywhere.
    let mouse = if d.sends_input == Some(false) {
        Err("This device can't control others")
    } else {
        Ok("When its mouse crosses the screen edge")
    };
    if let Some(on) = access_row(ui, p, "Use the mouse and keyboard", mouse, d.controls_mine) {
        send(set(Access::Control)(on));
    }
    line(ui, p);
    let commands = Ok("Lock, sleep, restart, shut down and your own");
    if let Some(on) = access_row(ui, p, "Run commands", commands, d.runs_mine) {
        send(set(Access::Commands)(on));
    }
    line(ui, p);
    let links = Ok("In this computer's browser");
    if let Some(on) = access_row(ui, p, "Open links", links, d.opens_mine) {
        send(set(Access::Links)(on));
    }
    line(ui, p);
    let see = Ok("See and copy your home folder and drives. Not hidden files.");
    if let Some(on) = access_row(ui, p, "See my files", see, d.browses_mine) {
        send(Command::SetBrowseFiles(d.id.clone(), on));
    }
    line(ui, p);
    let add = if d.browses_mine {
        Ok("Copies only, nothing is overwritten or deleted")
    } else {
        Err("Needs \"See my files\"")
    };
    if let Some(on) = access_row(ui, p, "Add files", add, d.adds_mine) {
        send(Command::SetAddFiles(d.id.clone(), on));
    }
    // Only on a computer that has an assistant.
    if st.assistant {
        line(ui, p);
        let chat = Ok("It can read and change all your tasks");
        if let Some(on) = access_row(ui, p, "Chat with the assistant", chat, d.chats_mine) {
            send(set(Access::Assistant)(on));
        }
    }
}

/// One of them. `help`: what it means, or (`Err`) why it can't be turned on.
fn access_row(
    ui: &mut egui::Ui,
    p: &Palette,
    title: &str,
    help: Result<&str, &str>,
    on: bool,
) -> Option<bool> {
    let (Ok(text) | Err(text)) = help;
    ui.add_enabled_ui(help.is_ok(), |ui| {
        toggle_row(ui, p, title, text, on && help.is_ok())
    })
    .inner
}

/// "Open link there": a link typed or pasted here opens in that device's browser.
fn link_row(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &DeviceView,
    failed: &FailedLink,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    st_ui.link_back(failed);
    let mut text = if st_ui.link.0 == d.id {
        st_ui.link.1.clone()
    } else {
        String::new()
    };
    theme::section_label(ui, p, "Open a link there");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let hover = match (d.connected, d.links_allowed) {
            (false, _) => Some("Not connected right now"),
            (true, Some(true)) => None,
            (true, Some(false)) => Some("Opening links is turned off on that computer"),
            (true, None) => Some("Update hubba on that computer to open links there"),
        };
        let enabled = hover.is_none();
        let field = ui.add_enabled(
            enabled,
            TextEdit::singleline(&mut text)
                .hint_text("Paste a link, e.g. youtube.com/…")
                .desired_width((ui.available_width() - 90.0).clamp(120.0, 360.0)),
        );
        if field.changed() {
            st_ui.link = (d.id.clone(), text.clone());
        }
        let left = edit::left(&field);
        if left == Some(Left::Esc) {
            st_ui.link = Default::default();
        }
        let entered = left == Some(Left::Enter);
        let valid = crate::links::normalize(&text).is_ok();
        let mut b = ui.add_enabled(
            enabled && valid,
            Button::new(format!("{}  Open", signs::LINK)),
        );
        if let Some(h) = hover {
            b = b.on_disabled_hover_text(h);
        } else if !valid && !text.trim().is_empty() {
            b = b.on_disabled_hover_text("Only web links (http or https) can be opened");
        }
        if enabled && valid && (b.clicked() || entered) {
            let url = text.trim().to_owned();
            send(Command::OpenLink(d.id.clone(), url.clone()));
            st_ui.link = Default::default();
            st_ui.link_sent = Some((d.id.clone(), url, failed.count));
        }
    });
}

fn this_computer_page(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) -> bool {
    let addrs = st_ui.addresses();
    let close = panel_title(ui, p, |ui| {
        if let Some(mut name) = st_ui.renaming.take() {
            // Saved on Enter or a click elsewhere; Esc or an empty name keeps the old one.
            let r = ui
                .horizontal(|ui| {
                    let r = ui.add(TextEdit::singleline(&mut name).desired_width(180.0));
                    ui.label(
                        RichText::new("Esc to undo")
                            .size(p.size.small)
                            .color(p.muted),
                    );
                    r
                })
                .inner;
            match edit::left(&r) {
                None => {
                    if !r.has_focus() {
                        r.request_focus();
                    }
                    st_ui.renaming = Some(name);
                }
                Some(Left::Esc) => {}
                Some(_) => {
                    if !name.trim().is_empty() && name.trim() != st.my_name {
                        send(Command::SetName(name));
                    }
                }
            }
        } else {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&st.my_name).size(p.size.section).title(p));
                if theme::text_button(ui, "Rename", p.size.note, theme::Tone::Quiet)
                    .on_hover_text("The name your other devices see")
                    .clicked()
                {
                    st_ui.renaming = Some(st.my_name.clone());
                }
            });
        }
        ui.label(
            RichText::new("This computer")
                .size(p.size.note)
                .color(p.muted),
        );
    });

    settings_box(ui, p, |ui| {
        if let Some(on) = toggle_row(
            ui,
            p,
            "Share clipboard automatically",
            "Copy here, paste on your other devices, and the other way round",
            st.clipboard_sync,
        ) {
            send(Command::SetClipboardSync(on));
        }
        line(ui, p);
        if let Some(on) = toggle_row(
            ui,
            p,
            "Notify me when something arrives",
            "Files, and clipboards sent by hand",
            st.notify_on_receive,
        ) {
            send(Command::SetNotifyOnReceive(on));
        }
        line(ui, p);
        let dir = st.download_dir.display().to_string();
        row(ui, p, "Received files are saved in", &dir, |ui| {
            if ui.button("Open").clicked() {
                let _ = std::fs::create_dir_all(&st.download_dir);
                crate::notify::open_path(&st.download_dir);
            }
            if ui.button("Change…").clicked() {
                #[cfg(not(feature = "phone"))]
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    send(Command::SetDownloadDir(dir.to_string_lossy().into_owned()));
                }
            }
        });
        line(ui, p);
        let (mark, place) = network_in_short(p, st);
        if opening_row(ui, p, "Networks", mark, &place, false) {
            st_ui.view = View::Networks;
        }
        line(ui, p);
        let names: Vec<&str> = st.scripts.iter().map(|s| s.name.as_str()).collect();
        let help = if names.is_empty() {
            "Your own buttons on your other devices".to_owned()
        } else {
            names.join(", ")
        };
        if opening_row(ui, p, "My commands", None, &help, st_ui.commands_open) {
            st_ui.commands_open = !st_ui.commands_open;
        }
        if st_ui.commands_open {
            my_commands(ui, p, st, st_ui, send);
        }
        line(ui, p);
        let help = "Type it on a device that can't find this one";
        row(ui, p, "Address", help, |ui| {
            let none = "not on a network";
            ui.label(if addrs.is_empty() { none } else { &addrs })
                .on_hover_text(format!(
                    "id {} · port {}",
                    crate::crypto::short_id(&st.my_id),
                    st.port
                ));
        });
    });

    close
}

/// The user's own commands: they become buttons on the other devices.
fn my_commands(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    ui.add(
        egui::Label::new(
            RichText::new(
                "For example mute the sound or start an app. Your other devices get them \
                 in the menu next to Send clipboard, and they run here. Only the name is \
                 sent, never the command.",
            )
            .size(p.size.note)
            .color(p.muted),
        )
        .wrap(),
    );
    ui.add_space(6.0);
    let mut remove = None;
    settings_box(ui, p, |ui| {
        for (i, s) in st.scripts.iter().enumerate() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("▶").color(p.muted));
                ui.label(RichText::new(&s.name).bold(p));
                ui.label(
                    RichText::new(&s.command)
                        .monospace()
                        .size(p.size.small)
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::text_button(ui, "Remove", p.size.note, theme::Tone::Quiet).clicked() {
                        remove = Some(i);
                    }
                });
            });
            ui.add_space(6.0);
            line(ui, p);
        }
        ui.add_space(8.0);
        ui.vertical(|ui| {
            let (name, cmd) = &mut st_ui.new_script;
            ui.add(
                TextEdit::singleline(name)
                    .hint_text("Name, e.g. Mute sound")
                    .desired_width(f32::INFINITY),
            );
            let example = if cfg!(windows) {
                "Command, e.g. start spotify:"
            } else {
                "Command, e.g. pactl set-sink-mute @DEFAULT_SINK@ 1"
            };
            ui.add(
                TextEdit::singleline(cmd)
                    .hint_text(example)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            let ready = !name.trim().is_empty() && !cmd.trim().is_empty();
            if ui.add_enabled(ready, Button::new("Add")).clicked() {
                let mut list = st.scripts.clone();
                list.push(Script {
                    id: commands::new_script_id(&list),
                    name: crate::wire::clean_name(name),
                    command: cmd.trim().to_owned(),
                });
                send(Command::SetScripts(list));
                st_ui.new_script = Default::default();
            }
        });
        ui.add_space(8.0);
    });
    if let Some(i) = remove {
        let mut list = st.scripts.clone();
        list.remove(i);
        send(Command::SetScripts(list));
    }
}

fn transfers(ui: &mut egui::Ui, p: &Palette, st: &Status, send: &dyn Fn(Command)) {
    if st.transfers.is_empty() {
        return;
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        theme::section_label(ui, p, "Transfers");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if st.transfers.iter().any(|t| t.state.finished())
                && ui.small_button("Clear finished").clicked()
            {
                send(Command::ClearFinished);
            }
        });
    });
    ui.add_space(4.0);
    for t in st.transfers.iter().rev() {
        transfer_row(ui, p, t, send);
        ui.add_space(6.0);
    }
}

/// Where files dropped on the window go.
#[derive(Debug, PartialEq, Eq)]
enum DropTo {
    Device(String),
    /// It isn't connected (the card says so while the files are over it), or none is.
    Nowhere,
    Ask,
}

/// `on`: the device whose card or page they were dropped on. `paired`: id and whether it
/// is connected.
fn drop_to(on: Option<&str>, paired: &[(&str, bool)]) -> DropTo {
    // Meant for this one: never send them to another device instead.
    if let Some((id, connected)) = paired.iter().find(|(id, ..)| Some(*id) == on) {
        return if *connected {
            DropTo::Device((*id).to_owned())
        } else {
            DropTo::Nowhere
        };
    }
    let mut there = paired.iter().filter(|(_, connected)| *connected);
    match (there.next(), there.next()) {
        (None, _) => DropTo::Nowhere,
        (Some((id, _)), None) => DropTo::Device((*id).to_owned()),
        _ => DropTo::Ask,
    }
}

/// Files were dropped on the window. On a device's card (or its page): send them there.
/// Elsewhere: to the only connected device, or ask which one.
fn handle_drops(ui: &egui::Ui, st: &Status, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    let files: Vec<PathBuf> = ui.ctx().input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| p.is_file())
            .collect()
    });
    if files.is_empty() {
        return;
    }
    let connected = |id: &str| {
        st.devices
            .iter()
            .any(|d| d.id == id && d.paired && d.connected)
    };
    let target = match &st_ui.view {
        View::Files(id) => {
            // Into the folder that is shown, when that device allows it.
            let into = st.devices.iter().any(|d| d.id == *id && d.files_addable)
                && !st_ui.files.there_folder().is_empty()
                && crate::browse::is_relative(st_ui.files.there_folder());
            if into && connected(id) {
                send(Command::SendFilesTo(
                    id.clone(),
                    files,
                    st_ui.files.there_folder().to_owned(),
                ));
                return;
            }
            Some(id.clone())
        }
        View::Device(id) => Some(id.clone()),
        View::List => crate::cursor::pointer_in_window(ui.ctx()).and_then(|pos| {
            st_ui
                .card_rects
                .iter()
                .find(|(_, r)| r.contains(pos))
                .map(|(id, _)| id.clone())
        }),
        View::ThisComputer | View::Networks => None,
    };
    let paired: Vec<(&str, bool)> = st
        .devices
        .iter()
        .filter(|d| d.paired)
        .map(|d| (d.id.as_str(), d.connected))
        .collect();
    match drop_to(target.as_deref(), &paired) {
        DropTo::Device(id) => send(Command::SendFiles(id, files)),
        DropTo::Nowhere => {}
        DropTo::Ask => st_ui.dropped = files,
    }
}

/// "Send 3 files to: Laptop · Stationara" when it wasn't clear where dropped files go.
fn drop_chooser(ui: &egui::Ui, st: &Status, st_ui: &mut UiState, send: &dyn Fn(Command)) {
    if st_ui.dropped.is_empty() {
        return;
    }
    let modal = theme::Dialog::new("hubba-devices-drop", 340.0).show(ui.ctx(), |ui| {
        let p = &theme::palette(ui.ctx());
        let n = st_ui.dropped.len();
        let what = if n == 1 {
            "this file".to_string()
        } else {
            format!("{n} files")
        };
        ui.label(
            RichText::new(format!("Send {what} to…"))
                .size(p.size.dialog)
                .title(p),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for d in st.devices.iter().filter(|d| d.paired && d.connected) {
                if ui.button(&d.name).clicked() {
                    send(Command::SendFiles(
                        d.id.clone(),
                        std::mem::take(&mut st_ui.dropped),
                    ));
                }
            }
        });
        ui.add_space(8.0);
        theme::answers(ui, |ui| {
            if ui.button("Cancel").clicked() {
                st_ui.dropped.clear();
            }
        });
    });
    if modal.should_close() {
        st_ui.dropped.clear();
    }
}

/// "Arrange screens" (the button at the top of the Devices page): all your devices'
/// screens where they sit, the same on every device, and the list of devices.
fn arrange_dialog(
    ui: &egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    if !st_ui.arrange_open {
        return;
    }
    let mut close = false;
    let modal = theme::Dialog::new("hubba-arrange-screens", 720.0).show(ui.ctx(), |ui| {
        egui::Sides::new().show(
            ui,
            |ui| {
                ui.label(
                    RichText::new("Arrange screens")
                        .size(p.size.dialog)
                        .title(p),
                );
            },
            |ui| {
                close |= theme::text_button(ui, "✕", p.size.item, theme::Tone::Remove)
                    .on_hover_text("Close (Esc)")
                    .clicked();
            },
        );
        ui.label(
            RichText::new(
                "Drag a device to where it sits on your desk. It's the same on all your \
                 devices.",
            )
            .size(p.size.note)
            .color(p.muted),
        );
        ui.add_space(10.0);
        desk_canvas(ui, p, st, st_ui, send, 250.0);
        ui.add_space(10.0);
        desk_list(ui, p, st);
        ui.add_space(12.0);
        theme::answers(ui, |ui| {
            let done =
                Button::new(RichText::new("Done").color(p.on_fill).bold(p)).filled(p, p.accent);
            close |= ui.add(done).clicked();
        });
    });
    if close || modal.should_close() {
        st_ui.arrange_open = false;
        st_ui.arrange_drag = None;
        st_ui.arrange_view = None;
    }
}

/// One device as drawn on the desk.
struct DeskBlock {
    id: String,
    name: String,
    /// Its monitors on the desk (desk pixels), left to right.
    monitors: Vec<crate::input::layout::Rect>,
    /// Its desktop's top-left corner on the desk.
    pos: (i32, i32),
    me: bool,
    connected: bool,
}

/// The devices to draw: this computer and the devices paired with it, where hubba knows
/// their screens. A screen being dragged or just dropped is drawn there.
fn desk_blocks(st: &Status, st_ui: &mut UiState) -> Vec<DeskBlock> {
    // A drop is shown until the service has it (or a moment has passed).
    if st_ui.arrange_dropped.as_ref().is_some_and(|(id, at, t)| {
        t.elapsed() > Duration::from_secs(2) || st.desk.get(id).and_then(|d| d.pos) == Some(*at)
    }) {
        st_ui.arrange_dropped = None;
    }
    let mut out = Vec::new();
    for d in &st.desk.devices {
        let me = d.id == st.my_id;
        let Some(view) = st.devices.iter().find(|v| v.id == d.id && v.paired) else {
            if !me {
                continue;
            }
            out.push(block(d, None, st_ui));
            continue;
        };
        out.push(block(d, Some(view), st_ui));
    }
    // This computer first, then by name: the same order as the list under it.
    out.sort_by(|a, b| b.me.cmp(&a.me).then_with(|| a.name.cmp(&b.name)));
    out.retain(|b| !b.monitors.is_empty());
    out
}

fn block(d: &crate::desk::DeskDevice, view: Option<&DeviceView>, st_ui: &UiState) -> DeskBlock {
    let mut d = d.clone();
    if let Some((_, at, _)) = st_ui.arrange_dropped.as_ref().filter(|x| x.0 == d.id) {
        d.pos = Some(*at);
    }
    if let Some((_, at, _)) = st_ui.arrange_drag.as_ref().filter(|x| x.0 == d.id) {
        d.pos = Some((at.x.round() as i32, at.y.round() as i32));
    }
    DeskBlock {
        name: view.map_or_else(|| d.name.clone(), |v| v.name.clone()),
        monitors: d.placed_monitors(),
        pos: d.pos.unwrap_or_default(),
        me: view.is_none(),
        connected: view.is_none_or(|v| v.connected),
        id: d.id,
    }
}

/// The desk: every device's screens where they sit, the same on all devices. Drag a
/// device (any of its screens) to move all of it; it snaps against the nearest screen
/// of another device (see `Desk::snap`). Arranging is only setup, so devices that don't
/// let this one control them, and devices that are offline, can be moved too.
fn desk_canvas(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
    height: f32,
) {
    use crate::input::layout::Rect as R;
    let blocks = desk_blocks(st, st_ui);
    let size = egui::vec2(ui.available_width(), height);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(area, p.corner.button, p.well());
    ui.painter().rect_stroke(
        area,
        p.corner.button,
        Stroke::new(1.0, p.line),
        egui::StrokeKind::Inside,
    );
    let all: Vec<R> = blocks.iter().flat_map(|b| b.monitors.clone()).collect();
    let Some(fit) = crate::desk::bounds(&all) else {
        ui.painter().text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            "This computer's screens can't be read here.",
            egui::FontId::proportional(p.size.body),
            p.muted,
        );
        return;
    };
    // Fit everything, with room around it to drag a device to any side.
    let pad = blocks
        .iter()
        .filter_map(|b| crate::desk::bounds(&b.monitors))
        .map(|r| r.w.max(r.h))
        .min()
        .unwrap_or(0) as f32
        * 0.7;
    let (x0, y0) = (fit.x as f32 - pad, fit.y as f32 - pad);
    let (x1, y1) = ((fit.x + fit.w) as f32 + pad, (fit.y + fit.h) as f32 + pad);
    let (scale, origin) = st_ui.arrange_view.unwrap_or_else(|| {
        let scale = (size.x / (x1 - x0)).min(size.y / (y1 - y0));
        let origin = area.center()
            - egui::vec2(f32::midpoint(x0, x1) * scale, f32::midpoint(y0, y1) * scale);
        (scale, origin)
    });
    let to_screen = |r: &R| {
        Rect::from_min_size(
            origin + egui::vec2(r.x as f32, r.y as f32) * scale,
            egui::vec2(r.w as f32, r.h as f32) * scale,
        )
    };
    let painter = ui.painter_at(area);
    for b in &blocks {
        let corner = origin + egui::vec2(b.pos.0 as f32, b.pos.1 as f32) * scale;
        // One drag area per screen; any of them moves the whole device.
        let mut hot = false;
        let mut stopped = false;
        for (i, m) in b.monitors.iter().enumerate() {
            let r = to_screen(m).shrink(1.0);
            let resp = ui
                .interact(r, egui::Id::unique(("hubba-desk", &b.id, i)), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::Grab);
            hot |= resp.hovered() || resp.dragged();
            if resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                st_ui.arrange_view.get_or_insert((scale, origin));
                if let Some(pointer) = resp.interact_pointer_pos() {
                    // Follow the pointer itself (adding up deltas drifts, and the first
                    // one can include a jump from before the press).
                    let grab = st_ui
                        .arrange_drag
                        .as_ref()
                        .filter(|d| d.0 == b.id)
                        .map_or(pointer - corner, |d| d.2);
                    let at = (pointer - grab - origin) / scale;
                    st_ui.arrange_drag = Some((b.id.clone(), at.to_pos2(), grab));
                }
            }
            stopped |= resp.drag_stopped();
        }
        if stopped {
            st_ui.arrange_view = None;
            if let Some((_, at, _)) = st_ui.arrange_drag.take() {
                let want = (at.x.round() as i32, at.y.round() as i32);
                let mut desk = st.desk.clone();
                if let Some(d) = desk.devices.iter_mut().find(|d| d.id == b.id) {
                    d.pos = d.pos.or(Some(want));
                }
                let (x, y) = desk.snap(&b.id, want);
                send(Command::PlaceOnDesk(b.id.clone(), x, y));
                st_ui.arrange_dropped = Some((b.id.clone(), (x, y), Instant::now()));
            }
        }
        for (i, m) in b.monitors.iter().enumerate() {
            let r = to_screen(m).shrink(1.0);
            let (fill, stroke) = if b.me {
                (
                    p.accent.gamma_multiply(if hot { 0.5 } else { 0.38 }),
                    p.accent,
                )
            } else if b.connected {
                (
                    p.accent.gamma_multiply(if hot { 0.32 } else { 0.2 }),
                    p.accent,
                )
            } else {
                (if hot { p.chip } else { p.panel }, p.muted)
            };
            painter.rect_filled(r, p.corner.tick, fill);
            if b.connected {
                painter.rect_stroke(
                    r,
                    p.corner.tick,
                    Stroke::new(if hot { 2.5 } else { 2.0 }, stroke),
                    egui::StrokeKind::Inside,
                );
            } else {
                // Offline: a dashed outline, like a screen that isn't there right now.
                let c = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ];
                for k in 0..4 {
                    painter.extend(egui::Shape::dashed_line(
                        &[c[k], c[(k + 1) % 4]],
                        Stroke::new(1.5, stroke),
                        6.0,
                        4.0,
                    ));
                }
            }
            let title = if b.monitors.len() > 1 {
                format!("{} · {}", b.name, i + 1)
            } else {
                b.name.clone()
            };
            let sub = if b.me {
                "this computer".to_owned()
            } else if !b.connected {
                "offline".to_owned()
            } else {
                format!("{}×{}", m.w, m.h)
            };
            let font = (r.height() / 6.0).clamp(9.0, 13.0);
            painter.text(
                r.center() - egui::vec2(0.0, font * 0.55),
                egui::Align2::CENTER_CENTER,
                title,
                egui::FontId::proportional(font),
                if b.connected { p.text } else { p.muted },
            );
            painter.text(
                r.center() + egui::vec2(0.0, font * 0.75),
                egui::Align2::CENTER_CENTER,
                sub,
                egui::FontId::proportional(font - 2.0),
                p.muted,
            );
        }
    }
}

/// "Your devices" under the desk: each device, whether it's connected, and whether the
/// mouse can go there from here (or, for this computer, whether it can send it).
fn desk_list(ui: &mut egui::Ui, p: &Palette, st: &Status) {
    theme::section_label(ui, p, "YOUR DEVICES");
    let dot = |ui: &mut egui::Ui, on: bool| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 4.0, if on { p.success } else { p.muted });
    };
    let row = |ui: &mut egui::Ui, on: bool, name: &str, state: &str, tag: &str, good: bool| {
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            dot(ui, on);
            ui.allocate_ui_with_layout(
                egui::vec2(150.0, 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(150.0);
                    ui.add(egui::Label::new(RichText::new(name).bold(p)).truncate());
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width() - 150.0, 20.0),
                Layout::left_to_right(Align::Center),
                |ui| ui.add(egui::Label::new(RichText::new(state).color(p.muted)).truncate()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (fill, text) = if good {
                    (p.success.gamma_multiply(0.18), p.success)
                } else {
                    (p.chip, p.muted)
                };
                Frame::new()
                    .fill(fill)
                    .corner_radius(p.corner.pill)
                    .inner_margin(Margin::symmetric(8, 1))
                    .show(ui, |ui| {
                        ui.label(RichText::new(tag).size(p.size.label).color(text))
                    });
            });
        });
    };
    let (tag, good) = match crate::input::send_blocked() {
        None => ("mouse can go to your devices", true),
        Some(_) => ("only receives the mouse", false),
    };
    row(ui, true, &st.my_name, "this computer", tag, good);
    let mut paired: Vec<&DeviceView> = st.devices.iter().filter(|d| d.paired).collect();
    paired.sort_by(|a, b| a.name.cmp(&b.name));
    for d in paired {
        let known = st.desk.get(&d.id).is_some_and(|x| !x.monitors.is_empty());
        let there = format!("on {}, turn on \"Use the mouse and keyboard\"", d.name);
        let state = match (d.connected, known) {
            (_, false) => "screens not known yet: connect it once",
            _ if !st.desk.touches_another(&d.id) => "not next to any screen: drag it there",
            // Only that device can let the mouse in: say where.
            (true, true) if d.screen.is_none() => &there,
            (true, true) => "connected",
            (false, true) => "offline · stays where you put it",
        };
        let (tag, good) = match (d.connected, d.screen.is_some()) {
            (true, true) => ("mouse can go there", true),
            (true, false) => ("doesn't allow control", false),
            (false, _) => ("offline", false),
        };
        row(ui, d.connected, &d.name, state, tag, good);
    }
}

/// "hubba 0.2.6", plus what to do when that computer's version doesn't match this one.
/// The text and whether it's a warning.
fn version_text(d: &DeviceView) -> (String, bool) {
    let hint = match d.compat {
        Compat::Same => ("", false),
        Compat::Older => (" · older, update it for the newest features", false),
        Compat::Newer => (" · newer, update this computer", false),
        Compat::TooOld => (" · too old, update hubba on that computer", true),
        Compat::TooNew => (" · too new, update hubba on this computer", true),
    };
    (format!("hubba {}{}", d.app, hint.0), hint.1)
}

/// The computer icon. `online`: `Some(true)` adds a green dot (connected), `Some(false)`
/// a grey one (paired but not reachable), `None` no dot.
fn device_icon(ui: &mut egui::Ui, p: &Palette, online: Option<bool>) {
    let r = Frame::new()
        .fill(p.chip)
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.label(RichText::new(signs::COMPUTER).size(p.size.nav_icon))
        })
        .response;
    if let Some(on) = online {
        let center = r.rect.right_bottom() - egui::vec2(3.0, 3.0);
        let fill = if on { p.success } else { p.muted };
        ui.painter()
            .circle(center, 6.0, fill, Stroke::new(2.5, p.panel));
    }
    if online == Some(true) {
        r.on_hover_text("Connected");
    }
}

fn found_row(ui: &mut egui::Ui, p: &Palette, d: &DeviceView, send: &dyn Fn(Command)) {
    let frame = Frame::new()
        .fill(p.column)
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(14, 10));
    theme::pane(ui, p, frame, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            device_icon(ui, p, None);
            ui.vertical(|ui| {
                ui.label(RichText::new(&d.name).bold(p));
                ui.label(
                    RichText::new(format!("{} · not paired", d.address))
                        .size(p.size.body)
                        .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = d.pairing != Pairing::None;
                if ui.add_enabled(!busy, Button::new("Pair")).clicked() {
                    send(Command::Pair(d.id.clone()));
                }
            });
        });
    });
}

fn transfer_row(ui: &mut egui::Ui, p: &Palette, t: &TransferView, send: &dyn Fn(Command)) {
    let frame = Frame::new()
        .fill(p.column)
        .corner_radius(p.corner.card)
        .inner_margin(Margin::symmetric(14, 10));
    theme::pane(ui, p, frame, |ui| {
        ui.set_width(ui.available_width());
        let arrow = if t.key.incoming { "from" } else { "to" };
        ui.horizontal(|ui| {
            ui.label(RichText::new(&t.name).bold(p));
            ui.label(RichText::new(format!("{arrow} {}", t.peer_name)).color(p.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &t.state {
                TransferState::Done(path) => {
                    if t.key.incoming {
                        if ui.small_button("Show in folder").clicked() {
                            if let Some(dir) = path.parent() {
                                crate::notify::open_path(dir);
                            }
                        }
                        if ui.small_button("Open").clicked() {
                            crate::notify::open_path(path);
                        }
                    }
                    ui.label(RichText::new(format!("✓ {}", human_size(t.size))).color(p.success));
                }
                TransferState::Failed(why) => {
                    ui.label(RichText::new(format!("Failed: {why}")).color(p.warning));
                }
                TransferState::Cancelled => {
                    ui.label(RichText::new("Cancelled").color(p.muted));
                }
                TransferState::Waiting | TransferState::Running => {
                    if ui.small_button("Cancel").clicked() {
                        send(Command::Cancel(t.key.clone()));
                    }
                    let text = if t.state == TransferState::Waiting {
                        "Waiting for the device…".to_string()
                    } else {
                        let pct = (t.done * 100).checked_div(t.size).unwrap_or(100);
                        format!("{pct} % · {}/s", human_size(t.speed() as u64))
                    };
                    ui.label(RichText::new(text).color(p.muted));
                }
            });
        });
        if matches!(t.state, TransferState::Running | TransferState::Waiting) && t.size > 0 {
            let bar = ProgressBar::new(t.done as f32 / t.size as f32)
                .desired_height(6.0)
                .fill(p.accent);
            theme::progress(ui, p, bar);
        }
    });
}

/// The pairing that was on screen went through: the same window goes on with what the new
/// device may do here. All of it is off, and nothing else would say so.
fn paired_dialog(
    ui: &egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    let Some(id) = &st_ui.pairing else { return };
    let done = |d: &&DeviceView| d.id == *id && d.paired && matches!(d.pairing, Pairing::None);
    let Some(d) = st.devices.iter().find(done) else {
        return;
    };
    let mut close = false;
    let modal = theme::Dialog::new(("hubba-paired", &d.id), 420.0).show(ui.ctx(), |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("✔").size(p.size.section).color(p.success));
            ui.label(
                RichText::new(format!("Paired with {}", d.name))
                    .size(p.size.section)
                    .title(p),
            );
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("What may it do on this computer? You can change it later on its page.")
                .color(p.muted),
        );
        ui.add_space(6.0);
        access_rows(ui, p, st, d, send);
        ui.add_space(12.0);
        theme::answers(ui, |ui| {
            let done =
                Button::new(RichText::new("Done").color(p.on_fill).bold(p)).filled(p, p.accent);
            close = ui
                .add(done)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked();
        });
    });
    if close || modal.should_close() {
        st_ui.pairing = None;
    }
}

fn pairing_dialogs(
    ui: &mut egui::Ui,
    p: &Palette,
    st: &Status,
    st_ui: &mut UiState,
    send: &dyn Fn(Command),
) {
    paired_dialog(ui, p, st, st_ui, send);
    for d in &st.devices {
        let (code, confirmed, incoming) = match &d.pairing {
            Pairing::Incoming { code, confirmed } => (code, *confirmed, true),
            Pairing::Outgoing { code, confirmed } => (code, *confirmed, false),
            Pairing::None => continue,
        };
        st_ui.pairing = Some(d.id.clone());
        st_ui.adding = false;
        theme::Dialog::new(("hubba-pair", &d.id), 380.0).show(ui.ctx(), |ui| {
            let title = if incoming {
                format!("Pair with {}?", d.name)
            } else {
                format!("Pairing with {}…", d.name)
            };
            ui.label(RichText::new(title).size(p.size.section).title(p));
            ui.add_space(6.0);
            if let Some(at) = d.forgotten_at {
                ui.label(
                    RichText::new(format!(
                        "You said this device was lost or stolen ({}). Only pair it if you have it back.",
                        relative(at)
                    ))
                    .color(p.warning),
                );
                ui.add_space(4.0);
            }
            if incoming && !confirmed {
                // Anyone on the network can ask, under any name (T-149).
                ui.label(
                    RichText::new(format!(
                        "Did you just click Pair on another computer? If not, say no: someone else on this network ({}) is asking.",
                        d.address
                    ))
                    .color(p.warning),
                );
                ui.add_space(4.0);
            }
            let same = |o: &DeviceView| {
                o.paired && o.id != d.id && o.name.trim().to_lowercase() == d.name.trim().to_lowercase()
            };
            if st.devices.iter().any(same) {
                ui.label(
                    RichText::new(format!(
                        "This is not the {} you already paired. It only has the same name.",
                        d.name
                    ))
                    .color(p.warning),
                );
                ui.add_space(4.0);
            }
            let help = if code.is_empty() {
                "Waiting for the other computer…"
            } else if confirmed {
                "Now confirm the same code on the other computer."
            } else if incoming {
                "Only say yes if the other computer shows this same code. Then you know nobody is in between."
            } else {
                "Check that the other computer shows the same code, then confirm on both."
            };
            ui.label(RichText::new(help).color(p.muted));
            ui.add_space(10.0);
            if !code.is_empty() {
                Frame::new()
                    .fill(p.column)
                    .corner_radius(p.corner.dialog)
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(code).monospace().size(p.size.code).title(p));
                        });
                    });
                ui.add_space(12.0);
            }
            theme::answers(ui, |ui| {
                if !code.is_empty() && !confirmed {
                    let ok = Button::new(
                        RichText::new("The code matches, pair")
                            .color(p.on_fill)
                            .bold(p),
                    )
                    .filled(p, p.accent);
                    if ui
                        .add(ok)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        send(Command::AcceptPair(d.id.clone()));
                    }
                } else if code.is_empty() || confirmed {
                    ui.spinner();
                }
                let no = if incoming { "No" } else { "Cancel" };
                if ui
                    .button(no)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    send(Command::RejectPair(d.id.clone()));
                }
            });
        });
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn a_link_that_could_not_be_opened_is_back_in_its_field() {
        let failed = |count, device: &str, url: &str| FailedLink {
            count,
            device: device.into(),
            url: url.into(),
        };
        let sent = || UiState {
            link_sent: Some(("deck".into(), "a.se".into(), 1)),
            ..Default::default()
        };
        let mut st = sent();
        // An earlier failure, another device, a link an AI sent.
        for f in [
            failed(1, "deck", "a.se"),
            failed(2, "pc", "a.se"),
            failed(2, "deck", "b.se"),
        ] {
            st.link_back(&f);
            assert_eq!(st.link.1, "");
        }
        st.link_back(&failed(2, "deck", "a.se"));
        assert_eq!(st.link, ("deck".to_owned(), "a.se".to_owned()));
        // Once only, and never over something else.
        st.link = Default::default();
        st.link_back(&failed(2, "deck", "a.se"));
        assert_eq!(st.link.1, "");
        let mut st = sent();
        st.link = ("deck".into(), "new".into());
        st.link_back(&failed(2, "deck", "a.se"));
        assert_eq!(st.link.1, "new");
    }
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn dropped_files_never_go_to_another_device_than_the_one_they_were_dropped_on() {
        let to = |id: &str| DropTo::Device(id.into());
        let (laptop_off, deck, pc) = (("laptop", false), ("deck", true), ("pc", true));
        let laptop = Some("laptop");
        assert_eq!(drop_to(laptop, &[laptop_off, deck]), DropTo::Nowhere);
        assert_eq!(drop_to(laptop, &[laptop_off, deck, pc]), DropTo::Nowhere);
        assert_eq!(drop_to(Some("deck"), &[laptop_off, deck, pc]), to("deck"));
        // Beside the cards.
        assert_eq!(drop_to(None, &[laptop_off, deck]), to("deck"));
        assert_eq!(drop_to(None, &[deck, pc]), DropTo::Ask);
        assert_eq!(drop_to(None, &[laptop_off]), DropTo::Nowhere);
    }
}

#[cfg(test)]
mod split_button_tests {
    use super::*;

    #[test]
    fn menu_has_the_built_ins_then_scripts() {
        let scripts = vec![ScriptInfo {
            id: "s1".into(),
            name: "Backup".into(),
        }];
        let (built_in, scripts) = menu_actions(&scripts);
        assert_eq!(
            built_in,
            vec![Run::Lock, Run::Sleep, Run::Restart, Run::Shutdown]
        );
        assert_eq!(scripts, vec![(Run::Script("s1".into()), "Backup".into())]);
    }
}

#[cfg(test)]
mod notice_tests {
    use super::*;
    use hubba_core::time::now_unix;

    fn status(notices: Vec<Notice>, clip: Option<Notice>) -> Status {
        let device = |id: &str, connected| DeviceView {
            id: id.into(),
            paired: true,
            connected,
            ..Default::default()
        };
        Status {
            devices: vec![device("laptop", true), device("deck", false)],
            notices,
            last_clipboard_from: clip,
            ..Default::default()
        }
    }

    fn notice(about: &str, text: &str, ago: i64) -> Notice {
        Notice {
            at: now_unix() - ago,
            text: text.into(),
            about: Some(about.into()).filter(|a: &String| !a.is_empty()),
        }
    }

    #[test]
    fn a_card_tells_the_newest_about_its_own_device_for_a_while() {
        let ctx = egui::Context::default();
        let old = notice("laptop", "Sent", NOTICE_SHOWS + 1);
        let st = status(
            vec![old, notice("deck", "Off", 0), notice("", "Hm", 0)],
            None,
        );
        assert_eq!(card_notice(&ctx, &st, "laptop"), None);
        // A device that isn't connected has no line on its card.
        assert!(!on_a_card(&st, &st.notices[1]) && !on_a_card(&st, &st.notices[2]));

        let clip = |ago| Some(notice("laptop", "Clipboard from Laptop", ago));
        let st = status(vec![notice("laptop", "Sent", 5)], clip(30));
        assert!(on_a_card(&st, &st.notices[0]));
        assert_eq!(card_notice(&ctx, &st, "laptop").unwrap(), "Sent");
        let st = status(vec![notice("laptop", "Sent", 5)], clip(1));
        let text = card_notice(&ctx, &st, "laptop").unwrap();
        assert!(text.starts_with("Clipboard from Laptop"), "{text}");
        assert_eq!(card_notice(&ctx, &st, "deck"), None);
    }
}
