//! Chatting with hubba's assistant, also when it runs on another paired device (T-32).
//!
//! The model runs on one computer. The app there takes chats ([`ChatHub::host`]); a chat
//! on another device ([`RemoteChat`]) sends it the same [`Command`]s and gets the same
//! [`Event`]s as one on that computer. The devices plugin carries them over its encrypted
//! link ([`ChatHub::carry`]) and lets only devices through that the person allowed.

pub mod phone;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest text a person can send in one go, in characters.
pub const LONGEST: usize = 4_000;

/// Longest wish in the person's own words, in characters.
pub const LONGEST_WISH: usize = 80;

/// How the person wants the assistant to write: a sentence whose gaps they fill in (T-32).
/// It is kept on the computer with the model, so it is the same from every device.
///
/// Only the person changes it: in the window, or with a yes in the chat. No tool does.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Manner {
    pub in_detail: bool,
    /// Plain sentences, not bullet points.
    pub sentences: bool,
    /// All its questions at once, not one at a time.
    pub all_questions: bool,
    pub cheerful: bool,
    pub emojis: bool,
    /// One thing more, in their own words.
    pub own: String,
}

/// A gap in the sentence, and the words before it.
pub struct Gap {
    pub before: &'static str,
    pub name: &'static str,
    /// The words for `false` and for `true`.
    pub words: [&'static str; 2],
}

/// The sentence, in the order of [`Manner::picks`]. It ends with a full stop.
pub const GAPS: [Gap; 5] = [
    Gap {
        before: "My assistant answers ",
        name: "Length",
        words: ["short", "in detail"],
    },
    Gap {
        before: ", in ",
        name: "Shape",
        words: ["bullet points", "plain sentences"],
    },
    Gap {
        before: ", asks ",
        name: "Questions",
        words: ["one question at a time", "all its questions at once"],
    },
    Gap {
        before: ", sounds ",
        name: "Tone",
        words: ["calm and factual", "cheerful"],
    },
    Gap {
        before: " and writes ",
        name: "Emojis",
        words: ["without emojis", "with emojis"],
    },
];

impl Manner {
    pub fn picks(&self) -> [bool; 5] {
        [
            self.in_detail,
            self.sentences,
            self.all_questions,
            self.cheerful,
            self.emojis,
        ]
    }

    pub fn pick(&mut self, gap: usize, word: bool) {
        let gaps = [
            &mut self.in_detail,
            &mut self.sentences,
            &mut self.all_questions,
            &mut self.cheerful,
            &mut self.emojis,
        ];
        if let Some(gap) = gaps.into_iter().nth(gap) {
            *gap = word;
        }
    }

    /// With their own words on one line and not too long, wherever they came from.
    #[must_use]
    pub fn tidy(mut self) -> Self {
        let line = self.own.split_whitespace().collect::<Vec<_>>().join(" ");
        self.own = line.chars().take(LONGEST_WISH).collect();
        self
    }

    /// The same small answer, written like this.
    pub fn example(&self) -> String {
        let [tap, dentist] = if self.in_detail {
            [
                "Fix the tap: you have started on it",
                "Book the dentist: it takes five minutes",
            ]
        } else {
            ["Fix the tap", "Book the dentist"]
        };
        let [wrench, day, ask] = if self.emojis {
            ["🔧 ", "📅 ", "💬 "]
        } else {
            [""; 3]
        };
        let cheer = if self.cheerful {
            "Good question!\n"
        } else {
            ""
        };
        let tasks = match (self.sentences, self.in_detail) {
            (false, _) => format!("• {wrench}{tap}\n• {day}{dentist}"),
            (true, false) => format!("{wrench}Fix the tap first, then book the dentist."),
            (true, true) => format!(
                "{wrench}Fix the tap first, since you have started on it. Then book the dentist, which \
                 takes five minutes."
            ),
        };
        let more = if self.all_questions {
            " Are you at home today? Do you have the parts for the tap?"
        } else {
            ""
        };
        format!("{cheer}{tasks}\n{ask}How much time do you have?{more}")
    }
}

/// An answer the person can click instead of writing it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// What is sent as the person's words.
    pub say: String,
}

