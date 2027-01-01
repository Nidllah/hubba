//! hubba's own assistant: a small model on this computer that uses hubba's tools (T-32).
//!
//! [`Assistant::open`] starts it when a chat is opened, and dropping it (the chat was closed)
//! takes the model off the graphics card again, so nothing is left running next to a game.
//! All work is done on one thread of its own that only exists meanwhile. The chat sends it
//! [`Command`]s and shows the [`Event`]s that come back.
//!
//! - `ollama.rs`: the connection to Ollama, which runs the model, and how it is started
//! - `who.rs`: which Ollama answers, when there are two
//! - `prompt.rs`, `RULES.md`: what the model is told
//! - `short.rs`, `STYLE.md`: makes a long answer short
//! - `one_question.rs`: keeps it from asking several things at once
//! - `manner.rs`: how the person wants it to write, and how an answer gets like that
//! - `wish.rs`: a wish about that, said in the chat
//! - `choices.rs`: answers to click
//! - `tools.rs`: what it may do, what the person is asked first, how a change is undone
//! - `bubble.rs`: the button and the chat in the window
//! - `sentence.rs`: where the person picks how it writes
//! - `setup.rs`: what is missing on this computer, for Settings
//! - `host.rs`: chats from the person's other devices
//! - `terminal.rs`: `hubba chat`

pub mod bubble;
mod choices;
mod errand;
pub mod host;
mod manner;
mod ollama;
mod one_question;
mod prompt;
pub mod sentence;
pub mod setup;
mod short;
pub mod terminal;
#[cfg(test)]
mod tests;
mod tools;
mod who;
mod wish;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use hubba_core::PluginContext;
use serde_json::{json, Value};

use crate::mcp::Server;
pub use hubba_core::chat::{Change, Command, Event, Manner, Question, NO};
use hubba_core::storage::JsonStore;
use ollama::{Ollama, Trouble, Way};
use one_question::one_question;

/// The model, as Ollama calls it. Best of three in the test on everyday requests, in Swedish
/// and English (T-32): 214 of 224 right, and it fits beside a normal desktop on 12 GB.
const MODEL: &str = "qwen3.5:9b";

/// How many times the model may use tools for one request.
const ROUNDS: usize = 12;

/// How many things a chat can have waiting. Ours sends one at a time.
const WAITING: usize = 8;

/// A chat on another device ends after this long without a word: forgotten there, it would
/// keep the graphics card here.
const IDLE: Duration = Duration::from_mins(10);

/// How long Ollama gets to answer once it was started, each way. Right after the computer
/// was turned on, its app can need more than the five seconds its own command waits.
const STARTS_IN: Duration = Duration::from_secs(15);

/// What the assistant asks of the computer (tests pretend).
struct Computer {
    /// Free graphics memory in MiB, if that can be told.
    free: Box<dyn Fn() -> Option<u64> + Send>,
    start_ollama: Box<dyn Fn(Way) -> Result<(), Trouble> + Send>,
    /// See [`STARTS_IN`].
    starts_in: Duration,
    /// How many chats use the model now: the last one takes it off the graphics card.
    chats: Arc<AtomicUsize>,
    /// See [`IDLE`].
    idle: Duration,
}

impl Computer {
    fn this() -> Self {
        static CHATS: LazyLock<Arc<AtomicUsize>> = LazyLock::new(Arc::default);
        Self {
            free: Box::new(ollama::free_graphics_memory),
            start_ollama: Box::new(ollama::start),
            starts_in: STARTS_IN,
            chats: CHATS.clone(),
            idle: IDLE,
        }
    }
}

/// An open chat. Dropping it closes the chat and frees the graphics card.
pub struct Assistant {
    /// `None` once the chat is closing.
    commands: Option<SyncSender<Command>>,
    pub events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    /// Closed by the thread when the model is off the graphics card.
    gone: Receiver<()>,
}

impl Assistant {
    /// Start the model for the boards in `data_dir`. `wake` is called after every event.
    pub fn open(data_dir: &Path, wake: impl Fn() + Send + 'static) -> Self {
        Self::open_with(data_dir, ollama::ADDRESS, Computer::this(), wake)
    }

    /// The same for a chat on another device: every event goes to `tell` instead.
    fn open_to(data_dir: &Path, tell: Box<dyn Fn(Event) + Send>) -> Self {
        Self::start(data_dir, ollama::ADDRESS, Computer::this(), tell, None)
    }

