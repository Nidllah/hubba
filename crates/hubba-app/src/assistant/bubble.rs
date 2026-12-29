//! The chat bubble: a round button in the window's corner, and the chat it opens on top of
//! the page. It only shows what [`Assistant`] says and sends what the person does.

use std::time::Duration;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Area, Color32, CornerRadius, Frame, Id, Key, Layout, Margin,
    Modifiers, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit,
};
use hubba_core::chat::{list_mark, parts, Choice, Manner, RemoteChat, LONGEST};
use hubba_core::theme::{self, FilledButton as _, Palette, ThemedText as _};
use hubba_core::PluginContext;

use super::errand::{Errand, Told};
use super::{ollama, sentence, Assistant, Change, Command, Event, Question};

/// The round button, and the space around it and the chat.
const BUTTON: f32 = 48.0;
const SPACE: f32 = 20.0;
const GAP: f32 = 12.0;
const SIZE: egui::Vec2 = vec2(370.0, 510.0);

/// The button in the chat's top line.
const HOW: &str = "How it writes";

/// How long the model normally takes to start. Only for how fast the bar moves.
const WAKES_IN: f32 = 5.0;

/// How it is doing, as the word beside its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mood {
    Waking,
    /// Waits for a yes to start on a busy graphics card.
    Asleep,
    Ready,
    Thinking,
    /// Waits for the answer to a question of its own.
    Asking,
    /// It couldn't start. The reason is the last thing in the chat.
    Off,
    /// The computer it runs on can't be reached.
    Away,
}

/// A question can be answered once it has been on the screen this long (seconds): a second
/// press of a double-click was never meant for the question that came after the first.
const READ: f64 = 0.5;

/// Where the assistant of this chat is.
enum Line {
    Here(Assistant),
    There(RemoteChat),
    /// It can't be reached.
    Cut,
}

/// One thing in the chat, oldest first.
#[derive(Debug)]
enum Said {
    Person(String),
    Assistant(String),
    Changed {
        number: usize,
        change: Change,
        undone: bool,
    },
    Asked {
        question: Question,
        answer: Option<bool>,
    },
    Failed(String),
}

/// What the person did in the chat this frame.
enum Did {
    Send(Command),
    /// Show how it writes, or save it.
    Pick,
    Picked,
    TryAgain,
    Close,
    /// Show this task on its board.
    Open(String),
}

/// How it writes, while the person changes it.
struct Picking {
    manner: Manner,
    /// They haven't picked before.
    first: bool,
    /// It has been scrolled to.
    seen: bool,
}

struct Talk {
    line: Line,
    /// What this device is doing for an assistant on another one.
    errand: Option<Errand>,
    /// The computer it runs on, if that isn't this one.
    host: Option<String>,
    mood: Mood,
    said: Vec<Said>,
    /// Answers to the last question that can be clicked.
    choices: Vec<Choice>,
    /// How it writes. `None`: it hasn't said yet.
    manner: Option<Manner>,
    /// The person is picking that now.
    picking: Option<Picking>,
    draft: String,
    /// Something was sent while the model was still starting.
    early: bool,
    /// Seconds (egui's clock) when the bar began to move.
    since: Option<f64>,
    /// The same clock, when the open question was first drawn.
    asked: Option<f64>,
    /// Height of what is in the chat, to keep a short one at the bottom.
    height: f32,
    /// Put the cursor in the text field.
    focus: bool,
}

impl Talk {
    fn new(line: Line, host: Option<String>) -> Self {
        Self {
            mood: match line {
                Line::Cut => Mood::Away,
                Line::Here(_) | Line::There(_) => Mood::Waking,
            },
            line,
            errand: None,
            host,
            said: Vec::new(),
            choices: Vec::new(),
            manner: None,
            picking: None,
            draft: String::new(),
            early: false,
            since: None,
            asked: None,
            height: 0.0,
            focus: true,
        }
    }

