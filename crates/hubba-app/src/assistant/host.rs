//! Chats from the person's other devices, which use the model on this computer. The devices
//! plugin carries them and lets only devices through that may use the assistant here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hubba_core::chat::{Ask, ChatHub, Command, ALL, LONGEST};

use super::{Assistant, Event};

/// How a chat is started: where its events go. Tests pretend.
type Start = Box<dyn Fn(Box<dyn Fn(Event) + Send>) -> Assistant + Send + Sync>;

/// The way to a chat on another device. The assistant drops it when it stops.
struct Line {
    hub: Arc<ChatHub>,
    device: String,
    chat: u64,
}

impl Line {
    fn say(&self, event: Option<Event>) {
        self.hub.say(&self.device, self.chat, event);
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.say(None);
    }
}

/// The chats open now: one per device, the newest.
pub struct Host {
    hub: Arc<ChatHub>,
    start: Start,
    chats: Mutex<HashMap<String, (u64, Assistant)>>,
}

impl Host {
    pub fn new(hub: Arc<ChatHub>, data_dir: PathBuf) -> Arc<Self> {
        Self::with(
            hub,
            Box::new(move |tell| Assistant::open_to(&data_dir, tell)),
        )
    }

    pub(super) fn with(hub: Arc<ChatHub>, start: Start) -> Arc<Self> {
        Arc::new(Self {
            hub,
            start,
            chats: Mutex::default(),
        })
    }

    /// Take chats, or stop taking them (which closes the open ones).
    pub fn set(self: &Arc<Self>, on: bool) {
        if self.hub.hosting() == on {
            return;
        }
        if on {
            let this = self.clone();
            (self.hub).host(Some(Arc::new(move |device, chat, ask| {
                this.asked(device, chat, ask);
            })));
        } else {
            self.hub.host(None);
            self.lock().clear();
        }
    }

    /// hubba quits: wait a moment for the graphics card to be freed.
    pub fn quit(&self) {
        self.hub.host(None);
        let chats = std::mem::take(&mut *self.lock());
        for (_, chat) in chats.into_values() {
            chat.close(Duration::from_secs(2));
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, (u64, Assistant)>> {
        self.chats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn asked(&self, device: &str, chat: u64, ask: Ask) {
        let mut chats = self.lock();
        match ask {
            Ask::Open => {
                let to = Line {
                    hub: self.hub.clone(),
                    device: device.to_owned(),
                    chat,
                };
                let assistant = (self.start)(Box::new(move |event| to.say(Some(event))));
                chats.insert(device.to_owned(), (chat, assistant));
            }
            Ask::Do(command) => {
                if let Some((_, assistant)) = chats.get(device).filter(|(n, _)| *n == chat) {
                    assistant.send(match command {
                        Command::Say(text) => Command::Say(text.chars().take(LONGEST).collect()),
                        other => other,
                    });
                }
            }
            Ask::Close => {
                if chats
                    .get(device)
                    .is_some_and(|(n, _)| chat == ALL || *n == chat)
                {
                    chats.remove(device);
                }
            }
        }
    }
}
