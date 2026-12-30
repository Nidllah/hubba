//! The assistant's chat on a phone (T-32): what is on its screen, and what a press does.
//! The app around it (`android/`) only draws [`PhoneChat::state`] and sends an [`Act`].
//!
//! The model runs on one of the person's computers. When it wants something from the
//! person's other devices, the phone does that itself ([`Event::Use`]) and only what the
//! phone's own pages can do: nobody gets further through a chat than without one. The
//! person is asked first, with words made here from the call itself.

use std::sync::mpsc::TryRecvError;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    list_mark, parts, Change, ChatHub, Choice, Command, Event, Manner, Question, RemoteChat, GAPS,
    LONGEST, LONGEST_WISH,
};

/// Longest text the assistant may send to another device. The person has to be able to read
/// it before they say yes.
const LONGEST_SENT: usize = 4_000;

/// A paired device, as the phone knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

/// What the phone can do with the person's other devices.
pub trait Devices {
    fn paired(&self) -> Vec<Device>;
    /// Put `text` on the clipboard of the device with this id.
    fn send_text(&self, device: &str, text: &str) -> Result<(), String>;
}

/// What the person did.
#[derive(Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Act {
    /// Open the chat, or begin again when the computer was gone.
    Open,
    /// The model leaves the graphics card.
    Close,
    Say {
        text: String,
    },
    /// Yes or no to the question with this number in `said`.
    Answer {
        question: usize,
        yes: bool,
    },
    Undo {
        change: usize,
    },
    StartAnyway,
    /// Show how it writes, or go back from that.
    HowItWrites,
    /// Another word in one of the sentence's gaps.
    Pick {
        gap: usize,
        word: bool,
    },
    /// What is written in the field for their own words.
    Own {
        text: String,
    },
    /// Done picking.
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mood {
    Waking,
    /// Waits for a yes to start on a busy graphics card.
    Asleep,
    Ready,
    Thinking,
    /// Waits for the answer to a question.
    Asking,
    /// It couldn't start. The reason is the last thing said.
    Off,
    /// The computer can't be reached.
    Away,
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

struct Talk {
    /// `None`: it ended.
    line: Option<RemoteChat>,
    /// The computer it runs on.
    host: String,
    mood: Mood,
    said: Vec<Said>,
    choices: Vec<Choice>,
    /// How it writes. `None`: it hasn't said yet.
    manner: Option<Manner>,
    /// While the person changes that, and whether it is the first time.
    picking: Option<(Manner, bool)>,
    /// Something was sent while the model was still starting.
    early: bool,
    /// Waits for the person's yes: this text, for the device with this id and name.
    sending: Option<(Device, String)>,
}

/// The chat on this phone. One, as long as the app runs.
#[derive(Default)]
pub struct PhoneChat {
    talk: Option<Talk>,
}

impl PhoneChat {
    /// `act`: an [`Act`] as JSON. `wake` is called when [`Self::state`] may have changed.
    pub fn act(
        &mut self,
        act: &str,
        hub: &Arc<ChatHub>,
        devices: &dyn Devices,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        let act: Act = serde_json::from_str(act).map_err(|e| e.to_string())?;
        match act {
            Act::Open => {
                if self.talk.as_ref().is_some_and(|t| t.line.is_some()) {
                    return Ok(());
                }
                let host = hub.hosts().into_iter().next();
                let host = host.ok_or("The computer with the assistant isn't here now")?;
                self.talk = Some(Talk::new(RemoteChat::open(hub, &host.id, wake), host.name));
            }
            Act::Close => self.talk = None,
            other => {
                if let Some(talk) = &mut self.talk {
                    talk.listen(devices);
                    talk.act(other, devices);
                }
            }
        }
        Ok(())
    }

    /// Everything the screen shows, as JSON, with what was said since the last time.
    pub fn state(&mut self, hub: &ChatHub, devices: &dyn Devices) -> Value {
        if let Some(talk) = &mut self.talk {
            talk.listen(devices);
        }
        json!({
            // The computer whose assistant can be used now.
            "host": hub.hosts().first().map(|h| h.name.clone()),
            "talk": self.talk.as_ref().map(Talk::state),
        })
    }
}

impl Talk {
    fn new(line: RemoteChat, host: String) -> Self {
        Self {
            line: Some(line),
            host,
            mood: Mood::Waking,
            said: Vec::new(),
            choices: Vec::new(),
            manner: None,
            picking: None,
            early: false,
            sending: None,
        }
    }

    /// Take in everything that was said since the last time.
    fn listen(&mut self, devices: &dyn Devices) {
        // Not while the phone's own question waits: one from the computer could come in
        // between, and take the person's yes to it.
        while self.sending.is_none() {
            let Some(line) = &self.line else { return };
            match line.events.try_recv() {
                Ok(Event::Use { tool, args }) => self.asked_to(&tool, &args, devices),
                Ok(event) => self.heard(event),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    // It says why when it stops by itself.
                    let told = matches!(self.said.last(), Some(Said::Failed(_)));
                    self.mood = if told { Mood::Off } else { Mood::Away };
                    self.line = None;
                    self.picking = None;
                    self.choices.clear();
                    return;
                }
            }
        }
    }

    fn heard(&mut self, event: Event) {
        match event {
            Event::Waking => self.mood = Mood::Waking,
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
                    self.picking = Some((manner.clone(), true));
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
            Event::Ask(question) => self.ask(question),
            Event::Use { .. } => {} // see `listen`
            Event::Failed(why) => self.said.push(Said::Failed(why)),
        }
    }

    fn ask(&mut self, question: Question) {
        self.mood = Mood::Asking;
        self.said.push(Said::Asked {
            question,
            answer: None,
        });
    }

    fn send(&self, command: Command) {
        if let Some(line) = &self.line {
            line.send(command);
        }
    }

    /// Can something be sent now? One thing at a time.
    fn can_send(&self) -> bool {
        self.mood == Mood::Ready || (self.mood == Mood::Waking && !self.early)
    }

    fn act(&mut self, act: Act, devices: &dyn Devices) {
        match act {
            Act::Say { text } => {
                let text: String = text.trim().chars().take(LONGEST).collect();
                if text.is_empty() || !self.can_send() {
                    return;
                }
                // Started to talk instead: what is picked is what they saw.
                self.save();
                self.choices.clear();
                self.said.push(Said::Person(text.clone()));
                if self.mood == Mood::Waking {
                    self.early = true;
                } else {
                    self.mood = Mood::Thinking;
                }
                self.send(Command::Say(text));
            }
            Act::Answer { question, yes } => self.answer(question, yes, devices),
            Act::Undo { change } if self.mood == Mood::Ready => {
                self.mood = Mood::Thinking;
                self.send(Command::Undo(change));
            }
            Act::StartAnyway if self.mood == Mood::Asleep => {
                self.mood = Mood::Waking;
                self.send(Command::StartAnyway);
            }
            Act::HowItWrites if self.line.is_some() => {
                self.picking = match self.picking {
                    Some(_) => None,
                    None => self.manner.clone().map(|m| (m, false)),
                };
            }
            Act::Pick { gap, word } => {
                if let Some((manner, _)) = &mut self.picking {
                    manner.pick(gap, word);
                }
            }
            Act::Own { text } => {
                if let Some((manner, _)) = &mut self.picking {
                    manner.own = text.chars().take(LONGEST_WISH).collect();
                }
            }
            Act::Save => self.save(),
            // Pressed a moment too late, or done already (`PhoneChat::act`).
            Act::Undo { .. } | Act::StartAnyway | Act::HowItWrites | Act::Open | Act::Close => {}
        }
    }

    fn save(&mut self) {
        if let Some((manner, _)) = self.picking.take() {
            let manner = manner.tidy();
            self.manner = Some(manner.clone());
            self.send(Command::Manner(manner));
        }
    }

    /// Only to the question that was on the screen, and only once.
    fn answer(&mut self, number: usize, yes: bool, devices: &dyn Devices) {
        if self.mood != Mood::Asking || number + 1 != self.said.len() {
            return;
        }
        let Some(Said::Asked { answer, .. }) = self.said.last_mut() else {
            return;
        };
        *answer = Some(yes);
        self.mood = Mood::Thinking;
        let Some((to, text)) = self.sending.take() else {
            self.send(Command::Answer(yes));
            return;
        };
        let done = if yes {
            devices.send_text(&to.id, &text)
        } else {
            Err(super::NO.to_owned())
        };
        if done.is_ok() {
            self.said.push(Said::Changed {
                // It has no number: it can't be taken back.
                number: usize::MAX,
                change: Change {
                    text: format!("Sent text to {}", to.name),
                    task: None,
                    can_undo: false,
                },
                undone: false,
            });
        }
        self.send(Command::Used(done.map(|()| "sent".to_owned())));
    }

    /// The assistant wants something from the person's other devices.
    fn asked_to(&mut self, tool: &str, args: &Value, devices: &dyn Devices) {
        let done = match tool {
            "devices_list_devices" => Ok(list(devices)),
            "devices_send_text" => match text_for(args, devices) {
                Ok((to, text)) => {
                    self.ask(Question {
                        title: format!("Send this to {}?", to.name),
                        about: text.clone(),
                        yes: "Send".into(),
                        no: "Don't".into(),
                        danger: false,
                    });
                    self.sending = Some((to, text));
                    return;
                }
                Err(why) => Err(why),
            },
            "devices_open_link" | "devices_run_command" => Err(
                "This chat is on the person's phone, and the phone can't open links or run \
                 commands on other devices. It can be done from hubba on a computer. Tell them that"
                    .to_owned(),
            ),
            _ => Err(format!("`{tool}` can't be used from here")),
        };
        self.send(Command::Used(done));
    }

    fn state(&self) -> Value {
        let mood = match self.mood {
            Mood::Waking => "waking",
            Mood::Asleep => "asleep",
            Mood::Ready => "ready",
            Mood::Thinking => "thinking",
            Mood::Asking => "asking",
            Mood::Off => "off",
            Mood::Away => "away",
        };
        let picking = self.picking.as_ref();
        json!({
            "host": self.host,
            "mood": mood,
            "said": self.said.iter().map(said).collect::<Vec<_>>(),
            // Only while one can be pressed.
            "choices": if self.mood == Mood::Ready && picking.is_none() { &self.choices[..] } else { &[] },
            "can_send": self.can_send(),
            "can_undo": self.mood == Mood::Ready,
            "can_pick": self.manner.is_some() && self.line.is_some(),
            "picking": picking.map(|(manner, first)| json!({
                "first": first,
                "gaps": GAPS.iter().zip(manner.picks()).map(|(gap, pick)| json!({
                    "before": gap.before, "name": gap.name, "words": gap.words, "pick": pick,
                })).collect::<Vec<_>>(),
                "own": manner.own,
                "longest": LONGEST_WISH,
                "example": manner.example(),
            })),
            "longest": LONGEST,
        })
    }
}