    /// Take in everything the assistant said since the last frame.
    fn listen(&mut self, ctx: &egui::Context, data: &PluginContext) {
        use std::sync::mpsc::TryRecvError;
        loop {
            // First what is done here, so that no question from the other computer can come
            // in between and take the person's yes to this one.
            if let Some(errand) = &self.errand {
                match errand.told.try_recv() {
                    Ok(Told::Ask(question)) => self.heard(Event::Ask(question)),
                    Ok(Told::Done(result, change)) => {
                        self.errand = None;
                        if let Some(change) = change {
                            // It has no number: it can't be undone.
                            self.heard(Event::Changed(usize::MAX, change));
                        }
                        self.send(Command::Used(result));
                    }
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => {
                        self.errand = None;
                        self.send(Command::Used(Err("it didn't work".into())));
                    }
                }
                continue;
            }
            let event = match &self.line {
                Line::Here(a) => a.events.try_recv(),
                Line::There(c) => c.events.try_recv(),
                Line::Cut => return,
            };
            match event {
                Ok(Event::Use { tool, args }) => {
                    let window = ctx.clone();
                    let wake = move || window.request_repaint();
                    self.errand = Some(Errand::start(data.data_dir(), tool, args, wake));
                    // A question that was still open is over: the next yes is for this.
                    self.mood = Mood::Thinking;
                }
                Ok(event) => self.heard(event),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    // It says why when it stops by itself.
                    let told = matches!(self.said.last(), Some(Said::Failed(_)));
                    self.mood = match self.line {
                        Line::There(_) if !told => Mood::Away,
                        _ => Mood::Off,
                    };
                    self.line = Line::Cut;
                    return;
                }
            }
        }
    }

    fn heard(&mut self, event: Event) {
        match event {
            Event::Waking => {
                self.mood = Mood::Waking;
                self.since = None;
            }
            Event::Busy { .. } => self.mood = Mood::Asleep,
            Event::Ready if self.early => {
                self.early = false;
                self.mood = Mood::Thinking;
            }
            Event::Ready => self.mood = Mood::Ready,
            Event::Text(text) => match self.said.last_mut() {
                Some(Said::Assistant(all)) => all.push_str(&text),
                _ => self.said.push(Said::Assistant(text)),
            },
            Event::Choices(choices) => self.choices = choices,
            Event::Manner { manner, chosen } => {
                if !chosen {
                    self.picking = Some(Picking {
                        manner: manner.clone(),
                        first: true,
                        seen: false,
                    });
                }
                self.manner = Some(manner);
            }
            Event::Changed(number, change) => self.said.push(Said::Changed {
                number,
                change,
                undone: false,
            }),
            Event::Undone(which) => {
                for said in &mut self.said {
                    if let Said::Changed { number, undone, .. } = said {
                        *undone |= *number == which;
                    }
                }
            }
            Event::Ask(question) => {
                self.mood = Mood::Asking;
                self.asked = None;
                self.said.push(Said::Asked {
                    question,
                    answer: None,
                });
            }
            Event::Use { .. } => {} // see `listen`
            Event::Failed(why) => self.said.push(Said::Failed(why)),
        }
    }

    /// Can something be sent now? One thing at a time.
    fn can_send(&self) -> bool {
        self.mood == Mood::Ready || (self.mood == Mood::Waking && !self.early)
    }

    /// Is this the number (in `said`) of the question that waits for an answer? Only one
    /// can: the last thing said.
    fn waits(&self, number: usize) -> bool {
        self.mood == Mood::Asking
            && number + 1 == self.said.len()
            && matches!(self.said.last(), Some(Said::Asked { answer: None, .. }))
    }

    /// The person is done picking how it writes.
    fn picked(&mut self) {
        if let Some(picking) = self.picking.take() {
            let manner = picking.manner.tidy();
            self.manner = Some(manner.clone());
            self.send(Command::Manner(manner));
        }
    }

    fn send(&mut self, command: Command) {
        match &command {
            Command::Manner(_) => {}
            Command::StartAnyway => self.mood = Mood::Waking,
            Command::Say(text) => {
                self.choices.clear();
                self.said.push(Said::Person(text.clone()));
                if self.mood == Mood::Waking {
                    self.early = true;
                } else {
                    self.mood = Mood::Thinking;
                }
            }
            Command::Answer(yes) => {
                if let Some(Said::Asked { answer, .. }) = self.said.last_mut() {
                    *answer = Some(*yes);
                }
                self.mood = Mood::Thinking;
            }
            Command::Undo(_) | Command::Used(_) => self.mood = Mood::Thinking,
        }
        if let (Command::Answer(yes), Some(errand)) = (&command, &self.errand) {
            errand.answer(*yes);
            return;
        }
        match &self.line {
            Line::Here(a) => a.send(command),
            Line::There(c) => c.send(command),
            Line::Cut => {}
        }
    }
}

#[derive(Default)]
pub struct Bubble {
    talk: Option<Talk>,
}

impl Bubble {
    /// Close the chat, which takes the model off the graphics card.
    pub fn close(&mut self) {
        self.talk = None;
    }

    /// hubba quits: wait a moment for the graphics card to be freed.
    pub fn quit(&mut self) {
        if let Some(talk) = self.talk.take() {
            if let Line::Here(assistant) = talk.line {
                assistant.close(Duration::from_secs(2));
            }
        }
    }

    /// The other computer this chat runs on, if it does.
    pub fn host(&self) -> Option<&str> {
        self.talk.as_ref()?.host.as_deref()
    }

    /// Esc closes the chat. Call it before the page is drawn, which may close something too.
    pub fn esc(&mut self, ctx: &egui::Context) {
        if self.talk.is_some() && hubba_core::edit::esc_closes(ctx) {
            ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            self.close();
        }
    }