    fn open_with(
        data_dir: &Path,
        address: &str,
        computer: Computer,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (out, events) = mpsc::channel();
        let tell = move |event| {
            let _ = out.send(event);
            wake();
        };
        Self::start(data_dir, address, computer, Box::new(tell), Some(events))
    }

    fn start(
        data_dir: &Path,
        address: &str,
        computer: Computer,
        tell: Box<dyn Fn(Event) + Send>,
        events: Option<Receiver<Event>>,
    ) -> Self {
        let (commands, inbox) = mpsc::sync_channel(WAITING);
        let (alive, gone) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let data_dir = data_dir.to_owned();
        let model = Ollama::new(address, MODEL);
        let stopped = stop.clone();
        let idle = events.is_none().then_some(computer.idle);
        let started = std::thread::Builder::new()
            .name("assistant".into())
            .spawn(move || {
                let _alive = alive;
                Worker::new(data_dir, model, inbox, stopped, tell, idle).run(&computer);
            });
        if let Err(e) = started {
            eprintln!("hubba: the assistant didn't start: {e}");
        }
        Self {
            commands: Some(commands),
            events: events.unwrap_or_else(|| mpsc::channel().1),
            stop,
            gone,
        }
    }

    pub fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            // Full: more than any chat of ours sends at once.
            let _ = commands.try_send(command);
        }
    }

    /// Close the chat and wait until the graphics card is free (when hubba quits: the
    /// thread would end with it before it could say so to Ollama).
    pub fn close(mut self, longest: Duration) -> bool {
        self.hang_up();
        self.gone.recv_timeout(longest) == Err(RecvTimeoutError::Disconnected)
    }

    fn hang_up(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.commands = None;
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.hang_up();
    }
}

/// The chat was closed.
struct Closed;

/// What an answer is about, for how it is shown.
struct About<'a> {
    /// The key and title of every task.
    tasks: &'a [(String, String)],
    boards: &'a [String],
    manner: &'a Manner,
    /// It may tell what stands in the tasks, where every question counts.
    read: bool,
    /// Something was changed for this answer.
    did: bool,
}

/// The thread behind an open chat.
struct Worker {
    data_dir: PathBuf,
    model: Ollama,
    inbox: Receiver<Command>,
    stop: Arc<AtomicBool>,
    tell: Box<dyn Fn(Event)>,
    /// What was said, without the rules (they are written again when the boards changed).
    said: Vec<Value>,
    changes: Vec<Option<tools::Change>>,
    /// How the person wants it to write.
    saved: RefCell<JsonStore<manner::Saved>>,
    /// The same, but only in this chat.
    only_here: RefCell<Option<Manner>>,
    /// Only when the chat is on another device, which may do less than this computer: it
    /// ends after this long without a word.
    idle: Option<Duration>,
}

impl Worker {
    fn new(
        data_dir: PathBuf,
        model: Ollama,
        inbox: Receiver<Command>,
        stop: Arc<AtomicBool>,
        tell: Box<dyn Fn(Event)>,
        idle: Option<Duration>,
    ) -> Self {
        Self {
            saved: RefCell::new(manner::open(&data_dir)),
            only_here: RefCell::default(),
            data_dir,
            model,
            inbox,
            stop,
            tell,
            said: Vec::new(),
            changes: Vec::new(),
            idle,
        }
    }

    fn tell(&self, event: Event) {
        (self.tell)(event);
    }

    /// Say why it can't go on, also to somebody who isn't at this computer.
    fn failed(&self, trouble: &Trouble) {
        let mut why = trouble.to_string();
        let about_it = !matches!(trouble, Trouble::Stopped | Trouble::Other(_));
        if self.idle.is_some() && about_it {
            why.insert_str(0, "On the computer the assistant runs on: ");
        }
        self.tell(Event::Failed(why));
    }

    fn run(mut self, computer: &Computer) {
        let chosen = self.saved.borrow().get().manner.is_some();
        self.tell(Event::Manner {
            manner: self.manner(),
            chosen,
        });
        self.serve(computer);
        // Picked just before the chat was closed.
        while let Ok(command) = self.inbox.try_recv() {
            if let Command::Manner(manner) = command {
                self.remember(manner);
            }
        }
    }

