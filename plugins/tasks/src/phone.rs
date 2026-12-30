//! The boards on a phone: the same board, rules and sync as in the window, without
//! egui's drawing. The app around it (`android/`) draws the pages.
//!
//! The app calls [`PhoneTasks::tick`] when something arrived or changed, reads
//! [`PhoneTasks::state`] for its pages, and sends what the person does as an [`Ask`].
//! Tasks go by their `uid`: their number can change while a page is open, when another
//! device made a task at the same time.

use hubba_core::egui::Color32;
use hubba_core::serde_json::{self, json, Value};
use hubba_core::theme::Palette;
use hubba_core::time::now_unix;
use hubba_core::PluginContext;
use serde::Deserialize;

use crate::ai_notes::AiNote;
use crate::links::To;
use crate::model::{same_tag, Board, Kind, Note, Priority, Status, Task};
use crate::{example, links, model, quick, sync, ui, PicturesOf, TasksPlugin};

/// What the person does on the phone.
#[derive(Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Ask {
    /// Show this board.
    Board {
        name: String,
    },
    /// This task is open now (`None`: the board is). Its pictures are fetched.
    Open {
        task: Option<String>,
    },
    /// Which task has this key ("HEMM-5")?
    Find {
        key: String,
    },
    /// A new task on the open board. `text` may have "#bug !high" in it.
    New {
        text: String,
    },
    /// `now` was written in the title or the description, which said `was` before that.
    Write {
        task: String,
        field: Written,
        was: String,
        now: String,
    },
    Move {
        task: String,
        to: Status,
    },
    Priority {
        task: String,
        to: Priority,
    },
    Tag {
        task: String,
        tag: String,
        on: bool,
    },
    AddStep {
        task: String,
        text: String,
    },
    TickStep {
        task: String,
        step: String,
        done: bool,
    },
    RenameStep {
        task: String,
        step: String,
        text: String,
    },
    RemoveStep {
        task: String,
        step: String,
        removed: bool,
    },
    /// What is written in the note field so far. It becomes a note when the task is left.
    Draft {
        task: String,
        text: String,
    },
    Note {
        task: String,
        text: String,
    },
    /// The person has answered what an AI asks (T-241); `on: false` takes that back.
    Answered {
        task: String,
        on: bool,
    },
    ToBoard {
        task: String,
        board: String,
    },
    Archive {
        task: String,
        on: bool,
    },
    Delete {
        task: String,
    },
    Restore {
        task: String,
    },
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Written {
    Title,
    Description,
}

/// See [`PhoneTasks::version`].
#[derive(PartialEq)]
pub struct Version {
    board: u64,
    view: u64,
    open: Option<String>,
    pictures: Option<u64>,
    unsaved: Option<String>,
    /// "3 days in progress" is counted from the clock.
    hour: i64,
}

/// The task board on a phone. Keep one of them as long as the app runs.
pub struct PhoneTasks {
    plugin: TasksPlugin,
}

impl PhoneTasks {
    pub fn new(ctx: &PluginContext) -> Self {
        let mut plugin = TasksPlugin::new(ctx);
        plugin.pictures_of = PicturesOf::Open(None);
        let mut phone = Self { plugin };
        // What was written in a note field when the app was closed the hard way.
        ui::add_note_drafts(&mut phone.plugin, None);
        phone.tick();
        phone
    }

    /// Share what changed here and take in what arrived. Cheap when there is nothing.
    ///
    /// Putting old Done tasks in the archive is left to the computers: a phone may have
    /// been away for weeks, and what it knows of a task can be as old.
    pub fn tick(&mut self) {
        let p = &mut self.plugin;
        // (Also tries again to save what couldn't be.)
        p.store.reload_if_changed();
        if p.has_old_keys() {
            p.backup_before_keys();
        }
        p.sync_tick();
        p.image_sync_tick();
        p.settle_boards();
        // What settling changed goes on its way at once: nobody comes by a second later.
        p.sync_tick();
    }