    /// Draw the button, and the chat if it is open. Returns the key of a task to show.
    /// `known`: the computer whose assistant was used last, when that wasn't this one.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        data: &PluginContext,
        known: Option<&str>,
    ) -> Option<String> {
        let mut open_task = None;
        // Beside a panel on the right, not on top of it, as long as there is room.
        let room = ctx.content_rect().width() - SIZE.x - 2.0 * SPACE;
        let aside = hubba_core::plugin::take_side_panel(ctx).min(room).max(0.0);
        if let Some(talk) = &mut self.talk {
            talk.listen(ctx, data);
            match window(ctx, p, talk, aside) {
                Some(Did::Send(command)) => {
                    // Started to talk instead: what is picked is what they saw.
                    if matches!(command, Command::Say(_)) {
                        talk.picked();
                    }
                    talk.send(command);
                }
                Some(Did::Pick) => {
                    talk.picking = match talk.picking {
                        Some(_) => None,
                        None => talk.manner.clone().map(|manner| Picking {
                            manner,
                            first: false,
                            seen: false,
                        }),
                    }
                }
                Some(Did::Picked) => talk.picked(),
                Some(Did::TryAgain) => self.talk = Some(start(ctx, data, known)),
                Some(Did::Close) => self.talk = None,
                Some(Did::Open(key)) => open_task = Some(key),
                None => {}
            }
        }
        if button(ctx, p, self.talk.is_some(), aside) {
            self.talk = match self.talk {
                Some(_) => None,
                None => Some(start(ctx, data, known)),
            };
        }
        open_task
    }
}

/// On this computer if it has Ollama, else on the person's other computer.
fn start(ctx: &egui::Context, data: &PluginContext, known: Option<&str>) -> Talk {
    let window = ctx.clone();
    let wake = move || window.request_repaint();
    let hub = data.chats();
    if !ollama::is_installed() {
        let mut hosts = hub.hosts().into_iter();
        if let Some(host) = hosts.next() {
            let chat = RemoteChat::open(&hub, &host.id, wake);
            return Talk::new(Line::There(chat), Some(host.name));
        }
        if let Some(known) = known {
            return Talk::new(Line::Cut, Some(known.to_owned()));
        }
    }
    Talk::new(Line::Here(Assistant::open(data.data_dir(), wake)), None)
}

/// The round button. Returns whether it was clicked.
fn button(ctx: &egui::Context, p: &Palette, open: bool, aside: f32) -> bool {
    let name = if open {
        "Close the assistant"
    } else {
        "Open the assistant"
    };
    Area::new(Id::unique("hubba-assistant-button"))
        .order(Order::Middle)
        .anchor(Align2::RIGHT_BOTTOM, [-SPACE - aside, -SPACE])
        .show(ctx, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let hot = r.hovered() || r.has_focus();
            let (fill, line, sign) = match (open, hot) {
                (true, _) => (p.accent, p.accent, p.on_accent(true)),
                (false, true) => (p.hover, p.accent, p.accent),
                (false, false) => (p.panel, p.line, p.accent),
            };
            let shadow = egui::Shadow {
                offset: [0, 4],
                blur: 14,
                spread: 0,
                color: p.shadow,
            };
            let round = CornerRadius::same((BUTTON / 2.0) as u8);
            ui.painter().add(shadow.as_shape(rect, round));
            let radius = BUTTON / 2.0;
            ui.painter()
                .circle(rect.center(), radius, fill, Stroke::new(1.0, line));
            if open {
                cross(ui.painter(), rect.center(), sign);
            } else {
                speech(ui.painter(), rect.center(), 1.25, sign);
            }
            r.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(name)
                .clicked()
        })
        .inner
}

/// A speech bubble, drawn: no font has one that looks the same everywhere.
fn speech(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32) {
    let at = |x: f32, y: f32| center + vec2(x, y) * scale;
    let outline = vec![
        at(-7.0, -6.5),
        at(7.0, -6.5),
        at(7.0, 3.5),
        at(-2.5, 3.5),
        at(-7.0, 7.5),
    ];
    painter.add(Shape::closed_line(outline, Stroke::new(1.6, color)));
}

fn cross(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let a = vec2(5.5, 5.5);
    let b = vec2(5.5, -5.5);
    painter.line_segment([center - a, center + a], stroke);
    painter.line_segment([center - b, center + b], stroke);
}

/// The chat. It never covers more than hubba's window has.
fn window(ctx: &egui::Context, p: &Palette, talk: &mut Talk, aside: f32) -> Option<Did> {
    let above = SPACE + BUTTON + GAP;
    let room = ctx.content_rect().size() - vec2(2.0 * SPACE, above + SPACE);
    let size = SIZE.min(room);
    Area::new(Id::unique("hubba-assistant"))
        .order(Order::Middle)
        .anchor(Align2::RIGHT_BOTTOM, [-SPACE - aside, -above])
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.side)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(p.corner.dialog)
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: p.shadow,
                })
                .show(ui, |ui| {
                    ui.set_min_size(size);
                    ui.set_max_size(size);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let can_pick = talk.manner.is_some() && !matches!(talk.line, Line::Cut);
                    let pick = header(ui, p, talk.host.as_deref(), talk.mood, can_pick);
                    let field = 62.0;
                    let middle = vec2(size.x, ui.available_height() - field);
                    let did = ui
                        .allocate_ui_with_layout(middle, Layout::top_down(Align::Min), |ui| {
                            ui.set_min_size(middle);
                            talked(ui, p, talk)
                        })
                        .inner;
                    pick.then_some(Did::Pick).or(did).or(write(ui, p, talk))
                })
                .inner
        })
        .inner
}