/// What the assistant is told when the person says no.
pub const NO: &str =
    "the person said no. Don't do it, and don't try another way. Say that it wasn't done.";

/// What the chat asks for.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Start the model although the graphics card is busy.
    StartAnyway,
    /// The person wrote something.
    Say(String),
    /// Yes or no to an [`Event::Ask`].
    Answer(bool),
    /// Take back the change with this number.
    Undo(usize),
    /// What came of an [`Event::Use`], or why it wasn't done.
    Used(Result<String, String>),
    /// The person wants it to write like this from now on.
    Manner(Manner),
}

/// What the chat shows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// The model is on its way to the graphics card.
    Waking,
    /// Starting it now could slow down a game: there is this much room, and it needs that
    /// much (MiB). Waits for [`Command::StartAnyway`].
    Busy { free: u64, needed: u64 },
    /// The person can write (also after each answer and each undo).
    Ready,
    /// The next piece of the answer.
    Text(String),
    /// Answers to its question that can be clicked. They end with the next thing said.
    Choices(Vec<Choice>),
    /// How it writes now. `chosen`: the person has picked it. The first thing in a chat, and
    /// again when it changed there.
    Manner { manner: Manner, chosen: bool },
    /// The assistant changed something. The number is for [`Command::Undo`].
    Changed(usize, Change),
    /// The change with this number is taken back.
    Undone(usize),
    /// Waits for [`Command::Answer`].
    Ask(Question),
    /// Only in a chat on another device: that device is to use this tool itself, with its
    /// own permissions, and ask its person first. Waits for [`Command::Used`].
    Use { tool: String, args: Value },
    /// Something didn't work. The text is for the person.
    Failed(String),
}

/// Something the assistant changed, for its card in the chat.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// "Created HEMM-5 · Buy milk"
    pub text: String,
    /// The task it is about, so the board can show where it is.
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub can_undo: bool,
}

/// A question only the person can answer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    /// What it is about, exactly: the whole text, link or command.
    pub about: String,
    pub yes: String,
    pub no: String,
    /// Yes takes something away.
    #[serde(default)]
    pub danger: bool,
}

/// What a chat on another device sends to the computer with the model.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Open,
    Do(Command),
    Close,
}

/// For the devices plugin to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Post {
    /// Whether this computer takes chats has changed: tell the others.
    Hosting,
    /// To a computer with the model.
    Ask { device: String, chat: u64, ask: Ask },
    /// To the device a chat is on. `None`: the assistant stopped, nothing more comes.
    Say {
        device: String,
        chat: u64,
        event: Option<Event>,
    },
}

/// Another computer whose assistant this device may use now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub id: String,
    pub name: String,
}

type Carrier = Arc<dyn Fn(Post) + Send + Sync>;
type Taker = Arc<dyn Fn(&str, u64, Ask) + Send + Sync>;
type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    carrier: Option<Carrier>,
    taker: Option<Taker>,
    hosts: Vec<Host>,
    /// The chats open on this device with another computer's assistant.
    open: HashMap<(String, u64), (Sender<Event>, Wake)>,
}

/// Between the app and the devices plugin. One per process, see
/// [`crate::PluginContext::chats`].
#[derive(Default)]
pub struct ChatHub {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for ChatHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatHub").finish_non_exhaustive()
    }
}

// No function is called while the lock is held: they may call back.
impl ChatHub {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn post(&self, post: Post) {
        let carrier = self.lock().carrier.clone();
        if let Some(carry) = carrier {
            carry(post);
        }
    }

    /// For the app: take chats from other devices with `take` (device, chat, what it asks).
    /// It must be quick. `None`: this computer has no assistant for others.
    pub fn host(&self, take: Option<Taker>) {
        self.lock().taker = take;
        self.post(Post::Hosting);
    }

    /// Does this computer take chats?
    pub fn hosting(&self) -> bool {
        self.lock().taker.is_some()
    }