    /// `ask`: an [`Ask`] as JSON. Returns the task it was about (a new one: its `uid`).
    pub fn ask(&mut self, ask: &str) -> Result<Option<String>, String> {
        let ask: Ask = serde_json::from_str(ask).map_err(|e| e.to_string())?;
        let done = self.act(ask);
        self.tick();
        done
    }

    fn act(&mut self, ask: Ask) -> Result<Option<String>, String> {
        match ask {
            Ask::Board { name } => {
                let name = self
                    .plugin
                    .board()
                    .find_board(&name)
                    .map(|b| b.name.clone());
                let name = name.ok_or("that board is gone")?;
                self.plugin.view.update(|v| v.board = Some(name));
                Ok(None)
            }
            Ask::Open { task } => {
                let id = task.as_ref().and_then(|t| self.id(t));
                ui::add_note_drafts(&mut self.plugin, id);
                self.plugin.pictures_of = PicturesOf::Open(task.clone());
                // Look for its pictures now.
                if let Some(s) = &mut self.plugin.sync {
                    s.images_seen = None;
                }
                Ok(task)
            }
            Ask::Find { key } => {
                let task = self.plugin.board().linked(&key).ok_or(GONE)?;
                Ok(Some(task.uid.clone()))
            }
            Ask::New { text } => self.create(&text).map(Some),
            Ask::Write {
                task,
                field,
                was,
                now,
            } => self.write(&task, field, &was, &now),
            Ask::Move { task, to } => self.change(&task, |t| {
                t.set_status(to);
                Ok(())
            }),
            Ask::Priority { task, to } => self.change(&task, |t| {
                t.priority = to;
                Ok(())
            }),
            Ask::Tag { task, tag, on } => self.tag(&task, &tag, on),
            Ask::AddStep { task, text } => self.change(&task, |t| t.add_steps(&[text])),
            Ask::TickStep { task, step, done } => self.change(&task, |t| {
                t.tick_step(&step, done);
                Ok(())
            }),
            Ask::RenameStep { task, step, text } => {
                self.change(&task, |t| t.rename_step(&step, &text).map(|_| ()))
            }
            Ask::RemoveStep {
                task,
                step,
                removed,
            } => self.change(&task, |t| {
                t.remove_step(&step, removed);
                Ok(())
            }),
            Ask::Draft { task, text } => {
                let id = self.id(&task).ok_or(GONE)?;
                self.plugin.view.update(|v| {
                    if text.trim().is_empty() {
                        v.note_drafts.remove(&id);
                    } else {
                        v.note_drafts.insert(id, text);
                    }
                });
                Ok(Some(task))
            }
            Ask::Note { task, text } => {
                // In the trash too: what was written isn't lost with the task.
                let b = self.plugin.board();
                let all = b.tasks.iter().chain(&b.deleted);
                let id = all.into_iter().find(|t| t.uid == task).ok_or(GONE)?.id;
                self.plugin
                    .store
                    .update(|b| b.add_my_note(id, &text, now_unix()));
                self.plugin.view.update(|v| v.note_drafts.remove(&id));
                Ok(Some(task))
            }
            Ask::Answered { task, on } => {
                let id = self.id(&task).ok_or(GONE)?;
                self.plugin.store.update(|b| {
                    if on {
                        b.answered(id);
                    } else {
                        b.not_answered(id);
                    }
                });
                Ok(Some(task))
            }
            Ask::ToBoard { task, board } => {
                let id = self.id(&task).ok_or(GONE)?;
                self.plugin.store.update(|b| b.move_to_board(id, &board))?;
                Ok(Some(task))
            }
            Ask::Archive { task, on } => {
                let id = self.id(&task).ok_or(GONE)?;
                self.plugin.store.update(|b| b.set_archived(&[id], on));
                Ok(Some(task))
            }
            Ask::Delete { task } => {
                let id = self.id(&task).ok_or(GONE)?;
                self.plugin.store.update(|b| b.remove(id));
                Ok(Some(task))
            }
            Ask::Restore { task } => {
                let gone = &self.plugin.board().deleted;
                let id = gone.iter().find(|t| t.uid == task).ok_or(GONE)?.id;
                self.plugin.store.update(|b| b.restore(id).is_some());
                Ok(Some(task))
            }
        }
    }