/// `host`: the computer it runs on, if that isn't this one. Always shown: what the person
/// writes goes there. Returns whether they want to see how it writes.
fn header(ui: &mut egui::Ui, p: &Palette, host: Option<&str>, mood: Mood, can_pick: bool) -> bool {
    let (word, color) = match mood {
        Mood::Waking => ("Waking up…", p.muted),
        Mood::Asleep => ("Asleep", p.muted),
        Mood::Ready => ("Ready", p.success),
        Mood::Thinking => ("Thinking…", p.muted),
        Mood::Asking => ("Waiting for you", p.warning),
        Mood::Off => ("Off", p.warning),
        Mood::Away => ("Offline", p.warning),
    };
    let row = Frame::new().inner_margin(Margin::symmetric(16, 12));
    let row = row.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = 8.0;
            let (sign, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            speech(ui.painter(), sign.center(), 1.0, p.accent);
            let name = RichText::new("Assistant").size(p.size.group).title(p);
            ui.label(name.color(p.text));
            if let Some(host) = host {
                let text = |t: &str| RichText::new(t).size(p.size.note).color(p.muted);
                // A long name is cut, not what stands after it.
                let after = if can_pick { [word, HOW] } else { [word, ""] }.map(|t| {
                    let text = egui::WidgetText::from(text(t));
                    let text = text.into_galley(ui, None, f32::INFINITY, egui::TextStyle::Body);
                    text.size().x + ui.spacing().item_spacing.x
                });
                let room = ui.available_width() - after[0] - after[1];
                ui.scope(|ui| {
                    ui.set_max_width(room.max(0.0));
                    ui.add(egui::Label::new(text(&format!("· {host}"))).truncate())
                        .on_hover_text(format!("It runs on {host}"));
                });
            }
            ui.label(RichText::new(word).size(p.size.note).color(color));
            can_pick
                && ui
                    .with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let quiet = theme::Tone::Quiet;
                        theme::text_button(ui, HOW, p.size.note, quiet).clicked()
                    })
                    .inner
        })
        .inner
    });
    line_below(ui, p, row.response.rect);
    row.inner
}

fn line_below(ui: &egui::Ui, p: &Palette, rect: Rect) {
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
}

/// Everything said, with the newest at the bottom.
fn talked(ui: &mut egui::Ui, p: &Palette, talk: &mut Talk) -> Option<Did> {
    let mut did = None;
    let room = ui.available_height();
    ScrollArea::vertical()
        .id_salt("hubba-assistant-said")
        .auto_shrink(false)
        .stick_to_bottom(talk.picking.is_none())
        .show(ui, |ui| {
            // The sentence stands at the top and doesn't move while it is changed.
            if talk.picking.is_none() {
                ui.add_space((room - talk.height).max(0.0));
            }
            let content = Frame::new()
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let can_undo = talk.mood == Mood::Ready;
                    let now = ui.input(|i| i.time);
                    for (number, said) in talk.said.iter().enumerate() {
                        let waits = talk.waits(number);
                        let pressed = one(ui, p, said, can_undo, waits);
                        // Else it just came, and they can't have read it.
                        let read = !waits || now - *talk.asked.get_or_insert(now) >= READ;
                        did = pressed.filter(|_| read).or(did.take());
                    }
                    if talk.mood == Mood::Ready && talk.picking.is_none() {
                        let said = sentence::choices(ui, p, &talk.choices);
                        did = said.map(|s| Did::Send(Command::Say(s))).or(did.take());
                    }
                    if let Some(picking) = &mut talk.picking {
                        let top = ui.cursor().min;
                        if sentence::in_chat(ui, p, &mut picking.manner, picking.first) {
                            did = Some(Did::Picked);
                        }
                        // From its first word, also when it is higher than the chat.
                        if !std::mem::replace(&mut picking.seen, true) {
                            let first = Rect::from_min_size(top, vec2(1.0, 1.0));
                            ui.scroll_to_rect(first, Some(Align::TOP));
                        }
                    }
                    did = below(ui, p, talk).or(did.take());
                });
            talk.height = content.response.rect.height();
            hubba_core::focus::follow(ui);
        });
    did
}

/// What comes after everything said: how it is doing, when that needs more than a word.
fn below(ui: &mut egui::Ui, p: &Palette, talk: &mut Talk) -> Option<Did> {
    match talk.mood {
        Mood::Waking => {
            let computer = talk.host.as_deref().unwrap_or("your computer");
            ui.label(format!("Loading the model on {computer}."));
            let now = ui.input(|i| i.time);
            let passed = (now - *talk.since.get_or_insert(now)) as f32;
            // Slower and slower, so it never says it is done before it is.
            let part = 1.0 - (-2.0 * passed / WAKES_IN).exp();
            let bar = egui::ProgressBar::new(part).desired_height(6.0);
            theme::progress(ui, p, bar);
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            None
        }
        Mood::Asleep => {
            title(ui, p, "Your graphics card is busy");
            quiet(
                ui,
                p,
                "Something is using most of it, maybe a game. Start the assistant anyway?",
            );
            let [start, not_now] = two_buttons(ui, p, ("Start anyway", None), "Not now");
            if start {
                Some(Did::Send(Command::StartAnyway))
            } else {
                not_now.then_some(Did::Close)
            }
        }
        Mood::Ready if talk.said.is_empty() && talk.picking.is_none() => {
            quiet(
                ui,
                p,
                "Ask about your tasks, or say what to add or change. Write in the language you like.",
            );
            None
        }
        Mood::Away => {
            let computer = talk.host.as_deref().unwrap_or("your computer");
            title(ui, p, &format!("Can't reach {computer}"));
            quiet(
                ui,
                p,
                "The assistant runs there. Turn it on, start hubba on it, and try again.",
            );
            try_again(ui, p)
        }
        Mood::Off => try_again(ui, p),
        Mood::Ready | Mood::Thinking | Mood::Asking => None,
    }
}