    /// For the app: answer a chat on another device. `None`: the assistant stopped.
    pub fn say(&self, device: &str, chat: u64, event: Option<Event>) {
        self.post(Post::Say {
            device: device.to_owned(),
            chat,
            event,
        });
    }

    /// The computers whose assistant can be used from here now.
    pub fn hosts(&self) -> Vec<Host> {
        self.lock().hosts.clone()
    }

    /// For the devices plugin: how to reach the other devices. Keep it quick.
    pub fn carry(&self, carry: impl Fn(Post) + Send + Sync + 'static) {
        self.lock().carrier = Some(Arc::new(carry));
    }

    /// For the devices plugin: `device` lets this one use its assistant, or not (anymore).
    pub fn set_host(&self, device: &str, name: Option<&str>) {
        let mut inner = self.lock();
        inner.hosts.retain(|h| h.id != device);
        if let Some(name) = name {
            inner.hosts.push(Host {
                id: device.to_owned(),
                name: name.to_owned(),
            });
        }
    }

    /// For the devices plugin: a device it may let in asks for something here.
    pub fn asked(&self, device: &str, chat: u64, ask: Ask) {
        let taker = self.lock().taker.clone();
        if let Some(take) = taker {
            take(device, chat, ask);
        }
    }

    /// For the devices plugin: a computer answered a chat that is open here.
    pub fn said(&self, device: &str, chat: u64, event: Option<Event>) {
        let key = (device.to_owned(), chat);
        let open = match &event {
            Some(_) => self.lock().open.get(&key).cloned(),
            None => self.lock().open.remove(&key),
        };
        let Some((tell, wake)) = open else { return };
        if let Some(event) = event {
            let _ = tell.send(event);
        }
        drop(tell); // before the chat looks: without an event this was the last one
        wake();
    }

    /// For the devices plugin: the connection to a device ended, so every chat with it
    /// did too, in both directions.
    pub fn gone(&self, device: &str) {
        let mut wakes = Vec::new();
        let taker = {
            let mut inner = self.lock();
            inner.hosts.retain(|h| h.id != device);
            inner.open.retain(|(d, _), (_, wake)| {
                let stays = d != device;
                if !stays {
                    wakes.push(wake.clone());
                }
                stays
            });
            inner.taker.clone()
        };
        for wake in wakes {
            wake();
        }
        if let Some(take) = taker {
            take(device, ALL, Ask::Close);
        }
    }
}

/// In place of a chat's number: every chat of that device.
pub const ALL: u64 = 0;

/// A chat on this device with the assistant of another computer. Dropping it closes it.
/// When the connection is lost, `events` ends.
pub struct RemoteChat {
    hub: Arc<ChatHub>,
    device: String,
    chat: u64,
    pub events: Receiver<Event>,
}

impl RemoteChat {
    /// `wake` is called after every event.
    pub fn open(hub: &Arc<ChatHub>, device: &str, wake: impl Fn() + Send + Sync + 'static) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(ALL + 1);
        let chat = NEXT.fetch_add(1, Ordering::Relaxed);
        let (tell, events) = mpsc::channel();
        let key = (device.to_owned(), chat);
        {
            let mut inner = hub.lock();
            // Else it was lost just now, and nothing would ever end `events`.
            if inner.hosts.iter().any(|h| h.id == device) {
                inner.open.insert(key, (tell, Arc::new(wake)));
            }
        }
        let this = Self {
            hub: hub.clone(),
            device: device.to_owned(),
            chat,
            events,
        };
        this.ask(Ask::Open);
        this
    }

    pub fn send(&self, command: Command) {
        self.ask(Ask::Do(command));
    }

    fn ask(&self, ask: Ask) {
        self.hub.post(Post::Ask {
            device: self.device.clone(),
            chat: self.chat,
            ask,
        });
    }
}

impl Drop for RemoteChat {
    fn drop(&mut self) {
        let key = (self.device.clone(), self.chat);
        self.hub.lock().open.remove(&key);
        self.ask(Ask::Close);
    }
}