    fn id(&self, uid: &str) -> Option<u64> {
        self.plugin.board().by_uid(uid).map(|t| t.id)
    }

    /// Change task `uid` and save it, unless `f` says that something is wrong.
    fn change(
        &mut self,
        uid: &str,
        f: impl FnOnce(&mut Task) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        self.plugin.store.update_if(|b| {
            let Some(t) = b.tasks.iter_mut().find(|t| t.uid == uid) else {
                return (false, Err(GONE.to_owned()));
            };
            let before = t.clone();
            match f(t) {
                Ok(()) if *t == before => (false, Ok(Some(uid.to_owned()))),
                Ok(()) => {
                    t.touch();
                    (true, Ok(Some(uid.to_owned())))
                }
                Err(e) => {
                    *t = before;
                    (false, Err(e))
                }
            }
        })
    }

    fn create(&mut self, text: &str) -> Result<String, String> {
        let open = self.plugin.view.get().board.clone();
        // Without a board one would be made here, and might take the place of the settings
        // of one with the same name that hasn't come across yet.
        let open = open
            .filter(|n| self.plugin.board().is_board(n))
            .ok_or("There is no board here yet")?;
        let line = quick::read(self.plugin.board(), Some(&open), text);
        if line.title.is_empty() {
            return Err("Write what the task is about".into());
        }
        let id = self.plugin.store.update(|b| quick::create(b, line));
        // (Saving gave it one.)
        let t = self.plugin.board().get(id).ok_or(GONE)?;
        Ok(t.uid.clone())
    }

    /// Like typing in the window ([`ui::save_typed`]): what somebody else wrote in the same
    /// field meanwhile is kept next to it, and the person picks one.
    fn write(
        &mut self,
        uid: &str,
        field: Written,
        was: &str,
        now: &str,
    ) -> Result<Option<String>, String> {
        let (name, now) = match field {
            Written::Title => (
                "title",
                now.split_whitespace().collect::<Vec<_>>().join(" "),
            ),
            Written::Description => ("description", now.to_owned()),
        };
        if name == "title" && now.is_empty() {
            return Err("A task needs a title".into());
        }
        let sync = self.plugin.sync.as_ref();
        let (me, my_name) = sync.map_or_default(crate::SyncState::me);
        self.plugin.store.update_if(|b| {
            // Deleted meanwhile: then it is in the trash as written.
            let here = b.tasks.iter_mut().chain(&mut b.deleted);
            let Some(t) = here.into_iter().find(|t| t.uid == uid) else {
                return (false, Err(GONE.to_owned()));
            };
            let theirs = sync::written(t, name, &me);
            if theirs.value == json!(now) {
                return (false, Ok(Some(uid.to_owned())));
            }
            sync::set(t, name, &json!(now));
            t.touch();
            if theirs.value != json!(was) {
                let found = sync::overlap(t, name, &my_name, theirs);
                let new = |c: &model::Conflict| b.conflicts.iter().all(|x| x.id != c.id);
                if let Some(c) = found.filter(new) {
                    b.conflicts.push(c);
                }
            }
            (true, Ok(Some(uid.to_owned())))
        })
    }

    fn tag(&mut self, uid: &str, tag: &str, on: bool) -> Result<Option<String>, String> {
        // A board's name is a tag too, but that is what `to_board` is for.
        if self.plugin.board().is_board(tag) {
            return Err("that is a board".into());
        }
        self.change(uid, |t| {
            let has = t.tags.iter().any(|x| same_tag(x, tag));
            if on && !has {
                t.tags.push(tag.to_owned());
            } else if !on {
                t.tags.retain(|x| !same_tag(x, tag));
            }
            Ok(())
        })
    }

    /// The open task.
    fn open(&self) -> Option<&String> {
        match &self.plugin.pictures_of {
            PicturesOf::Open(uid) => uid.as_ref(),
            PicturesOf::Every => None,
        }
    }