/// `waits`: it is the question that can be answered now.
fn one(ui: &mut egui::Ui, p: &Palette, said: &Said, can_undo: bool, waits: bool) -> Option<Did> {
    match said {
        Said::Person(text) => {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let widest = ui.available_width() * 0.85;
                Frame::new()
                    .fill(p.nav_on)
                    .corner_radius(p.corner.card)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(widest);
                        let text = egui::Label::new(RichText::new(text).color(p.text));
                        ui.add(text.wrap().halign(Align::LEFT));
                    });
            });
            None
        }
        Said::Assistant(text) => with_links(ui, p, text.trim()).map(Did::Open),
        Said::Changed {
            number,
            change,
            undone,
        } => changed(ui, p, *number, change, *undone, can_undo),
        Said::Asked { question, answer } => asked(ui, p, question, *answer, waits),
        Said::Failed(why) => {
            ui.add(egui::Label::new(RichText::new(why).color(p.warning)).wrap());
            None
        }
    }
}

/// A card for something it changed: what, and Undo.
fn changed(
    ui: &mut egui::Ui,
    p: &Palette,
    number: usize,
    change: &Change,
    undone: bool,
    can_undo: bool,
) -> Option<Did> {
    let mut did = None;
    theme::card(p, false).show(ui, |ui| {
        let lowest = std::mem::take(&mut ui.spacing_mut().interact_size.y);
        ui.horizontal(|ui| {
            let undo = change.can_undo && !undone;
            let beside = if undo { 72.0 } else { 0.0 };
            let words = vec2(ui.available_width() - beside, 0.0);
            ui.allocate_ui_with_layout(words, Layout::top_down(Align::Min), |ui| {
                ui.set_width(words.x);
                ui.spacing_mut().item_spacing.y = 3.0;
                let (what, about) = match change.text.split_once(" · ") {
                    Some((what, about)) => (what, Some(about)),
                    None => (change.text.as_str(), None),
                };
                let (what, color) = if undone {
                    (format!("Taken back: {what}"), p.muted)
                } else {
                    (what.to_owned(), p.success)
                };
                ui.label(RichText::new(what).size(p.size.note).color(color));
                let Some(about) = about else { return };
                let about = RichText::new(about).bold(p).color(p.text);
                match &change.task {
                    Some(key) if !undone => {
                        let title = egui::Label::new(about).wrap().sense(Sense::click());
                        let title = ui
                            .add(title)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Open the task");
                        if title.clicked() {
                            did = Some(Did::Open(key.clone()));
                        }
                    }
                    _ => {
                        ui.add(egui::Label::new(about).wrap());
                    }
                }
            });
            if undo {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().interact_size.y = lowest;
                    let undo = ui.add_enabled(can_undo, egui::Button::new("Undo"));
                    let undo = undo.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if undo.clicked() {
                        did = Some(Did::Send(Command::Undo(number)));
                    }
                });
            }
        });
    });
    did
}

/// A question of its own, with its two answers while it `waits` for one.
fn asked(
    ui: &mut egui::Ui,
    p: &Palette,
    q: &Question,
    answer: Option<bool>,
    waits: bool,
) -> Option<Did> {
    title(ui, p, &q.title);
    theme::card(p, false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&q.about).color(p.text)).wrap());
    });
    if let Some(yes) = answer {
        quiet(
            ui,
            p,
            &format!("You said: {}", if yes { &q.yes } else { &q.no }),
        );
        return None;
    }
    if !waits {
        return None;
    }
    let fill = if q.danger { p.danger } else { p.accent };
    let [yes, no] = two_buttons(ui, p, (&q.yes, Some(fill)), &q.no);
    (yes || no).then_some(Did::Send(Command::Answer(yes)))
}

fn title(ui: &mut egui::Ui, p: &Palette, text: &str) {
    let text = RichText::new(text).size(p.size.question).title(p);
    ui.add(egui::Label::new(text.color(p.text)).wrap());
}

fn quiet(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
}

fn two_buttons(
    ui: &mut egui::Ui,
    p: &Palette,
    (first, fill): (&str, Option<Color32>),
    second: &str,
) -> [bool; 2] {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let width = (ui.available_width() - 8.0) / 2.0;
        [
            wide_button(ui, first, fill, p, width),
            wide_button(ui, second, None, p, width),
        ]
    })
    .inner
}