/// The dot or number a line in a list starts with, and the rest of the line.
pub fn list_mark(line: &str) -> (Option<&str>, &str) {
    let line = line.trim();
    if let Some(rest) = ["- ", "* ", "• "].iter().find_map(|m| line.strip_prefix(m)) {
        return (Some("•"), rest.trim_start());
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    match line[digits..].strip_prefix(". ") {
        Some(rest) if (1..=2).contains(&digits) => (Some(&line[..=digits]), rest.trim_start()),
        _ => (None, line),
    }
}

/// Split a line at the task keys in it ("HEMS-5"). `true` for a key.
pub fn parts(line: &str) -> Vec<(&str, bool)> {
    let mut parts = Vec::new();
    let mut plain = 0;
    let mut at = 0;
    let inside = |c: char| c.is_alphanumeric() || c == '-';
    while let Some(start) = line[at..].find(inside).map(|n| at + n) {
        let end = line[start..]
            .find(|c| !inside(c))
            .map_or(line.len(), |n| start + n);
        if is_key(&line[start..end]) {
            if plain < start {
                parts.push((&line[plain..start], false));
            }
            parts.push((&line[start..end], true));
            plain = end;
        }
        at = end;
    }
    if plain < line.len() {
        parts.push((&line[plain..], false));
    }
    parts
}

fn is_key(word: &str) -> bool {
    let Some((prefix, number)) = word.split_once('-') else {
        return false;
    };
    (1..=8).contains(&prefix.len())
        && prefix.starts_with(|c: char| c.is_ascii_uppercase())
        && (prefix.chars()).all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_lists() {
        assert_eq!(list_mark("- Paint"), (Some("•"), "Paint"));
        assert_eq!(list_mark("  2. Paint"), (Some("2."), "Paint"));
        assert_eq!(list_mark("2028. A year"), (None, "2028. A year"));
        assert_eq!(list_mark("-5 degrees"), (None, "-5 degrees"));
    }

    #[test]
    fn finds_task_keys() {
        assert_eq!(
            parts("Se HEMS-5, sen T-1."),
            [
                ("Se ", false),
                ("HEMS-5", true),
                (", sen ", false),
                ("T-1", true),
                (".", false)
            ]
        );
        assert_eq!(parts("e-post åäö 3-4"), [("e-post åäö 3-4", false)]);
        assert_eq!(parts(""), []);
    }

    #[test]
    fn every_pick_changes_the_example() {
        let mut seen = vec![Manner::default().example()];
        for (gap, about) in GAPS.iter().enumerate() {
            let mut manner = Manner::default();
            manner.pick(gap, true);
            let text = manner.example();
            assert!(!seen.contains(&text), "{}", about.name);
            seen.push(text);
        }
    }

    #[test]
    fn a_chat_with_a_computer_that_is_gone_ends() {
        let hub = Arc::new(ChatHub::default());
        let posted = Arc::new(Mutex::new(Vec::new()));
        let posts = posted.clone();
        hub.carry(move |p| posts.lock().unwrap().push(p));

        let nobody = RemoteChat::open(&hub, "pc", || {});
        assert_eq!(
            nobody.events.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        );

        hub.set_host("pc", Some("PC"));
        let chat = RemoteChat::open(&hub, "pc", || {});
        hub.said("pc", chat.chat, Some(Event::Ready));
        hub.said("other", chat.chat, Some(Event::Waking));
        assert_eq!(chat.events.try_recv(), Ok(Event::Ready));
        assert_eq!(chat.events.try_recv(), Err(mpsc::TryRecvError::Empty));
        hub.gone("pc");
        assert_eq!(
            chat.events.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        );
        assert!(hub.hosts().is_empty());
        let number = chat.chat;
        drop(chat);
        let close = Post::Ask {
            device: "pc".into(),
            chat: number,
            ask: Ask::Close,
        };
        assert_eq!(posted.lock().unwrap().last(), Some(&close));
    }
}