    /// Changes whenever [`Self::state`] may.
    pub fn version(&self) -> Version {
        let p = &self.plugin;
        Version {
            board: p.store.generation(),
            view: p.view.generation(),
            open: self.open().cloned(),
            pictures: p
                .sync
                .as_ref()
                .and_then(|s| s.images_seen)
                .map(|(_, a, _)| a),
            unsaved: p.store.unsaved().map(str::to_owned),
            hour: now_unix() / 3600,
        }
    }

    /// Everything the pages show, as JSON, in the colours of `p`.
    pub fn state(&self, p: &Palette) -> String {
        let b = self.plugin.board();
        let open = self.plugin.view.get().board.as_deref();
        let open = open.filter(|n| b.is_board(n));
        let boards: Vec<Value> = b
            .board_list()
            .iter()
            .map(|d| {
                let on = |t: &&Task| b.on_board(t, &model::tag_key(&d.name));
                let here = || b.tasks.iter().filter(on).filter(|t| !t.is_archived());
                json!({
                    "name": d.name,
                    "in_progress": here().filter(|t| t.status == Status::InProgress).count(),
                    "waiting": here().filter(|t| t.waiting().is_some()).count(),
                })
            })
            .collect();
        let filter: Vec<String> = open.iter().map(|&n| n.to_owned()).collect();
        let column = |s: Status| -> Vec<Value> {
            if filter.is_empty() {
                return Vec::new();
            }
            let sort = self.plugin.view.get().sort(s);
            let cards = b.column(s, sort, &filter);
            cards.into_iter().map(|t| card(b, t, p)).collect()
        };
        let tags = open.map_or_default(|n| b.board_tags(n));
        let task = self.open().and_then(|uid| b.by_uid(uid));
        json!({
            "boards": boards,
            "board": open,
            "columns": {
                "todo": column(Status::Todo),
                "in_progress": column(Status::InProgress),
                "done": column(Status::Done),
            },
            "tags": tags.iter().map(|t| tag(b, &t.name, p)).collect::<Vec<_>>(),
            "task": task.map(|t| self.task(b, t, p)),
            "unsaved": self.plugin.store.unsaved(),
        })
        .to_string()
    }

    fn task(&self, b: &Board, t: &Task, p: &Palette) -> Value {
        let mut v = card(b, t, p);
        let pictures = t.images().map(|i| {
            let here = self.plugin.images.path(&i.id).filter(|f| f.is_file());
            json!({ "id": i.id, "w": i.w, "h": i.h, "file": here })
        });
        v["status"] = json!(t.status);
        v["archived"] = json!(t.is_archived());
        v["board"] = json!(b.boards_of(t).next());
        v["description"] = json!(t.description);
        v["links"] = links(b, t, &t.description);
        v["steps"] = t
            .steps()
            .map(|s| json!({ "id": s.id, "text": s.text, "done": s.done }))
            .collect();
        v["notes"] = t.notes.iter().map(|n| note(b, t, n)).collect();
        v["ai_notes"] = t.ai_notes().map(|n| ai_note(b, t, n)).collect();
        v["help"] = json!([model::NOTES_HELP, model::AI_NOTES_HELP]);
        v["pictures"] = pictures.collect();
        v["draft"] = json!(self.plugin.view.get().note_drafts.get(&t.id));
        v
    }
}

/// What can be pressed in a text of task `t`: the place, counted as Kotlin counts
/// (UTF-16), and the web address or the task it goes to.
fn links(b: &Board, t: &Task, text: &str) -> Value {
    let at = |i: usize| text[..i].encode_utf16().count();
    let found = links::in_task(b, t.id, text).into_iter().map(|l| {
        let (url, task) = match l.to {
            To::Web => (Some(&text[l.at.clone()]), None),
            To::Task(id) => (None, b.get(id).map(|t| &t.uid)),
        };
        json!({ "from": at(l.at.start), "to": at(l.at.end), "url": url, "task": task })
    });
    found.collect()
}

const GONE: &str = "The task isn't there any more";