fn try_again(ui: &mut egui::Ui, p: &Palette) -> Option<Did> {
    // In a row, which puts the text in the middle of the button.
    let clicked = ui.horizontal(|ui| {
        let width = ui.available_width();
        wide_button(ui, "Try again", None, p, width)
    });
    clicked.inner.then_some(Did::TryAgain)
}

fn wide_button(
    ui: &mut egui::Ui,
    text: &str,
    fill: Option<Color32>,
    p: &Palette,
    width: f32,
) -> bool {
    let size = vec2(width, 34.0);
    let button = match fill {
        Some(fill) => {
            egui::Button::new(RichText::new(text).bold(p).color(p.on_fill)).filled(p, fill)
        }
        None => egui::Button::new(RichText::new(text).bold(p)),
    };
    ui.add(button.min_size(size))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// The text field and its button.
fn write(ui: &mut egui::Ui, p: &Palette, talk: &mut Talk) -> Option<Did> {
    line_below(
        ui,
        p,
        Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0)),
    );
    let id = Id::unique("hubba-assistant-field");
    let shut = matches!(
        talk.mood,
        Mood::Asleep | Mood::Off | Mood::Away | Mood::Asking
    );
    let mut send = false;
    Frame::new()
        .inner_margin(Margin::symmetric(12, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let field = TextEdit::singleline(&mut talk.draft)
                    .id(id)
                    .hint_text("Ask or tell hubba…")
                    .char_limit(LONGEST)
                    .margin(Margin::symmetric(12, 9))
                    .desired_width(ui.available_width() - 38.0 - 8.0);
                let field = ui.add_enabled(!shut, field);
                if std::mem::take(&mut talk.focus) {
                    field.request_focus();
                }
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter {
                    // Ready for the next thing, also when this one has to wait.
                    field.request_focus();
                }
                let ready = talk.can_send() && !talk.draft.trim().is_empty();
                let (rect, r) = ui.allocate_exact_size(
                    vec2(38.0, field.rect.height()),
                    if ready {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ready, "Send"));
                let fill = if ready { p.accent } else { p.button };
                ui.painter().rect_filled(rect, p.corner.button, fill);
                arrow(
                    ui.painter(),
                    rect.center(),
                    if ready { p.on_accent(true) } else { p.muted },
                );
                if ready {
                    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                    send = enter || r.on_hover_text("Send").clicked();
                }
            });
        });
    send.then(|| {
        talk.focus = true;
        Did::Send(Command::Say(
            std::mem::take(&mut talk.draft).trim().to_owned(),
        ))
    })
}

fn arrow(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let top = pos2(center.x, center.y - 6.0);
    painter.line_segment([pos2(center.x, center.y + 6.0), top], stroke);
    painter.line_segment([top, top + vec2(-4.5, 4.5)], stroke);
    painter.line_segment([top, top + vec2(4.5, 4.5)], stroke);
}