fn said(said: &Said) -> Value {
    match said {
        Said::Person(text) => json!({"by": "person", "text": text}),
        Said::Assistant(text) => json!({"by": "assistant", "lines": lines(text)}),
        Said::Changed {
            number,
            change,
            undone,
        } => {
            let (what, about) = match change.text.split_once(" · ") {
                Some((what, about)) => (what, Some(about)),
                None => (change.text.as_str(), None),
            };
            json!({
                "by": "change", "number": number, "what": what, "about": about,
                "task": change.task, "can_undo": change.can_undo && !undone, "undone": undone,
            })
        }
        Said::Asked { question, answer } => json!({
            "by": "question", "title": question.title, "about": question.about,
            "yes": question.yes, "no": question.no, "danger": question.danger, "answer": answer,
        }),
        Said::Failed(why) => json!({"by": "failed", "text": why}),
    }
}

/// The lines of an answer: the dot or number before it, and its parts, of which those that
/// are the key of a task can be pressed.
fn lines(text: &str) -> Vec<Value> {
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    lines
        .map(|line| {
            // Small models like to write Markdown.
            let line = line.replace("**", "");
            let (mark, line) = list_mark(&line);
            let parts = parts(line).into_iter();
            let parts = parts.map(|(text, is_task)| json!({"text": text, "task": is_task}));
            json!({"mark": mark, "parts": parts.collect::<Vec<_>>()})
        })
        .collect()
}