/// As Android writes them: 0xAARRGGBB.
fn argb(c: Color32) -> i32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    u32::from_be_bytes([a, r, g, b]).cast_signed()
}

fn tag(b: &Board, name: &str, p: &Palette) -> Value {
    let [_, r, g, blue] = b.tag_color(name).to_be_bytes();
    // (Never toned down like on a computer: a phone shows few of them at a time.)
    let look = p.tag_look(Color32::from_rgb(r, g, blue), false, 1.0);
    // (Under the text, or around it: the app draws both as a line around it.)
    let line = if look.under == Color32::TRANSPARENT {
        look.stroke.color
    } else {
        look.under
    };
    json!({ "name": name, "fill": argb(look.fill), "text": argb(look.text), "line": argb(line) })
}

/// A made-up board in the colours of `p`, to show a theme with: its name, how many cards
/// each column has, and those in To do.
pub fn example(p: &Palette) -> String {
    let b = example::garden();
    let column = |s| b.column(s, crate::Sort::default_for(s), &[]);
    let cards = column(Status::Todo).into_iter().map(|t| card(&b, t, p));
    json!({
        "board": example::BOARD,
        "counts": Status::ALL.map(|s| column(s).len()),
        "cards": cards.collect::<Vec<_>>(),
    })
    .to_string()
}

/// What a card on the board shows.
fn card(b: &Board, t: &Task, p: &Palette) -> Value {
    let waiting = t.waiting().map(|w| {
        let who = match w.note.author.trim() {
            "" | "agent" => "An AI",
            name => name,
        };
        json!({ "who": who, "question": w.question })
    });
    let days = t.days_in_progress(now_unix());
    // The same as on a computer: only an issue has a coloured edge.
    let edge = t.kind().filter(|k| *k == Kind::Issue).map(|k| {
        let [_, r, g, blue] = b.tag_color(k.tag()).to_be_bytes();
        argb(p.stripe(Color32::from_rgb(r, g, blue)))
    });
    json!({
        "uid": t.uid,
        "key": t.key(),
        "title": t.title,
        "priority": t.priority,
        "steps_done": t.steps_done(),
        "tags": t.tags.iter().filter(|x| !b.is_board(x)).map(|x| tag(b, x, p)).collect::<Vec<_>>(),
        "edge": edge,
        "waiting": waiting,
        "days": days.filter(|d| *d >= model::DAYS_SHOWN),
        "long": days.is_some_and(|d| d >= model::DAYS_LONG),
        "conflict": b.has_conflict(t),
        "news": t.news(),
    })
}

fn note(b: &Board, t: &Task, n: &Note) -> Value {
    json!({
        "links": links(b, t, t.note_text(n)),
        "at": n.at,
        "author": n.author,
        "text": t.note_text(n),
        "from": n.from_device,
    })
}