/// Text where each task's key can be clicked. Returns the key that was.
fn with_links(ui: &mut egui::Ui, p: &Palette, text: &str) -> Option<String> {
    let mut clicked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        // Lines as close as in any other text.
        ui.spacing_mut().interact_size.y = 0.0;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            // Small models like to write Markdown.
            let line = line.replace("**", "");
            let (mark, line) = list_mark(&line);
            ui.horizontal_top(|ui| {
                // What wraps in a list starts below the words, not below the dot.
                if let Some(mark) = mark {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    ui.label(RichText::new(mark).color(p.muted));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    for (part, is_key) in parts(line) {
                        if !is_key {
                            ui.label(RichText::new(part).color(p.text));
                        } else if ui.link(RichText::new(part).color(p.accent)).clicked() {
                            clicked = Some(part.to_owned());
                        }
                    }
                });
            });
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc};

    use egui::epaint::ClippedShape;

    use super::*;

    /// A chat with nobody behind it: what the test says it says, and what was sent to it.
    struct Pretend {
        ctx: egui::Context,
        bubble: Bubble,
        says: mpsc::Sender<Event>,
        sent: mpsc::Receiver<Command>,
    }

    impl Pretend {
        fn new() -> Self {
            let (commands, sent) = mpsc::sync_channel(8);
            let (says, events) = mpsc::channel();
            let assistant = Assistant {
                commands: Some(commands),
                events,
                stop: Arc::default(),
                gone: mpsc::channel().1,
            };
            let ctx = egui::Context::default();
            hubba_core::edit::install(&ctx);
            Self {
                ctx,
                bubble: Bubble {
                    talk: Some(Talk::new(Line::Here(assistant), None)),
                },
                says,
                sent,
            }
        }

        fn mood(&self) -> Mood {
            self.bubble.talk.as_ref().unwrap().mood
        }

        fn frame(&mut self, size: egui::Vec2, events: Vec<egui::Event>) -> Vec<ClippedShape> {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let data = PluginContext::new(std::env::temp_dir().join("hubba-no-such-folder"));
            let bubble = &mut self.bubble;
            let mut out = self.ctx.run_ui(input, |ui| {
                let p = theme::palette(ui.ctx());
                bubble.esc(ui.ctx());
                bubble.show(ui.ctx(), &p, &data, None);
                hubba_core::edit::end_frame(ui.ctx());
            });
            out.textures_delta.clear();
            out.shapes
        }

        fn hears(&mut self, events: impl IntoIterator<Item = Event>) {
            for event in events {
                self.says.send(event).unwrap();
            }
            self.frame(BIG, vec![]);
        }

        fn write(&mut self, text: &str) {
            self.frame(BIG, vec![egui::Event::Text(text.into())]);
            self.frame(BIG, vec![key(Key::Enter)]);
        }
    }

    const BIG: egui::Vec2 = vec2(1280.0, 800.0);

    fn key(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn question() -> Question {
        Question {
            title: "Delete this task?".into(),
            about: "HEMS-9 · Rätta stavfel".into(),
            yes: "Delete".into(),
            no: "Keep it".into(),
            danger: true,
        }
    }

    #[test]
    fn what_is_written_early_is_sent_and_only_one_thing_at_a_time() {
        let mut chat = Pretend::new();
        chat.hears([Event::Waking]);
        chat.write("hej");
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Say(t)) if t == "hej"));
        chat.write("en sak till");
        assert!(
            chat.sent.try_recv().is_err(),
            "the first isn't answered yet"
        );
        chat.hears([Event::Ready]);
        assert_eq!(chat.mood(), Mood::Thinking, "it answers what came early");
        chat.hears([Event::Text("Hej!".into()), Event::Ready]);
        assert_eq!(chat.mood(), Mood::Ready);
        chat.frame(BIG, vec![key(Key::Enter)]);
        assert!(
            matches!(chat.sent.try_recv(), Ok(Command::Say(t)) if t == "en sak till"),
            "it was kept in the field"
        );
    }

    #[test]
    fn a_question_waits_and_esc_closes() {
        let mut chat = Pretend::new();
        chat.hears([Event::Ready, Event::Ask(question())]);
        assert_eq!(chat.mood(), Mood::Asking);
        chat.write("ja");
        assert!(chat.sent.try_recv().is_err(), "only its buttons answer");
        chat.frame(BIG, vec![key(Key::Escape)]);
        chat.frame(BIG, vec![key(Key::Escape)]);
        assert!(chat.bubble.talk.is_none());
        assert_eq!(
            chat.sent.try_recv().unwrap_err(),
            mpsc::TryRecvError::Disconnected,
            "the model leaves the graphics card"
        );
    }

    #[test]
    fn fits_in_the_smallest_window() {
        let mut chat = Pretend::new();
        let long = "Ett ganska långt svar om HEMS-5. ".repeat(40);
        chat.hears([Event::Ready, Event::Text(long), Event::Ask(question())]);
        let small = vec2(640.0, 480.0);
        for _ in 0..3 {
            chat.frame(small, vec![]);
        }
        let area = egui::AreaState::load(&chat.ctx, Id::unique("hubba-assistant")).unwrap();
        let window = Rect::from_min_size(Pos2::ZERO, small);
        assert!(window.contains_rect(area.rect()), "{:?}", area.rect());
    }

    /// The other computer can't get a yes to its own question used for something else.
    #[test]
    fn a_yes_belongs_to_the_question_that_is_shown() {
        let mut chat = Pretend::new();
        let use_it = Event::Use {
            tool: "devices_run_command".into(),
            args: serde_json::json!({"device": "nobody", "command": "lock"}),
        };
        chat.hears([Event::Ready, use_it, Event::Ask(question())]);
        // What is asked for is refused here, before the question after it is shown.
        let start = std::time::Instant::now();
        while chat.mood() != Mood::Asking {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
            chat.frame(BIG, vec![]);
        }
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Used(Err(_)))));
        assert!(chat.sent.try_recv().is_err());
        assert!(chat.bubble.talk.as_ref().unwrap().errand.is_none());
    }

    /// The middle of the button that says this, if there is one.
    fn find(chat: &mut Pretend, label: &str) -> Option<Pos2> {
        fn text(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                egui::Shape::Vec(all) => all.iter().find_map(|s| text(s, label)),
                _ => None,
            }
        }
        let shapes = chat.frame(BIG, vec![]);
        shapes.iter().find_map(|s| text(&s.shape, label))
    }

    fn press(chat: &mut Pretend, at: Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        chat.frame(BIG, vec![egui::Event::PointerMoved(at)]);
        chat.frame(BIG, vec![button(true)]);
        chat.frame(BIG, vec![button(false)]);
    }

    /// The pretend clock goes one frame at a time.
    fn wait(chat: &mut Pretend) {
        for _ in 0..40 {
            chat.frame(BIG, vec![]);
        }
    }

    #[test]
    fn only_the_last_question_can_be_answered() {
        let ask = |yes: &str| {
            Event::Ask(Question {
                yes: yes.into(),
                ..question()
            })
        };
        let mut chat = Pretend::new();
        chat.hears([Event::Ready, ask("First")]);
        wait(&mut chat);
        assert!(find(&mut chat, "First").is_some());
        chat.hears([ask("Second")]);
        wait(&mut chat);
        assert_eq!(find(&mut chat, "First"), None);
        let second = find(&mut chat, "Second").unwrap();
        press(&mut chat, second);
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Answer(true))));

        // Nor when something is to be done here meanwhile, before that has its own question.
        chat.hears([ask("Third")]);
        wait(&mut chat);
        chat.says
            .send(Event::Use {
                tool: "devices_run_command".into(),
                args: serde_json::json!({"device": "nobody", "command": "lock"}),
            })
            .unwrap();
        assert_eq!(find(&mut chat, "Third"), None);
    }

    #[test]
    fn a_double_click_answers_one_question() {
        let mut chat = Pretend::new();
        chat.hears([Event::Ready, Event::Ask(question())]);
        wait(&mut chat);
        let at = find(&mut chat, "Delete").unwrap();
        press(&mut chat, at);
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Answer(true))));
        chat.hears([Event::Ask(question())]);
        for _ in 0..3 {
            chat.frame(BIG, vec![]); // until it has its place
        }
        let at = find(&mut chat, "Delete").unwrap();
        press(&mut chat, at);
        assert!(chat.sent.try_recv().is_err(), "nobody reads that fast");
        wait(&mut chat);
        assert_eq!(find(&mut chat, "Delete"), Some(at));
        press(&mut chat, at);
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Answer(true))));
    }

    #[test]
    fn says_which_other_computer_it_runs_on() {
        let mut chat = Pretend::new();
        chat.hears([manner(true), Event::Waking, Event::Ready]);
        assert_eq!(find(&mut chat, "· PC"), None);
        chat.bubble.talk.as_mut().unwrap().host = Some("PC".into());
        let name = find(&mut chat, "· PC").unwrap();
        // A long name leaves room for the rest.
        let how = find(&mut chat, HOW).unwrap();
        let long = "A computer with a really long name (2)";
        chat.bubble.talk.as_mut().unwrap().host = Some(long.into());
        assert_eq!(find(&mut chat, HOW), Some(how));
        let word = find(&mut chat, "Ready").unwrap();
        assert!(name.x < word.x && word.x < how.x, "{name} {word} {how}");
    }

    #[test]
    fn another_computer_that_is_gone_can_be_tried_again() {
        let hub = Arc::new(hubba_core::chat::ChatHub::default());
        hub.set_host("pc", Some("PC"));
        let mut chat = Pretend::new();
        let there = RemoteChat::open(&hub, "pc", || {});
        chat.bubble.talk = Some(Talk::new(Line::There(there), Some("PC".into())));
        chat.frame(BIG, vec![]);
        assert_eq!(chat.mood(), Mood::Waking);
        assert_eq!(chat.bubble.host(), Some("PC"));
        hub.gone("pc");
        chat.frame(BIG, vec![]);
        assert_eq!(chat.mood(), Mood::Away);
    }

    #[test]
    fn the_end_of_the_assistant_can_be_tried_again() {
        let mut chat = Pretend::new();
        chat.hears([Event::Waking, Event::Failed("No model".into())]);
        chat.says = mpsc::channel().0;
        chat.frame(BIG, vec![]);
        assert_eq!(chat.mood(), Mood::Off);
    }

    fn manner(chosen: bool) -> Event {
        Event::Manner {
            manner: Manner::default(),
            chosen,
        }
    }

    #[test]
    fn asks_how_to_write_the_first_time() {
        let mut chat = Pretend::new();
        chat.hears([manner(false), Event::Waking, Event::Ready]);
        let picking = |chat: &Pretend| chat.bubble.talk.as_ref().unwrap().picking.is_some();
        assert!(picking(&chat));
        let small = vec2(640.0, 480.0);
        for _ in 0..3 {
            chat.frame(small, vec![]);
        }
        let area = egui::AreaState::load(&chat.ctx, Id::unique("hubba-assistant")).unwrap();
        let window = Rect::from_min_size(Pos2::ZERO, small);
        assert!(window.contains_rect(area.rect()), "{:?}", area.rect());
        // Who writes instead has seen what is picked.
        chat.write("hej");
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Manner(_))));
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Say(_))));
        assert!(!picking(&chat));

        let mut chat = Pretend::new();
        chat.hears([manner(true), Event::Waking, Event::Ready]);
        assert!(!picking(&chat));
        chat.write("hej");
        assert!(matches!(chat.sent.try_recv(), Ok(Command::Say(_))));
    }

    #[test]
    fn buttons_go_when_something_is_said() {
        let mut chat = Pretend::new();
        let choice = |text: &str| Choice {
            label: text.into(),
            say: text.into(),
        };
        let choices = vec![choice("Ja"), choice("HOME-1 with quite a long title")];
        chat.hears([
            Event::Text("Ok?".into()),
            Event::Choices(choices),
            Event::Ready,
        ]);
        let left = |chat: &Pretend| chat.bubble.talk.as_ref().unwrap().choices.len();
        assert_eq!(left(&chat), 2);
        chat.write("nej");
        assert_eq!(left(&chat), 0);
    }
}