/// In the shape the assistant knows from the computers' own list.
fn list(devices: &dyn Devices) -> String {
    let all = devices.paired().into_iter().map(|d| {
        json!({
            "id": d.id, "name": d.name, "connected": d.connected, "battery": d.battery,
            "commands": [], "opens_links": false,
        })
    });
    json!({"devices": all.collect::<Vec<_>>(), "this_device": "the person's phone"}).to_string()
}

/// The device and the text of a `devices_send_text`, or why it can't be done.
fn text_for(args: &Value, devices: &dyn Devices) -> Result<(Device, String), String> {
    let wanted = args["device"].as_str().unwrap_or_default().trim();
    let text = args["text"].as_str().unwrap_or_default();
    if text.trim().is_empty() {
        return Err("there is no text to send".into());
    }
    if text.chars().count() > LONGEST_SENT {
        return Err(format!(
            "the text is too long: at most {LONGEST_SENT} characters"
        ));
    }
    let all = devices.paired();
    let part =
        |name: &str| !wanted.is_empty() && name.to_lowercase().contains(&wanted.to_lowercase());
    let mut fitting = all.iter().filter(|d| d.id == wanted || part(&d.name));
    let (Some(to), None) = (fitting.next(), fitting.next()) else {
        let names: Vec<&str> = all.iter().map(|d| d.name.as_str()).collect();
        return Err(format!(
            "`{wanted}` is not one of the paired devices: {}",
            names.join(", ")
        ));
    };
    if !to.connected {
        return Err(format!("{} can't be reached now", to.name));
    }
    Ok((to.clone(), text.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Mutex;

    use super::super::{Ask, Post};
    use super::*;

    #[derive(Default)]
    struct Others {
        sent: RefCell<Vec<(String, String)>>,
    }

    impl Devices for Others {
        fn paired(&self) -> Vec<Device> {
            let device = |id: &str, name: &str, connected| Device {
                id: id.into(),
                name: name.into(),
                connected,
                battery: None,
            };
            vec![
                device("pc", "Desk", true),
                device("mac", "Laptop", false),
                device("mini", "Desk two", true),
            ]
        }

        fn send_text(&self, device: &str, text: &str) -> Result<(), String> {
            self.sent.borrow_mut().push((device.into(), text.into()));
            Ok(())
        }
    }

    /// A phone, and a computer called Desk that says what the test says.
    struct Try {
        hub: Arc<ChatHub>,
        chat: PhoneChat,
        others: Others,
        posted: Arc<Mutex<Vec<(u64, Ask)>>>,
    }

    impl Try {
        fn new() -> Self {
            let hub = Arc::new(ChatHub::default());
            let posted = Arc::new(Mutex::new(Vec::new()));
            let posts = posted.clone();
            hub.carry(move |p| {
                if let Post::Ask { chat, ask, .. } = p {
                    posts.lock().unwrap().push((chat, ask));
                }
            });
            hub.set_host("pc", Some("Desk"));
            Self {
                hub,
                chat: PhoneChat::default(),
                others: Others::default(),
                posted,
            }
        }

        fn act(&mut self, act: Value) {
            let act = act.to_string();
            self.chat.act(&act, &self.hub, &self.others, || {}).unwrap();
        }

        fn state(&mut self) -> Value {
            self.chat.state(&self.hub, &self.others)
        }

        /// The computer says this. Returns what the screen shows then.
        fn hear(&mut self, event: Event) -> Value {
            let chat = self.posted.lock().unwrap().last().unwrap().0;
            self.hub.said("pc", chat, Some(event));
            self.state()["talk"].take()
        }

        /// What the computer was sent since the last time.
        fn sent(&self) -> Vec<Ask> {
            let mut posted = self.posted.lock().unwrap();
            let last = posted.last().cloned();
            let all = posted.drain(..).map(|p| p.1).collect();
            // (`hear` needs the chat's number.)
            posted.extend(last.map(|(chat, _)| (chat, Ask::Open)));
            all
        }

        /// Open, awake, and picked how it writes.
        fn ready() -> Self {
            let mut t = Self::new();
            t.act(json!({"t": "open"}));
            t.hear(Event::Manner {
                manner: Manner::default(),
                chosen: true,
            });
            t.hear(Event::Ready);
            t.sent();
            t
        }
    }

    fn sends(ask: &Ask) -> Option<&Command> {
        match ask {
            Ask::Do(command) => Some(command),
            Ask::Open | Ask::Close => None,
        }
    }

    #[test]
    fn nothing_to_open_until_a_computer_lets_it() {
        let mut t = Try::new();
        assert_eq!(t.state(), json!({"host": "Desk", "talk": null}));
        t.hub.set_host("pc", None);
        assert_eq!(t.state(), json!({"host": null, "talk": null}));
        let open = t.chat.act(r#"{"t":"open"}"#, &t.hub, &t.others, || {});
        assert!(open.is_err());
        assert_eq!(t.state()["talk"], Value::Null);
    }

    #[test]
    fn talks_and_takes_back() {
        let mut t = Try::ready();
        t.act(json!({"t": "say", "text": "  buy milk "}));
        assert_eq!(t.state()["talk"]["mood"], "thinking");
        // One thing at a time.
        t.act(json!({"t": "say", "text": "and bread"}));
        let sent = t.sent();
        assert_eq!(
            sent.iter().filter_map(sends).collect::<Vec<_>>(),
            [&Command::Say("buy milk".into())]
        );
        t.hear(Event::Changed(
            0,
            Change {
                text: "Created HEMM-5 · Buy milk".into(),
                task: Some("HEMM-5".into()),
                can_undo: true,
            },
        ));
        t.hear(Event::Text("- **HEMM-5** is".into()));
        t.hear(Event::Text(" new".into()));
        let talk = t.hear(Event::Ready);
        assert_eq!(talk["said"][1]["what"], "Created HEMM-5");
        assert_eq!(talk["said"][1]["about"], "Buy milk");
        assert_eq!(
            talk["said"][2]["lines"],
            json!([{"mark": "•", "parts": [
                {"text": "HEMM-5", "task": true}, {"text": " is new", "task": false},
            ]}])
        );
        t.act(json!({"t": "undo", "change": 0}));
        let sent = t.sent();
        assert_eq!(
            sent.iter().filter_map(sends).collect::<Vec<_>>(),
            [&Command::Undo(0)]
        );
        let talk = t.hear(Event::Undone(0));
        assert_eq!(talk["said"][1]["undone"], true);
        assert_eq!(talk["said"][1]["can_undo"], false);
    }

    #[test]
    fn the_choices_go_when_something_is_said() {
        let mut t = Try::ready();
        t.hear(Event::Choices(vec![Choice {
            label: "HEMS-1 Fix it".into(),
            say: "HEMS-1".into(),
        }]));
        assert_eq!(t.state()["talk"]["choices"][0]["say"], "HEMS-1");
        t.act(json!({"t": "say", "text": "HEMS-1"}));
        assert_eq!(t.state()["talk"]["choices"], json!([]));
    }

    #[test]
    fn a_yes_only_counts_for_the_question_on_the_screen() {
        let mut t = Try::ready();
        let question = |title: &str| {
            Event::Ask(Question {
                title: title.into(),
                about: String::new(),
                yes: "Delete".into(),
                no: "Keep it".into(),
                danger: true,
            })
        };
        t.hear(question("Delete this task?"));
        t.act(json!({"t": "answer", "question": 0, "yes": false}));
        t.hear(question("Delete the other?"));
        // Pressed twice: that was for the first one.
        t.act(json!({"t": "answer", "question": 0, "yes": true}));
        assert_eq!(t.state()["talk"]["mood"], "asking");
        assert_eq!(t.state()["talk"]["said"][1]["answer"], Value::Null);
        let sent = t.sent();
        assert_eq!(
            sent.iter().filter_map(sends).collect::<Vec<_>>(),
            [&Command::Answer(false)]
        );
    }

    #[test]
    fn only_sends_text_and_never_without_a_yes() {
        let mut t = Try::ready();
        let want = |tool: &str, args: Value| Event::Use {
            tool: tool.into(),
            args,
        };
        let refused = |t: &Try| {
            let sent = t.sent();
            let [Command::Used(Err(why))] = sent.iter().filter_map(sends).collect::<Vec<_>>()[..]
            else {
                panic!("not refused: {sent:?}")
            };
            why.clone()
        };
        for (tool, args) in [
            (
                "devices_run_command",
                json!({"device": "pc", "command": "lock"}),
            ),
            (
                "devices_open_link",
                json!({"device": "pc", "url": "https://example.com"}),
            ),
            ("devices_unpair_device", json!({"device": "pc"})),
            ("devices_forget_lost_device", json!({"device": "pc"})),
            ("tasks_delete_task", json!({"id": "HEMM-1"})),
            // Nobody, two of them, one that isn't here, and nothing to read.
            ("devices_send_text", json!({"text": "hi"})),
            ("devices_send_text", json!({"device": "desk", "text": "hi"})),
            (
                "devices_send_text",
                json!({"device": "laptop", "text": "hi"}),
            ),
            ("devices_send_text", json!({"device": "pc", "text": " "})),
            (
                "devices_send_text",
                json!({"device": "pc", "text": "x".repeat(4_001)}),
            ),
        ] {
            let talk = t.hear(want(tool, args));
            assert_eq!(talk["said"], json!([]), "{tool}");
            refused(&t);
        }
        t.hear(want("devices_list_devices", json!({})));
        let sent = t.sent();
        assert!(
            matches!(sends(&sent[1]), Some(Command::Used(Ok(list))) if list.contains("Desk two")),
            "{sent:?}"
        );

        let hi = || {
            want(
                "devices_send_text",
                json!({"device": "Desk two", "text": "hi"}),
            )
        };
        let talk = t.hear(hi());
        assert_eq!(talk["said"][0]["title"], "Send this to Desk two?");
        assert_eq!(talk["said"][0]["about"], "hi");
        // Whatever the computer says meanwhile waits, so the yes is for this.
        let talk = t.hear(Event::Text("Say yes".into()));
        assert_eq!(talk["said"].as_array().unwrap().len(), 1);
        t.act(json!({"t": "answer", "question": 0, "yes": false}));
        assert_eq!(refused(&t), super::super::NO);
        assert!(t.others.sent.borrow().is_empty());

        let talk = t.hear(hi());
        let question = talk["said"].as_array().unwrap().len() - 1;
        t.act(json!({"t": "answer", "question": question, "yes": true}));
        assert_eq!(
            *t.others.sent.borrow(),
            [("mini".to_owned(), "hi".to_owned())]
        );
        let said = t.state()["talk"]["said"].take();
        assert_eq!(said[question + 1]["what"], "Sent text to Desk two");
        assert_eq!(said[question + 1]["can_undo"], false);
    }

    #[test]
    fn picks_how_it_writes() {
        let mut t = Try::new();
        t.act(json!({"t": "open"}));
        let talk = t.hear(Event::Manner {
            manner: Manner::default(),
            chosen: false,
        });
        assert_eq!(talk["picking"]["first"], true);
        let short = talk["picking"]["example"].clone();
        t.act(json!({"t": "pick", "gap": 0, "word": true}));
        t.act(json!({"t": "own", "text": "call me  captain"}));
        let picking = t.state()["talk"]["picking"].take();
        assert_eq!(picking["gaps"][0]["pick"], true);
        assert_ne!(picking["example"], short);
        t.sent();
        // Writing something instead of Save keeps what they saw.
        t.act(json!({"t": "say", "text": "hi"}));
        let manner = Manner {
            in_detail: true,
            own: "call me captain".into(),
            ..Manner::default()
        };
        let sent = t.sent();
        assert_eq!(
            sent.iter().filter_map(sends).collect::<Vec<_>>(),
            [&Command::Manner(manner), &Command::Say("hi".into())]
        );
        // The model was still on its way: that isn't the end of the answer.
        assert_eq!(t.hear(Event::Ready)["mood"], "thinking");
        assert_eq!(t.hear(Event::Ready)["mood"], "ready");
        t.act(json!({"t": "how_it_writes"}));
        assert_eq!(t.state()["talk"]["picking"]["first"], false);
        t.act(json!({"t": "how_it_writes"}));
        assert_eq!(t.state()["talk"]["picking"], Value::Null);
    }

    #[test]
    fn ends_with_the_connection_and_begins_again() {
        let mut t = Try::ready();
        t.hub.gone("pc");
        let state = t.state();
        assert_eq!(
            (&state["host"], &state["talk"]["mood"]),
            (&Value::Null, &json!("away"))
        );
        t.act(json!({"t": "say", "text": "hello?"}));
        assert_eq!(t.state()["talk"]["said"], json!([]));
        t.hub.set_host("pc", Some("Desk"));
        t.act(json!({"t": "open"}));
        assert_eq!(t.state()["talk"]["mood"], "waking");
        t.hear(Event::Failed("Ollama isn't there.".into()));
        t.hub.gone("pc");
        assert_eq!(t.state()["talk"]["mood"], "off");
        t.act(json!({"t": "close"}));
        assert_eq!(t.state()["talk"], Value::Null);
    }

    #[test]
    fn closing_tells_the_computer() {
        let mut t = Try::ready();
        t.act(json!({"t": "close"}));
        assert_eq!(t.sent().last(), Some(&Ask::Close));
    }
}