fn ai_note(b: &Board, t: &Task, n: &AiNote) -> Value {
    json!({
        "title": n.title,
        "links": links(b, t, &n.text),
        "at": n.text_at,
        "author": n.author,
        "text": n.text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubba_core::theme::{Strength, FJORD};
    use hubba_core::Plugin;

    /// A computer with hubba's window, and a phone, each with its own folder.
    struct Pair {
        computer: (PluginContext, TasksPlugin),
        phone: (PluginContext, PhoneTasks),
    }

    fn context(name: &str) -> PluginContext {
        let dir = std::env::temp_dir().join(format!("hubba-phone-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = PluginContext::new(dir).with_background_services(true);
        ctx.sync_hub()
            .set_device_name(name.split('-').next().unwrap());
        ctx
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            for ctx in [&self.computer.0, &self.phone.0] {
                let _ = std::fs::remove_dir_all(ctx.data_dir());
            }
        }
    }

    /// What the devices plugin does while they are connected.
    fn send(from: &PluginContext, to: &PluginContext, name: &str) {
        for d in from.sync_hub().shared_docs() {
            to.sync_hub().deliver(&d.doc, name, d.data.to_string());
        }
    }

    impl Pair {
        /// Boards "Garden" (key G) and "Web" on the computer, a task on the first.
        fn new(name: &str) -> Self {
            let computer = context(&format!("PC-{name}"));
            let mut plugin = TasksPlugin::new(&computer);
            plugin.store.update(|b| {
                b.create_board("Garden").unwrap();
                b.create_board("Web").unwrap();
                let t = b.create("Water the tomatoes");
                t.tags = vec!["Garden".into(), "bug".into()];
                t.add_steps(&["Fill the can", "Pour"]).unwrap();
                t.save_ai_note("Decided", "Daily", "Claude").unwrap();
            });
            let phone = context(&format!("Phone-{name}"));
            let tasks = PhoneTasks::new(&phone);
            Self {
                computer: (computer, plugin),
                phone: (phone, tasks),
            }
        }

        fn meet(&mut self) {
            // There, back, and what settling that changed.
            for _ in 0..3 {
                self.computer.1.refresh();
                send(&self.computer.0, &self.phone.0, "PC");
                self.phone.1.tick();
                send(&self.phone.0, &self.computer.0, "Phone");
                self.computer.1.refresh();
            }
            let both = [self.computer.1.board(), self.phone.1.plugin.board()];
            let [a, b] = both.map(|b| {
                let mut b: Value = serde_json::from_str(&sync::to_share(b).unwrap()).unwrap();
                // Each has its own order.
                for list in ["tasks", "deleted"] {
                    if let Some(l) = b[list].as_array_mut() {
                        l.sort_by_key(|t| t["uid"].to_string());
                    }
                }
                b
            });
            assert_eq!(a, b, "they have the same");
        }

        fn state(&self) -> Value {
            let look = FJORD.palette(Color32::WHITE, Strength::Medium);
            serde_json::from_str(&self.phone.1.state(&look)).unwrap()
        }

        fn ask(&mut self, ask: &Value) -> Result<Option<String>, String> {
            self.phone.1.ask(&ask.to_string())
        }

        fn pc(&self, title: &str) -> &Task {
            let all = &self.computer.1.board().tasks;
            all.iter().find(|t| t.title == title).expect(title)
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn finds_a_task_by_its_key() {
        let mut p = Pair::new("find");
        p.computer.1.refresh();
        p.meet();
        let (key, uid) = {
            let t = p.pc("Water the tomatoes");
            (t.key(), t.uid.clone())
        };
        assert_eq!(p.ask(&json!({"t": "find", "key": key})), Ok(Some(uid)));
        assert!(p.ask(&json!({"t": "find", "key": "NOPE-1"})).is_err());
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn a_new_phone_gets_the_boards_and_changes_nothing() {
        let mut p = Pair::new("new");
        p.computer.1.refresh();
        let before = sync::to_share(p.computer.1.board()).unwrap();
        assert!(p.state()["board"].is_null());
        assert!(p.ask(&json!({"t": "new", "text": "Too early"})).is_err());
        p.meet();
        assert_eq!(sync::to_share(p.computer.1.board()).unwrap(), before);
        let s = p.state();
        assert_eq!(s["board"], "Garden");
        assert_eq!(s["boards"][1]["name"], "Web");
        let card = &s["columns"]["todo"][0];
        assert_eq!(card["title"], "Water the tomatoes");
        assert_eq!(card["steps_done"], json!([0, 2]));
        assert_eq!(card["tags"].as_array().unwrap().len(), 1, "not the board");
        assert!(card["edge"].is_i64(), "an issue has a coloured edge");
        p.ask(&json!({"t": "new", "text": "Just a task"})).unwrap();
        let s = p.state();
        let todo = s["columns"]["todo"].as_array().unwrap();
        let other = todo.iter().find(|t| t["title"] == "Just a task").unwrap();
        assert!(other["edge"].is_null());
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn what_is_done_away_from_home_arrives_later() {
        let mut p = Pair::new("away");
        p.meet();
        let uid = p.pc("Water the tomatoes").uid.clone();
        p.ask(&json!({"t": "open", "task": uid})).unwrap();
        let step = p.state()["task"]["steps"][0]["id"].clone();
        let new = p.ask(&json!({"t": "new", "text": "Buy seeds #shop !high"}));
        let new = new.unwrap().unwrap();
        for ask in [
            json!({"t": "tick_step", "task": uid, "step": step, "done": true}),
            json!({"t": "move", "task": uid, "to": "in_progress"}),
            json!({"t": "tag", "task": uid, "tag": "bug", "on": false}),
            json!({"t": "note", "task": uid, "text": "Dry today"}),
            json!({"t": "write", "task": uid, "field": "description", "was": "", "now": "Mornings"}),
            json!({"t": "add_step", "task": new, "text": "Tomato"}),
        ] {
            p.ask(&ask).unwrap();
        }
        assert_eq!(p.state()["columns"]["in_progress"][0]["news"], "Dry today");
        // Meanwhile at home, with the same number.
        p.computer.1.store.update(|b| {
            let id = b.create("Mow the lawn").id;
            b.get_mut(id).unwrap().tags = vec!["Garden".into()];
            b.give_key(id);
        });
        // The app was closed in between.
        p.phone.1 = PhoneTasks::new(&p.phone.0);
        p.meet();
        let t = p.pc("Water the tomatoes");
        assert_eq!(
            (t.status, t.steps_done()),
            (Status::InProgress, Some((1, 2)))
        );
        assert_eq!(
            (&t.description[..], &t.tags[..]),
            ("Mornings", &["Garden".to_owned()][..])
        );
        assert_eq!(t.notes[0].from_device.as_deref(), Some("Phone"));
        let (seeds, lawn) = (p.pc("Buy seeds"), p.pc("Mow the lawn"));
        assert_eq!(
            (seeds.priority, seeds.steps_done()),
            (Priority::High, Some((0, 1)))
        );
        assert_ne!(seeds.key(), lawn.key());
        assert_eq!(p.computer.1.board().open_conflicts(None).count(), 0);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn a_text_somebody_else_changed_meanwhile_is_kept() {
        let mut p = Pair::new("write");
        p.meet();
        let uid = p.pc("Water the tomatoes").uid.clone();
        p.computer
            .1
            .store
            .update(|b| b.tasks[0].description = "From the PC".into());
        p.meet();
        // The person began before that came, and goes on.
        let ask = |was, now| json!({"t": "write", "task": uid, "field": "description", "was": was, "now": now});
        p.ask(&ask("", "From the")).unwrap();
        p.ask(&ask("From the", "From the phone")).unwrap();
        let open = p.state()["columns"]["todo"][0]["conflict"].clone();
        assert_eq!(open, true);
        p.meet();
        let b = p.computer.1.board();
        assert_eq!(b.tasks[0].description, "From the phone");
        let kept = b
            .open_conflicts(Some(&uid))
            .any(|c| c.versions[1].value == "From the PC");
        assert!(kept, "{:?}", b.conflicts);
        assert!(p
            .ask(&json!({"t": "write", "task": uid, "field": "title", "was": "", "now": " "}))
            .is_err());
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn a_note_that_was_being_written_is_never_lost() {
        let mut p = Pair::new("draft");
        p.meet();
        let uid = p.pc("Water the tomatoes").uid.clone();
        p.ask(&json!({"t": "open", "task": uid})).unwrap();
        p.ask(&json!({"t": "draft", "task": uid, "text": "Half a no"}))
            .unwrap();
        assert_eq!(p.state()["task"]["draft"], "Half a no");
        p.meet();
        assert!(p.pc("Water the tomatoes").notes.is_empty(), "not yet");
        p.phone.1 = PhoneTasks::new(&p.phone.0);
        p.meet();
        assert_eq!(p.pc("Water the tomatoes").notes[0].text, "Half a no");
        // Sent: no draft is left to become a second one.
        p.ask(&json!({"t": "open", "task": uid})).unwrap();
        p.ask(&json!({"t": "draft", "task": uid, "text": "Whole"}))
            .unwrap();
        p.ask(&json!({"t": "note", "task": uid, "text": "Whole"}))
            .unwrap();
        p.ask(&json!({"t": "open", "task": null})).unwrap();
        p.meet();
        assert_eq!(p.pc("Water the tomatoes").notes.len(), 2);
    }

    /// T-241. The computer's clock is an hour ahead of the phone's: the answer still comes
    /// after the question, on both.
    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn answered_on_the_phone() {
        let mut p = Pair::new("answered");
        p.meet();
        let key = p.pc("Water the tomatoes").key();
        let ask =
            json!({"id": key, "board": "Garden", "question": "Rain water?", "author": "Claude"});
        p.computer.1.call_tool("ask_person", ask).unwrap();
        p.computer
            .1
            .store
            .update(|b| b.tasks[0].notes[0].at += 3600);
        p.meet();
        let uid = p.pc("Water the tomatoes").uid.clone();
        let card = |p: &Pair| p.state()["columns"]["todo"][0]["waiting"]["question"].clone();
        assert_eq!(card(&p), "Rain water?");
        p.ask(&json!({"t": "answered", "task": uid, "on": true}))
            .unwrap();
        assert!(card(&p).is_null());
        p.meet();
        let t = p.pc("Water the tomatoes");
        assert!(t.waiting().is_none(), "{:?}", t.notes);
        assert_eq!(t.notes[1].author, "me");
        p.ask(&json!({"t": "answered", "task": uid, "on": false}))
            .unwrap();
        p.meet();
        assert!(p.pc("Water the tomatoes").waiting().is_some(), "undone");
        assert_eq!(card(&p), "Rain water?");
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn put_away_and_back() {
        let mut p = Pair::new("back");
        p.meet();
        let uid = p.pc("Water the tomatoes").uid.clone();
        p.ask(&json!({"t": "delete", "task": uid})).unwrap();
        p.meet();
        assert!(p.computer.1.board().tasks.is_empty());
        p.ask(&json!({"t": "restore", "task": uid})).unwrap();
        p.ask(&json!({"t": "to_board", "task": uid, "board": "Web"}))
            .unwrap();
        p.meet();
        assert!(p.pc("Water the tomatoes").key().starts_with("WEB-"));
        p.ask(&json!({"t": "archive", "task": uid, "on": true}))
            .unwrap();
        p.meet();
        assert!(p.pc("Water the tomatoes").is_archived());
        assert!(p
            .ask(&json!({"t": "move", "task": "nobody", "to": "done"}))
            .is_err());
    }

    #[test]
    #[cfg_attr(miri, ignore)] // files
    fn only_the_open_tasks_pictures_are_fetched() {
        let mut p = Pair::new("pictures");
        let red = vec![200; 4 * 4 * 4];
        let img = p.computer.1.images.save_rgba(4, 4, red).unwrap();
        p.computer.1.store.update(|b| b.tasks[0].add_image(img));
        p.meet();
        let wanted = |p: &Pair| {
            let docs = p.phone.0.sync_hub().shared_docs();
            docs.into_iter()
                .find(|d| d.doc == crate::WANTED_DOC)
                .unwrap()
                .data
        };
        assert_eq!(&*wanted(&p), "[]");
        let uid = p.pc("Water the tomatoes").uid.clone();
        p.ask(&json!({"t": "open", "task": uid})).unwrap();
        assert!(p.state()["task"]["pictures"][0]["file"].is_null());
        assert_ne!(&*wanted(&p), "[]");
        p.meet();
        assert!(p.state()["task"]["pictures"][0]["file"].is_string());
    }

    #[test]
    fn links_are_counted_the_way_the_app_counts() {
        let mut b = Board::default();
        b.create("One");
        b.create("Two");
        let found = links(&b, b.get(1).unwrap(), "🌱å https://a.se, T-2 and T-1");
        assert_eq!(found[0]["from"], 4);
        assert_eq!(found[0]["url"], "https://a.se");
        assert_eq!(
            (&found[1]["from"], &found[1]["to"]),
            (&json!(18), &json!(21))
        );
        assert_eq!(found.as_array().unwrap().len(), 2);
    }
}