    fn serve(&mut self, computer: &Computer) {
        // What the person writes while the model starts is answered after it.
        let mut early = Vec::new();
        if self.make_room(computer, &mut early).is_err() {
            return; // nothing was started
        }
        self.tell(Event::Waking);
        computer.chats.fetch_add(1, Ordering::AcqRel);
        self.chat(early);
        if computer.chats.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.unload();
        }
    }

    fn chat(&mut self, early: Vec<Command>) {
        // The same tools as `hubba mcp`, on the same files: the window shows a change at once.
        let mut server = Server::new(&PluginContext::new(&self.data_dir));
        let room = prompt::room_for(&prompt::write(&mut server));
        let loaded = self.model.load(room);
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        match loaded {
            Ok(()) => self.tell(Event::Ready),
            Err(e) => {
                self.failed(&e);
                return;
            }
        }
        for command in early {
            if self.obey(&mut server, room, command).is_err() {
                return;
            }
        }
        while let Some(command) = self.next() {
            if self.obey(&mut server, room, command).is_err() {
                return;
            }
        }
    }

    /// What the person does next. `None`: the chat is over.
    fn next(&self) -> Option<Command> {
        loop {
            let next = match self.idle {
                None => self.inbox.recv().ok(),
                Some(idle) => {
                    let next = self.inbox.recv_timeout(idle);
                    if next == Err(RecvTimeoutError::Timeout) {
                        self.tell(Event::Failed(FORGOTTEN.into()));
                    }
                    next.ok()
                }
            };
            match next {
                // At any time, also while something is asked.
                Some(Command::Manner(manner)) => self.remember(manner),
                next => return next,
            }
        }
    }

    /// How the person wants it to write now.
    fn manner(&self) -> Manner {
        let here = self.only_here.borrow().clone();
        here.unwrap_or_else(|| {
            let mut saved = self.saved.borrow_mut();
            saved.reload_if_changed();
            saved.get().manner.clone().unwrap_or_default().tidy()
        })
    }

    /// The person picked this, or said yes to it.
    fn remember(&self, manner: Manner) {
        *self.only_here.borrow_mut() = None;
        (self.saved.borrow_mut()).update(|saved| saved.manner = Some(manner.tidy()));
    }

    /// Does the person say how it should write? Then ask whether to remember that. Returns
    /// whether that was all they said. Only their message is looked at: see `wish.rs`.
    fn wished(&mut self, text: &str, room: u32) -> Result<bool, Trouble> {
        if !wish::may_be(text) {
            return Ok(false);
        }
        let (form, messages) = wish::form(text);
        let form = match self.model.fill_in(&form, &messages, room, &self.stop) {
            Ok(form) => form,
            Err(Trouble::Stopped) => return Err(Trouble::Stopped),
            Err(_) => return Ok(false), // answered like anything else
        };
        let now = self.manner();
        let Some((new, all)) = wish::read(&form, &now) else {
            return Ok(false);
        };
        let yes = self.ask(Question {
            title: "Remember this?".into(),
            about: wish::difference(&now, &new),
            yes: "Remember it".into(),
            no: "Only in this chat".into(),
            danger: false,
        })?;
        if yes {
            self.remember(new.clone());
        } else {
            *self.only_here.borrow_mut() = Some(new.clone());
        }
        self.tell(Event::Manner {
            manner: new,
            chosen: true,
        });
        // Not put in what was said: after an "OK" that did nothing, it answers the next
        // request with one too.
        Ok(all)
    }

    fn unload(&self) {
        if let Err(e) = self.model.unload() {
            eprintln!("hubba: the assistant's model may still be loaded: {e}");
        }
    }

    /// Ask before the model takes the graphics memory something else is using.
    fn make_room(&self, computer: &Computer, early: &mut Vec<Command>) -> Result<(), Closed> {
        if computer.chats.load(Ordering::Acquire) > 0 {
            return Ok(()); // it is on the graphics card already
        }
        let mut needed = self.model.room_needed();
        if needed == Err(Trouble::NoOllama) {
            self.tell(Event::Waking);
            needed = self.start_ollama(computer);
        }
        let needed = match needed {
            Ok(n) => n,
            Err(Trouble::Stopped) => return Err(Closed),
            Err(e) => {
                self.failed(&e);
                return Err(Closed);
            }
        };
        // Right after a chat was closed its memory is still being freed.
        let mut looks = 0;
        let free = loop {
            let Some(free) = (computer.free)().filter(|free| *free < needed) else {
                return Ok(());
            };
            looks += 1;
            if looks == 8 {
                break free;
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        self.tell(Event::Busy { free, needed });
        loop {
            match self.next() {
                Some(Command::StartAnyway) => return Ok(()),
                Some(other) if early.len() < WAITING => early.push(other),
                Some(_) => {}
                None => return Err(Closed),
            }
        }
    }

    /// Start Ollama and wait until it answers. Returns what [`Ollama::room_needed`] does.
    fn start_ollama(&self, computer: &Computer) -> Result<u64, Trouble> {
        for way in [Way::App, Way::Server] {
            (computer.start_ollama)(way)?;
            let started = Instant::now();
            loop {
                if self.stop.load(Ordering::Relaxed) {
                    return Err(Trouble::Stopped);
                }
                let needed = self.model.room_needed();
                if needed != Err(Trouble::NoOllama) {
                    return needed;
                }
                if started.elapsed() >= computer.starts_in {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        Err(Trouble::NoOllama)
    }

    fn obey(&mut self, server: &mut Server, room: u32, command: Command) -> Result<(), Closed> {
        match command {
            Command::Say(text) => {
                match self.answer(server, room, text) {
                    Ok(()) => {}
                    Err(Trouble::Stopped) => return Err(Closed),
                    Err(e) => self.failed(&e),
                }
                self.tell(Event::Ready);
            }
            Command::Undo(number) => {
                self.undo(server, number);
                self.tell(Event::Ready);
            }
            // Too late, or pressed twice.
            Command::StartAnyway | Command::Answer(_) | Command::Used(_) | Command::Manner(_) => {} // see `next`
        }
        Ok(())
    }

    fn undo(&mut self, server: &mut Server, number: usize) {
        let Some(change) = self.changes.get_mut(number).and_then(Option::take) else {
            return;
        };
        match change.undo(server) {
            Ok(()) => {
                // Or the model believes that it is still so.
                let text = format!("(The person took this back: {})", change.text);
                self.said.push(json!({"role": "user", "content": text}));
                self.tell(Event::Undone(number));
            }
            Err(e) => {
                self.changes[number] = Some(change);
                self.tell(Event::Failed(format!("Couldn't take it back. {e}")));
            }
        }
    }

    /// Answer the person, using tools on the way.
    fn answer(&mut self, server: &mut Server, room: u32, text: String) -> Result<(), Trouble> {
        if self.wished(&text, room)? {
            return Ok(());
        }
        let manner = self.manner();
        self.said.push(json!({"role": "user", "content": text}));
        let rules = prompt::write(server);
        let tasks = prompt::tasks_in(&rules);
        let boards = prompt::boards_in(&rules);
        let rules = json!({"role": "system", "content": rules});
        let mut tools = tools::list(server);
        if self.idle.is_some() {
            tools.retain(|t| {
                t["function"]["name"]
                    .as_str()
                    .is_some_and(tools::is_for_others)
            });
        }
        let taken =
            rules.to_string().len() + tools.iter().map(|t| t.to_string().len()).sum::<usize>();
        let mut done = 0;
        let mut many_allowed = false;
        let (mut used_tools, mut read) = (false, false);
        let mut reminders = [NOTHING_DONE, ONLY_THE_CALL].into_iter();
        for _ in 0..ROUNDS {
            forget_oldest(&mut self.said, room, taken);
            let messages: Vec<Value> = std::iter::once(&rules).chain(&self.said).cloned().collect();
            let ask = || (self.model).chat(&messages, &tools, room, &self.stop, |_| {});
            let answer = match ask() {
                // It writes a tool call that can't be read now and then. The next one is fine.
                Err(Trouble::Other(_)) => ask()?,
                answer => answer?,
            };
            let calls: Vec<Value> = (answer.calls.iter())
                .map(|(name, args)| json!({"function": {"name": name, "arguments": args}}))
                .collect();
            let mut message = json!({"role": "assistant", "content": answer.text});
            if calls.is_empty() {
                let empty = !used_tools && only_promises(&answer.text);
                if let Some(reminder) = reminders.next().filter(|_| empty) {
                    let reminder = reminder.replace("{text}", answer.text.trim());
                    self.said.push(json!({"role": "user", "content": reminder}));
                    continue;
                }
                let about = About {
                    tasks: &tasks,
                    boards: &boards,
                    manner: &manner,
                    read,
                    did: done > 0,
                };
                let mut draft = answer.text;
                if manner.in_detail && done == 0 && !empty && !asks_first(&draft) {
                    let again = [
                        message.clone(),
                        json!({"role": "user", "content": more(&manner)}),
                    ];
                    let messages: Vec<Value> = messages.into_iter().chain(again).collect();
                    let longer = self.write_again(&messages, room)?;
                    if let Some(longer) = longer.filter(|l| !l.is_empty()) {
                        draft = with_question(longer, &draft);
                    }
                }
                let shown = self.show(&draft, room, &about)?;
                message["content"] = shown.clone().into();
                self.said.push(message);
                if empty {
                    self.tell(Event::Failed(NOTHING_CHANGED.into()));
                } else {
                    self.offer(&text, &shown, room, &about)?;
                }
                return Ok(());
            }
            // What it says before it has done anything isn't shown: the change itself is.
            used_tools = true;
            message["tool_calls"] = calls.into();
            self.said.push(message);

            let coming = answer.calls.iter().filter(|c| tools::changes(&c.0)).count();
            let mut refused = false;
            if done + coming > tools::MANY && !many_allowed {
                many_allowed = self.ask(tools::too_many(coming, done))?;
                refused = !many_allowed;
            }
            for (name, args) in answer.calls {
                read |= tools::reads_text(&name);
                let result = if refused && tools::changes(&name) {
                    Err(NO.to_owned())
                } else {
                    self.call(server, &name, args, &mut done)?
                };
                let content = result.unwrap_or_else(|e| format!("ERROR: {e}"));
                self.said
                    .push(json!({"role": "tool", "tool_name": name, "content": content}));
            }
        }
        Err(Trouble::Other("it went round in circles".into()))
    }

    /// Show the person the answer in `draft`, in the way they want it. Returns what it said,
    /// without what was only put on top: seeing that, the model would soon do it twice.
    fn show(&self, draft: &str, room: u32, about: &About) -> Result<String, Trouble> {
        let manner = about.manner;
        let mut text = draft.trim().to_owned();
        let list = short::task_list(&text, about.tasks);
        if let Some(list) = list.filter(|_| !manner.in_detail && !manner.sentences) {
            text = list;
        } else if manner::needs_rewriting(&text, manner) {
            // Only the draft: with all the tasks in front of it, it adds some of them.
            let messages = [
                json!({"role": "system", "content": manner::style(manner)}),
                json!({"role": "user", "content": draft}),
            ];
            if let Some(again) = self.write_again(&messages, room)? {
                if short::is_faithful(&again, draft) {
                    text = again;
                }
            }
        }
        if !about.read && !manner.all_questions {
            let titles = about.tasks.iter();
            let titles = titles.filter_map(|(_, t)| Some(&t[..=t.rfind('?')?]));
            text = one_question(&text, &titles.collect::<Vec<_>>());
        }
        if text.is_empty() {
            return Ok(text);
        }
        let mut shown = text.clone();
        if !manner.own.is_empty() {
            let messages = manner::own_words(&manner.own, &text);
            let titles = about.tasks.iter().map(|t| t.1.as_str());
            let names: Vec<&str> = titles
                .chain(about.boards.iter().map(String::as_str))
                .collect();
            if let Some(again) = self.write_again(&messages, room)? {
                if manner::says_the_same(&again, &text, &names) {
                    shown = again;
                }
            }
        }
        if manner.cheerful || manner.emojis {
            let (form, messages) = manner::warmth(&shown);
            match self.model.fill_in(&form, &messages, room, &self.stop) {
                Ok(form) => shown = manner::warmer(&shown, &form, manner, about.did),
                Err(Trouble::Stopped) => return Err(Trouble::Stopped),
                Err(_) => {} // as it is
            }
        }
        self.tell(Event::Text(shown));
        Ok(text)
    }

    /// `None`: it didn't work, and what there is already is better than nothing.
    fn write_again(&self, messages: &[Value], room: u32) -> Result<Option<String>, Trouble> {
        match self.model.chat(messages, &[], room, &self.stop, |_| {}) {
            Ok(again) => Ok(Some(again.text.trim().to_owned())),
            Err(Trouble::Stopped) => Err(Trouble::Stopped),
            Err(_) => Ok(None),
        }
    }

    /// Buttons with the answers, if it asked something with a few known ones.
    fn offer(&self, said: &str, answer: &str, room: u32, about: &About) -> Result<(), Trouble> {
        let Some((form, messages)) = choices::form(said, answer, about.tasks) else {
            return Ok(());
        };
        let form = match self.model.fill_in(&form, &messages, room, &self.stop) {
            Ok(form) => form,
            Err(Trouble::Stopped) => return Err(Trouble::Stopped),
            Err(_) => return Ok(()), // they can write
        };
        let choices = choices::read(&form, answer, about.tasks, about.boards);
        if !choices.is_empty() {
            self.tell(Event::Choices(choices));
        }
        Ok(())
    }

    fn call(
        &mut self,
        server: &mut Server,
        name: &str,
        mut args: Value,
        done: &mut usize,
    ) -> Result<Result<String, String>, Trouble> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped);
        }
        if self.idle.is_some() {
            if !tools::is_for_others(name) {
                return Ok(Err(NOT_FROM_THERE.to_owned()));
            }
            if tools::is_for_devices(name) {
                let result = self.use_there(name, args)?;
                if result.is_ok() && tools::changes(name) {
                    *done += 1;
                }
                return Ok(result);
            }
        }
        match tools::question(server, name, &mut args) {
            Ok(None) => {}
            Ok(Some(question)) => {
                if !self.ask(question)? {
                    return Ok(Err(NO.to_owned()));
                }
            }
            Err(e) => return Ok(Err(e)),
        }
        let (result, change) = tools::call(server, name, args);
        if let Some(change) = change {
            *done += 1;
            let shown = change.shown();
            self.changes.push(Some(change));
            self.tell(Event::Changed(self.changes.len() - 1, shown));
        }
        if self.idle.is_some() && name == "hubba_search" {
            return Ok(result.map(|found| tools::only_tasks(&found)));
        }
        Ok(result)
    }

    /// Let the device the chat is on do this itself, with what it may do.
    fn use_there(&self, tool: &str, args: Value) -> Result<Result<String, String>, Trouble> {
        self.tell(Event::Use {
            tool: tool.to_owned(),
            args,
        });
        let cut = |text: String| text.chars().take(tools::LONGEST_ANSWER).collect();
        loop {
            match self.next() {
                Some(Command::Used(result)) => return Ok(result.map(cut).map_err(cut)),
                Some(_) => {}
                None => return Err(Trouble::Stopped),
            }
        }
    }

    /// Wait for the person's yes or no.
    fn ask(&self, question: Question) -> Result<bool, Trouble> {
        self.tell(Event::Ask(question));
        loop {
            match self.next() {
                Some(Command::Answer(yes)) => return Ok(yes),
                // The chat takes no text while a question is open.
                Some(_) => {}
                None => return Err(Trouble::Stopped),
            }
        }
    }
}

const FORGOTTEN: &str = "Nothing was written for a while, so the model has left the graphics card.";

const NOT_FROM_THERE: &str = "that can only be done in the chat on the computer the assistant \
runs on. Tell the person that.";

/// For the person, when it says that it does something and still doesn't.
const NOTHING_CHANGED: &str = "Nothing was done. Try to say it in another way.";

/// For an answer in detail. Asked for afterwards: told before, it talks about what to do
/// instead of doing it.
fn more(manner: &Manner) -> String {
    let shape = if manner.sentences {
        "Write running sentences, no list."
    } else {
        "Three things or more: a list, each line starting with \"- \"."
    };
    format!(
        "(hubba: the person likes answers with the reasons and details that help. Write this \
         answer again like that, from what you know. {shape} Keep its question \
         and its language. \
         Say nothing that isn't in the tasks, and don't mention this message.)"
    )
}

/// Does it need to know something before there is anything to explain?
fn asks_first(answer: &str) -> bool {
    answer.contains('?') && short::is_short(answer, true)
}

/// `longer` with the question that `answer` ended with, if it got lost.
fn with_question(longer: String, answer: &str) -> String {
    let last = answer.trim().lines().next_back().unwrap_or_default();
    if longer.contains('?') || !last.ends_with('?') {
        return longer;
    }
    let last = last
        .rsplit_once(". ")
        .map_or(last, |(_, question)| question);
    format!("{longer}\n{last}")
}

const NOTHING_DONE: &str = "(hubba: you wrote “{text}”, but those are only words: no tool was \
called, so nothing has happened. Do it now, with the tools. A question about tasks? Answer it \
from the list of tasks you have.)";

/// The second time.
const ONLY_THE_CALL: &str = "(hubba: still no tool was called. Write no text at all now, only \
the tool call for what the person asked. You choose what they left open.)";

/// "I'm creating the board…" or "Created it", and nothing was: a small model does that now
/// and then, and the person would believe it. Only its start and its end
/// count. Taking an honest answer for one costs a second try, nothing more.
fn only_promises(answer: &str) -> bool {
    const STARTS: [&str; 81] = [
        "i'll ",
        "i will ",
        "i'm add",
        "i'm creat",
        "i'm mov",
        "i'm sett",
        "i'm updat",
        "i am add",
        "i am creat",
        "i've ",
        "i have ",
        "i added",
        "i created",
        "let me ",
        "added ",
        "adding ",
        "created ",
        "creating ",
        "saved ",
        "updated ",
        "skapar ",
        "skapade ",
        "sparar ",
        "sparade ",
        "lägger ",
        "uppdaterar ",
        "uppdaterade ",
        "jag har lagt",
        "jag har skapat",
        "jag skapar",
        "jag lägger",
        "jag sätter",
        "jag markerar",
        "jag flyttar",
        "jag tar ",
        "jag byter",
        "jag döper",
        "jag ändrar",
        "jag uppdaterar",
        "jag arkiverar",
        "jag sparar",
        "jag startar",
        "jag skickar",
        "jag öppnar",
        "jag ska ",
        "jag låser",
        "jag börjar",
        "jag skriver",
        "jag gör",
        "låt mig ",
        "jag listar",
        "jag söker",
        "jag letar",
        "jag kollar",
        "lägger jag",
        "skapar jag",
        "sätter jag",
        "sparar jag",
        "uppdaterar jag",
        "ändrar jag",
        "jag tittar",
        "jag låste",
        "jag öppnade",
        "jag skickade",
        "jag flyttade",
        "jag ändrade",
        "jag tog bort",
        "jag raderar",
        "jag raderade",
        "jag kör",
        "jag skapade",
        "jag uppdaterade",
        "jag markerade",
        "i locked",
        "i sent",
        "i opened",
        "i moved",
        "i changed",
        "i deleted",
        "i updated",
        "i marked",
    ];
    // "Okay, " and "Got it. " say nothing yet.
    const FIRST: [&str; 13] = [
        "okej",
        "okay",
        "ok",
        "bra",
        "tack",
        "great",
        "got it",
        "thanks",
        "då",
        "förstår",
        "jag förstår",
        "understood",
        "klart",
    ];
    let promises = |sentence: &str| {
        let mut start = sentence.trim_start();
        while let Some(rest) = (FIRST.iter())
            .filter_map(|word| start.strip_prefix(word))
            .find(|rest| rest.starts_with([',', '!', '.', ' ']))
        {
            start = rest.trim_start_matches([',', '!', '.', ' ']);
        }
        // "I'd be glad to. What should it be called?" is honest.
        !start.trim_end().ends_with('?')
            && !start.contains("gärna")
            && STARTS.iter().any(|s| start.starts_with(s))
    };
    let answer = answer.trim().to_lowercase().replace('’', "'");
    // "Got it. I'll add that. What color?" and "I need to find it. Let me search."
    let mut sentences = (answer.split_inclusive(['.', '?', '!', '\n'])).filter(|s| s.len() > 3);
    let mut first = sentences.by_ref().take(2);
    first.any(promises) || sentences.next_back().is_some_and(promises)
}

/// Drop the oldest requests, with all that belongs to them, when the conversation has grown
/// past what the model can keep in mind. `taken`: characters the rules and tools need.
fn forget_oldest(said: &mut Vec<Value>, room: u32, taken: usize) {
    // About three characters to a token (Swedish has fewer than English), and room to answer.
    let most = (room as usize * 3).saturating_sub(taken + 6_000);
    let is_person = |m: &Value| m["role"] == "user";
    while said.iter().map(|m| m.to_string().len()).sum::<usize>() > most {
        let Some(next) = said.iter().skip(1).position(is_person) else {
            return; // the request being answered always stays
        };
        said.drain(..=next);
    }
}
