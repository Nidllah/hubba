//! What the person sees of `github.rs`, `install.rs` and `login.rs`: one dialog that shows
//! everything about a plugin before it is installed, the buttons beside an installed one,
//! and the login. The app draws [`Manager::dialogs`] over any page, and the rest in
//! Settings. What an AI suggests waits in [`Manager::suggestion`], a strip on every page; a
//! link the person pasted opens the dialog at once, and so does a file they picked or dropped
//! on the window (`from_file.rs`).
//!
//! Nothing is installed or updated without a click here, and an update that wants more than
//! the installed version shows what before it is put in place.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hubba_core::egui::{
    self, Align, CursorIcon, Frame, Key, Layout, Margin, RichText, Stroke, TextEdit, Ui,
};
use hubba_core::theme::{self, FilledButton, Palette, ThemedText, Tone};
use hubba_core::{Plugin as _, PluginContext};

pub use crate::from_file::drop_hint;
use crate::from_file::{self, Problem};
use crate::github::{self, Fetch, Link, Online, Release};
use crate::install::{self, Changes, Installed, Now, Offer, Source};
use crate::login::{self, Login, Logins};
use crate::permissions::Permissions;
use crate::readme::{self, Story};
use crate::suggest::Suggestions;
use crate::web::WebAddress;
use crate::WasmPlugin;

/// Look for new versions again after this long, when the list is open.
const LOOK_AGAIN: Duration = Duration::from_mins(10);
const WIDTH: f32 = 460.0;
/// What the plugin says about itself, beside what it wants.
const STORY_WIDTH: f32 = 400.0;
const STORY_GAP: f32 = 24.0;

/// What the list needs to know about one of the user's own plugins.
#[derive(Clone, Debug)]
pub struct About {
    pub id: &'static str,
    pub name: &'static str,
    file: PathBuf,
    logins: Vec<Login>,
    /// Where it was installed from; `None` for a file the user put in the folder.
    installed: Option<Installed>,
}

impl About {
    pub(crate) fn new(plugin: &WasmPlugin, installed: Option<Installed>) -> Self {
        Self {
            id: plugin.id,
            name: plugin.name,
            file: plugin.file.clone(),
            logins: plugin.logins.clone(),
            installed,
        }
    }

    /// "Version 1.2 · from GitHub" or "From a file · added 5 Dec 14:02".
    pub fn version(&self) -> Option<String> {
        let i = self.installed.as_ref()?;
        if i.is_from_file() {
            let when = hubba_core::time::local_datetime(i.added.unwrap_or_default());
            return Some(format!("From a file · added {when}"));
        }
        Some(format!("Version {} · from GitHub", number(&i.version)))
    }
}

/// `v1.2` and `1.2` are the same to a reader.
fn number(version: &str) -> &str {
    version
        .strip_prefix('v')
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(version)
}

fn page(repo: &github::Repo) -> String {
    format!("https://github.com/{}", repo.name)
}

fn request_id() -> egui::Id {
    egui::Id::unique("hubba-plugin-login")
}

/// Open the login of plugin `id`, from wherever it is missed.
pub(crate) fn ask_to_log_in(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|d| d.insert_temp(request_id(), id.to_owned()));
    ctx.request_repaint();
}

/// Somebody who can fetch from GitHub, on any thread.
type Web = Arc<dyn Fetch + Send + Sync>;

/// Who asked for a plugin, to tell them if it doesn't work out.
enum Asked {
    /// A link to a plugin that isn't there yet.
    Link(String),
    /// The Update button of the plugin with this id.
    Update(&'static str),
    /// A file, by its name.
    File(String),
}

/// A plugin that was fetched, compared with what is there now.
struct Found {
    offer: Offer,
    /// For an update: what it has that the installed version doesn't.
    changes: Option<Changes>,
    /// It is the very file that is there.
    same: bool,
    story: Story,
}

/// The fields for one login.
struct Form {
    login: Login,
    address: String,
    /// The address that stood there from the start.
    was: String,
    secret: String,
    /// There is a key already: an empty field keeps it.
    has_key: bool,
    error: Option<String>,
}

impl Form {
    fn new(login: &Login, id: &str, logins: &mut Logins) -> Self {
        let now = logins.address(id, &login.key);
        let address = now.unwrap_or_else(|| login.usual_address().to_owned());
        Self {
            was: address.clone(),
            address,
            secret: String::new(),
            has_key: login.needs_secret() && logins.given(id, login).is_some(),
            error: None,
            login: login.clone(),
        }
    }

    /// Left for later: nothing was typed that would be lost.
    fn untouched(&self) -> bool {
        if self.login.needs_secret() {
            self.secret.trim().is_empty() && self.address == self.was
        } else {
            self.address.trim().is_empty()
        }
    }

    /// Save it. `false`: something is wrong with it, and it says what.
    fn save(&mut self, id: &str, logins: &mut Logins) -> bool {
        let saved = logins.set(id, &self.login, &self.address, &self.secret);
        self.error = saved.err();
        self.error.is_none()
    }

    fn check(&mut self) -> bool {
        self.error = self.login.check_typed(&self.address, &self.secret).err();
        self.error.is_none()
    }

    fn ui(&mut self, ui: &mut Ui, p: &Palette) {
        let login = &self.login;
        heading(ui, p, &format!("Your {}", login.name));
        let mut changed = false;
        let field = |ui: &mut Ui, label: &str, text: &mut String, hint: &str, hidden: bool| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(64.0, ui.spacing().interact_size.y),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(64.0);
                        ui.label(RichText::new(label).color(p.text));
                    },
                );
                let edit = TextEdit::singleline(text)
                    .hint_text(hint)
                    .password(hidden)
                    .background_color(p.column)
                    .desired_width(f32::INFINITY)
                    .margin(egui::vec2(8.0, 6.0));
                ui.add(edit).changed()
            })
            .inner
        };
        let usual = match login.address.as_str() {
            "" => "https://…",
            a => a,
        };
        changed |= field(ui, "Address", &mut self.address, usual, false);
        if login.needs_secret() {
            let hint = if self.has_key {
                "•••••••• (saved)"
            } else {
                login.secret.as_str()
            };
            changed |= field(ui, "Key", &mut self.secret, hint, true);
            if !login.help.is_empty() {
                note(ui, p, &login.help);
            }
            note(
                ui,
                p,
                "hubba keeps the key. The plugin can use it but never sees it.",
            );
        }
        if changed {
            self.error = None;
        }
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).size(p.size.note).color(p.danger));
        } else if login::is_plain(&self.address) {
            ui.label(
                RichText::new("⚠ http:// is not encrypted. Fine at home, not elsewhere.")
                    .size(p.size.note)
                    .color(p.warning),
            );
        }
    }
}

enum Open {
    /// Paste a link.
    Link { text: String, error: Option<String> },
    /// Something is being fetched.
    Fetching {
        asked: Asked,
        what: String,
        found: Receiver<Result<Found, String>>,
    },
    /// Everything about it: install (or update), or not.
    Offer(Box<Shown>),
    Login {
        id: &'static str,
        name: &'static str,
        forms: Vec<Form>,
    },
    Remove {
        id: &'static str,
        name: &'static str,
        error: Option<String>,
    },
    /// An update that didn't work out.
    Failed { title: String, error: String },
    /// A file that can't be added.
    NotAdded(Problem),
}

struct Shown {
    offer: Offer,
    /// `Some`: an update of this version (from GitHub, or a file on top of whatever is there).
    update: Option<(Installed, Changes)>,
    /// It takes the place of a file of the user's own.
    own_file: bool,
    /// Something with its id is there, with data and perhaps a login it takes over.
    installed: bool,
    /// A file that takes the place of the plugin from this repository on GitHub.
    instead_of: Option<String>,
    story: Shelf,
    forms: Vec<Form>,
    ai: bool,
    error: Option<String>,
}

/// What its README says, ready to draw.
#[derive(Default)]
struct Shelf {
    text: Vec<String>,
    /// Not handed to the graphics card yet.
    new: Vec<egui::ColorImage>,
    pictures: Vec<egui::TextureHandle>,
    /// The picture that is shown large.
    at: usize,
}

/// The dialogs about the user's plugins and what is known about newer versions.
pub struct Manager {
    ctx: PluginContext,
    web: Web,
    open: Option<Open>,
    /// Newer versions there are, by plugin id.
    newer: BTreeMap<String, Release>,
    looking: Option<Receiver<(String, Release)>>,
    looked: Option<Instant>,
    permissions: Permissions,
    logins: Logins,
    suggestions: Suggestions,
    /// The oldest plugin an AI suggests that waits for an answer.
    suggested: Option<Link>,
    /// What the person looks at, by the name they or the AI gave.
    looks_at: Option<Link>,
    /// They are picking a file.
    picking: Option<Receiver<Option<PathBuf>>>,
}

impl Manager {
    pub fn new(ctx: &PluginContext) -> Self {
        Self::with(ctx, Arc::new(Online::default()))
    }

    /// The same with another GitHub (for tests).
    pub fn with(ctx: &PluginContext, web: Web) -> Self {
        let mut suggestions = Suggestions::open(ctx.data_dir());
        Self {
            suggested: suggestions.waiting().into_iter().next(),
            suggestions,
            looks_at: None,
            picking: None,
            ctx: ctx.clone(),
            web,
            open: None,
            newer: BTreeMap::new(),
            looking: None,
            looked: None,
            permissions: Permissions::open(ctx.data_dir()),
            logins: Logins::open(ctx.data_dir()),
        }
    }

    /// Run `f` on a thread of its own and draw again when it is done.
    fn fetch<T: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn Fetch, &PluginContext) -> T + Send + 'static,
    ) -> Receiver<T> {
        let (tell, told) = mpsc::channel();
        let (web, ctx) = (self.web.clone(), self.ctx.clone());
        let started = std::thread::Builder::new()
            .name("hubba-plugins".into())
            .spawn(move || {
                let _ = tell.send(f(web.as_ref(), &ctx));
                ctx.request_repaint();
            });
        if let Err(e) = started {
            // The other end is gone, which is told as an error.
            eprintln!("hubba: can't fetch a plugin: {e}");
        }
        told
    }

    /// An AI may have suggested something (in another process). Like a plugin's `refresh`.
    pub fn refresh(&mut self) {
        self.suggested = self.suggestions.waiting().into_iter().next();
    }

    /// The strip along the top of every page while a plugin that an AI suggests waits for an
    /// answer. It says where the plugin comes from and nothing else: whatever more there is
    /// to read is somebody's text, and comes with the dialog.
    pub fn suggestion(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(link) = self.suggested.clone() else {
            return;
        };
        let (mut yes, mut no) = (false, false);
        let mix = |t| p.bg.lerp_to_gamma(p.accent, t);
        egui::Panel::top(egui::Id::unique("hubba-suggestion"))
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(mix(0.16))
                    .inner_margin(Margin::symmetric(24, 8))
                    .stroke(Stroke::new(1.0, mix(0.45))),
            )
            .show(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new("Your AI suggests a plugin").bold(p));
                            let to = format!("github.com/{link}");
                            let text = RichText::new(&to).size(p.size.note).color(p.accent);
                            ui.hyperlink_to(text, format!("https://{to}"));
                        });
                    },
                    |ui| {
                        yes = filled(ui, p, "Look at it", p.accent);
                        no = plain(ui, p, "No thanks");
                    },
                );
            });
        if no {
            self.suggestions.decline(&link);
            self.refresh();
        } else if yes {
            self.look_up(&link.to_string());
        }
    }

    /// The list of plugins is shown: look for newer versions now and then.
    pub fn look_for_updates(&mut self, plugins: &[About]) {
        if self.looked.is_none_or(|t| t.elapsed() >= LOOK_AGAIN) {
            self.looked = Some(Instant::now());
            let all: Vec<_> = plugins
                .iter()
                .filter_map(|a| Some((a.id.to_owned(), a.installed.clone()?)))
                .filter(|(_, have)| !have.is_from_file())
                .collect();
            if !all.is_empty() {
                let (tell, told) = mpsc::channel();
                self.looking = Some(told);
                self.fetch(move |web, ctx| {
                    for (id, have) in all {
                        // No answer is no news: the next look may have one.
                        match github::look_again(web, &have.repo) {
                            Ok(new) if have.is_older_than(&new) => {
                                let _ = tell.send((id, new));
                                ctx.request_repaint();
                            }
                            _ => {}
                        }
                    }
                });
            }
        }
        if let Some(told) = &self.looking {
            loop {
                match told.try_recv() {
                    Ok((id, new)) => {
                        self.newer.insert(id, new);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.looking = None;
                        break;
                    }
                }
            }
        }
    }

    /// Ask for a link to a plugin.
    pub fn add(&mut self) {
        self.open = Some(Open::Link {
            text: String::new(),
            error: None,
        });
    }

    /// Ask for a plugin file on this computer.
    pub fn add_file(&mut self) {
        if self.picking.is_none() {
            self.picking = Some(from_file::pick(&self.ctx));
        }
    }

    /// Files dropped on a page that has no use for them itself. Before the page is drawn.
    /// `settings`: it is the one with the list of plugins.
    pub fn take_dropped(&mut self, ctx: &egui::Context, settings: bool) {
        let files = from_file::take_dropped(ctx, settings);
        // Never over something half typed.
        if files.is_empty() || matches!(self.open, Some(Open::Login { .. } | Open::Remove { .. })) {
            return;
        }
        match files.as_slice() {
            [file] => self.look_at_file(file),
            _ => self.open = Some(Open::NotAdded(Problem::several())),
        }
    }

    /// Show what a plugin file on this computer is and what it wants.
    pub fn look_at_file(&mut self, file: &std::path::Path) {
        let name = from_file::name(file);
        self.looks_at = None;
        if !crate::is_plugin_file(file) {
            self.open = Some(Open::NotAdded(Problem::not_a_plugin(&name)));
            return;
        }
        let file = file.to_owned();
        let found = self.fetch(move |_, ctx| {
            let offer = Offer::from_file(&file, ctx)?;
            let running = offer.current(ctx.data_dir());
            Ok(Found {
                changes: running
                    .as_ref()
                    .map(|r| offer.changes(&Installed::default(), r)),
                same: running.is_some_and(|r| offer.is(&r)),
                story: Story::default(),
                offer,
            })
        });
        self.open = Some(Open::Fetching {
            what: format!("Looking at {name}…"),
            asked: Asked::File(name),
            found,
        });
    }

    /// "Update to 2", if there is a newer version of one of the user's own plugins.
    pub fn update_button(&mut self, ui: &mut Ui, p: &Palette, about: &About) {
        if let Some(new) = self.newer_than(about) {
            if filled(ui, p, &format!("Update to {new}"), p.accent) {
                self.update(about);
            }
        }
    }

    fn newer_than(&self, about: &About) -> Option<String> {
        let new = self.newer.get(about.id)?;
        let have = about.installed.as_ref()?;
        have.is_older_than(new)
            .then(|| number(&new.version).to_owned())
    }

    /// Under one of the user's own plugins in the list, above its own settings: a login.
    pub fn login_settings(&mut self, ui: &mut Ui, p: &Palette, about: &About) {
        if about.logins.is_empty() {
            return;
        }
        let logins = &mut self.logins;
        let missing = (about.logins.iter()).any(|l| logins.given(about.id, l).is_none());
        let (help, button) = if missing {
            (("It can't log in yet", p.warning), "Log in…")
        } else {
            (("Logged in", p.success), "Change…")
        };
        if theme::setting(ui, p, "Login", help, 90.0, |ui| at_right(ui, p, button)) {
            self.log_in(about);
        }
        ui.separator();
    }

    /// The same, below its own settings: whether an AI may use it, where it is from, and the
    /// way to remove it.
    pub fn more_settings(&mut self, ui: &mut Ui, p: &Palette, about: &About) {
        let (name, help) = match &about.installed {
            // A file they put in the folder themselves is open to their AI.
            None => (
                "Your own file".to_owned(),
                "In hubba's folder for your own plugins",
            ),
            Some(have) => {
                let mut ai = self.permissions.ai_may_use(about.id);
                let help = "Its tools, and what they give back";
                if theme::setting_switch(ui, p, "Let my AI use it", help, &mut ai) {
                    self.permissions.let_ai_use(about.id, ai);
                }
                ui.separator();
                if have.is_from_file() {
                    ("From a file".to_owned(), "Drop a newer one on the window")
                } else {
                    let name = format!("Version {}", number(&have.version));
                    (name, "From GitHub")
                }
            }
        };
        let repo = about.installed.as_ref().filter(|i| !i.is_from_file());
        let width = if repo.is_some() { 190.0 } else { 90.0 };
        let remove = theme::setting(ui, p, &name, help, width, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let remove = theme::text_button(ui, "Remove…", p.size.body, Tone::Danger).clicked();
                if let Some(have) = repo {
                    let see = theme::text_button(ui, "See it →", p.size.body, Tone::Link);
                    if see.on_hover_text("Open its page on GitHub").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(page(&have.repo)));
                    }
                }
                remove
            })
            .inner
        });
        if remove {
            self.open = Some(Open::Remove {
                id: about.id,
                name: about.name,
                error: None,
            });
        }
    }

    fn log_in(&mut self, about: &About) {
        let logins = &mut self.logins;
        let form = |l| Form::new(l, about.id, logins);
        self.open = Some(Open::Login {
            id: about.id,
            name: about.name,
            forms: about.logins.iter().map(form).collect(),
        });
    }

    fn update(&mut self, about: &About) {
        let Some(have) = about.installed.clone() else {
            return;
        };
        let file = about.file.clone();
        let found = self.fetch(move |web, ctx| {
            let release = github::look_again(web, &have.repo)?;
            let bytes = github::download(web, &release)?;
            let running = WasmPlugin::load(&file, ctx)?;
            let offer = Offer::new(release, bytes, ctx)?;
            let changes = Some(offer.changes(&have, &running));
            Ok(Found {
                offer,
                changes,
                same: false,
                story: Story::default(),
            })
        });
        self.open = Some(Open::Fetching {
            asked: Asked::Update(about.id),
            what: format!("Updating {}…", about.name),
            found,
        });
    }

    fn look_up(&mut self, text: &str) {
        let Some(link) = Link::parse(text) else {
            self.open = Some(Open::Link {
                text: text.to_owned(),
                error: Some("That is not a link to a project on GitHub.".into()),
            });
            return;
        };
        let what = format!("Looking at {link}…");
        self.looks_at = Some(link.clone());
        let found = self.fetch(move |web, ctx| {
            let release = github::look_up(web, &link)?;
            let bytes = github::download(web, &release)?;
            let offer = Offer::new(release, bytes, ctx)?;
            Ok(Found {
                story: offer
                    .release()
                    .map_or_else(Story::default, |r| readme::fetch(web, r)),
                offer,
                changes: None,
                same: false,
            })
        });
        self.open = Some(Open::Fetching {
            asked: Asked::Link(text.to_owned()),
            what,
            found,
        });
    }

    /// Something was fetched: show it, or put an update that wants nothing new in place.
    fn arrived(&mut self, came: Result<Found, String>, asked: Asked, running: &[(&str, &str)]) {
        if let Asked::File(name) = asked {
            self.open = Some(match came {
                Ok(found) => self.compare_file(found, &name, running),
                Err(why) => Open::NotAdded(Problem::new(&name, why)),
            });
            return;
        }
        let ready = came.and_then(|found| self.compare(found, &asked, running));
        match ready {
            // The click on Update was the yes.
            Ok(mut shown) if shown.nothing_to_ask() => {
                if self.put_in_place(&mut shown, running) {
                    self.open = None;
                } else {
                    self.open = Some(Open::Offer(shown));
                }
            }
            Ok(shown) => self.open = Some(Open::Offer(shown)),
            Err(error) => {
                self.open = Some(match asked {
                    Asked::Link(text) | Asked::File(text) => Open::Link {
                        text,
                        error: Some(error),
                    },
                    Asked::Update(id) => Open::Failed {
                        title: format!("{} was not updated", name_of(id, running)),
                        error,
                    },
                });
            }
        }
    }

    /// The same for a file. It is always shown before it is put in place: nobody can say
    /// whether it is from the same maker as the one that is there.
    fn compare_file(&mut self, found: Found, name: &str, running: &[(&str, &str)]) -> Open {
        let Found {
            offer,
            changes,
            same,
            ..
        } = found;
        let (id, called) = (offer.plugin().id(), offer.plugin().name());
        if same {
            return Open::NotAdded(Problem {
                title: format!("You have this version of {called} already"),
                text: format!("{name} is the same file as the one in hubba."),
                reason: None,
            });
        }
        let now = match offer.now(self.ctx.data_dir(), running.iter().copied()) {
            Ok(now) => now,
            Err(why) => {
                return Open::NotAdded(Problem {
                    title: format!("{called} can't be added"),
                    text: "Nothing was installed.".into(),
                    reason: Some(why),
                })
            }
        };
        let ai = match now {
            Now::Nothing => false,
            Now::Same(_) => self.permissions.ai_may_use(id),
            Now::OwnFile => true,
        };
        let own_file = now == Now::OwnFile;
        let installed = now != Now::Nothing;
        let instead_of = match &now {
            Now::Same(have) if !have.is_from_file() => Some(have.repo.name.clone()),
            _ => None,
        };
        // Without changes the one that is there doesn't work: show everything, like a new one.
        let update = match now {
            Now::Nothing => None,
            Now::Same(have) => changes.map(|c| (*have, c)),
            Now::OwnFile => changes.map(|c| (Installed::default(), c)),
        };
        let new = |l: &Login| {
            let changed = update.as_ref().map(|(_, c)| c);
            changed.is_none_or(|c| c.logins.contains(&l.name))
        };
        Open::Offer(Box::new(Shown {
            forms: self.forms(&offer, new),
            ai,
            own_file,
            installed,
            instead_of,
            story: Shelf::default(),
            offer,
            update,
            error: None,
        }))
    }

    fn compare(
        &mut self,
        found: Found,
        asked: &Asked,
        running: &[(&str, &str)],
    ) -> Result<Box<Shown>, String> {
        let Found {
            offer,
            changes,
            story,
            ..
        } = found;
        let story = Shelf {
            text: story.text,
            new: story.pictures,
            ..Shelf::default()
        };
        let now = offer.now(self.ctx.data_dir(), running.iter().copied())?;
        let id = offer.plugin().id();
        let update = match (now, changes) {
            (Now::Same(have), Some(changes)) => Some((*have, changes)),
            (Now::Same(have), None) if have.is_in_place(id, self.ctx.data_dir()) => {
                return Err(format!(
                    "{} is installed already. Updates show up in the list.",
                    offer.plugin().name()
                ))
            }
            // It went away while the update was on its way here.
            (_, Some(_)) => {
                let id = match asked {
                    Asked::Update(id) => id,
                    _ => id,
                };
                return Err(format!("`{id}` is not installed any more"));
            }
            // New, or its file is damaged or gone: put back like a new one, with its data.
            (now, None) => {
                return Ok(Box::new(Shown {
                    own_file: now == Now::OwnFile,
                    installed: now != Now::Nothing,
                    instead_of: None,
                    story,
                    forms: self.forms(&offer, |_| true),
                    offer,
                    update: None,
                    ai: matches!(now, Now::Same(_)) && self.permissions.ai_may_use(id),
                    error: None,
                }))
            }
        };
        let new = |l: &Login| {
            let changed = update.as_ref().map(|(_, c)| c);
            changed.is_some_and(|c| c.logins.contains(&l.name))
        };
        Ok(Box::new(Shown {
            forms: self.forms(&offer, new),
            ai: self.permissions.ai_may_use(id),
            own_file: false,
            installed: true,
            instead_of: None,
            story,
            offer,
            update,
            error: None,
        }))
    }

    fn forms(&mut self, offer: &Offer, which: impl Fn(&Login) -> bool) -> Vec<Form> {
        let id = offer.plugin().id();
        let logins = &mut self.logins;
        let wanted = offer.plugin().logins().iter().filter(|l| which(l));
        wanted.map(|l| Form::new(l, id, logins)).collect()
    }

    /// The person said yes. `false`: it didn't work, and the dialog says why.
    fn put_in_place(&mut self, shown: &mut Shown, running: &[(&str, &str)]) -> bool {
        let mut fine = true;
        for f in shown.forms.iter_mut().filter(|f| !f.untouched()) {
            fine &= f.check();
        }
        if !fine {
            return false;
        }
        let plugin = shown.offer.plugin();
        let id = plugin.id();
        if let Err(e) = install::install(
            &shown.offer,
            self.ctx.data_dir(),
            running.iter().copied(),
            shown.own_file,
        ) {
            shown.error = Some(e);
            return false;
        }
        // What was on the screen when they said yes, and nothing else.
        let asked = match &shown.update {
            Some((_, changes)) => &changes.hosts[..],
            None => plugin.declared_hosts(),
        };
        for host in asked {
            self.permissions.decide(id, host, true);
        }
        self.permissions.let_ai_use(id, shown.ai);
        for f in shown.forms.iter_mut().filter(|f| !f.untouched()) {
            f.save(id, &mut self.logins);
        }
        // An address they left out is asked about on the plugin's page, once they gave it.
        for web in shown.web() {
            if let Some(origin) = web.origin(id, &mut self.logins) {
                self.permissions.decide_web(id, &origin, &web.also, true);
            }
        }
        self.newer.remove(id);
        // Under the name it was asked for by, and the one it has (it may have been renamed).
        let release = shown.offer.release();
        let named = release.and_then(|r| Link::parse(&r.repo.name));
        for link in self.looks_at.take().into_iter().chain(named) {
            self.suggestions.done(&link);
        }
        self.refresh();
        self.ctx.request_repaint();
        true
    }

    /// Draw the dialog that is open, if any, on top of everything. `running`: every plugin
    /// there is (id and name); `own`: those of the user.
    pub fn dialogs(&mut self, ui: &Ui, running: &[(&str, &str)], own: &[About]) {
        let ctx = ui.ctx();
        if let Some(id) = ctx.data_mut(|d| d.remove_temp::<String>(request_id())) {
            if let Some(about) = own.iter().find(|a| a.id == id) {
                self.log_in(about);
            }
        }
        if let Some(told) = &self.picking {
            match told.try_recv() {
                Ok(file) => {
                    self.picking = None;
                    if let Some(file) = file {
                        self.look_at_file(&file);
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.picking = None,
            }
        }
        let Some(open) = self.open.take() else {
            return;
        };
        let p = theme::palette(ctx);
        match open {
            Open::Link { text, error } => self.link_dialog(ctx, &p, text, error),
            Open::Fetching { asked, what, found } => match found.try_recv() {
                Ok(came) => {
                    self.arrived(came, asked, running);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Disconnected) => {
                    self.arrived(Err("it stopped halfway".into()), asked, running);
                }
                Err(TryRecvError::Empty) => {
                    let mut stop = false;
                    let modal = dialog("fetching", WIDTH).show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(&what).color(p.text));
                        });
                        answers(ui, |ui| stop = plain(ui, &p, "Cancel"));
                    });
                    if !stop && !modal.should_close() {
                        self.open = Some(Open::Fetching { asked, what, found });
                    }
                }
            },
            Open::Offer(shown) => self.offer_dialog(ctx, &p, shown, running),
            Open::Login { id, name, forms } => self.login_dialog(ctx, &p, id, name, forms),
            Open::Remove { id, name, error } => self.remove_dialog(ctx, &p, id, name, error),
            Open::Failed { title, error } => {
                let mut ok = false;
                let modal = dialog("failed", WIDTH).show(ctx, |ui| {
                    title_line(ui, &p, &title);
                    ui.label(RichText::new(&error).color(p.warning));
                    note(ui, &p, "The version you have stays as it was.");
                    answers(ui, |ui| ok = filled(ui, &p, "OK", p.accent));
                });
                if !ok && !modal.should_close() {
                    self.open = Some(Open::Failed { title, error });
                }
            }
            Open::NotAdded(problem) => {
                let mut ok = false;
                let modal = dialog("not-added", WIDTH).show(ctx, |ui| {
                    title_line(ui, &p, &problem.title);
                    ui.label(RichText::new(&problem.text).color(p.text));
                    if let Some(why) = &problem.reason {
                        note(ui, &p, why);
                    }
                    answers(ui, |ui| ok = filled(ui, &p, "OK", p.accent));
                });
                if !ok && !modal.should_close() {
                    self.open = Some(Open::NotAdded(problem));
                }
            }
        }
    }

    fn link_dialog(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        mut text: String,
        mut error: Option<String>,
    ) {
        let (mut go, mut close) = (false, false);
        let modal = dialog("link", WIDTH).show(ctx, |ui| {
            title_line(ui, p, "Add a plugin from GitHub");
            note(
                ui,
                p,
                "Paste the link to its page. You see what it wants before anything is installed.",
            );
            ui.add_space(8.0);
            let e = ui.add(
                TextEdit::singleline(&mut text)
                    .hint_text("https://github.com/someone/hubba-plugin")
                    .background_color(p.column)
                    .desired_width(f32::INFINITY)
                    .margin(egui::vec2(8.0, 6.0)),
            );
            if e.changed() {
                error = None;
            }
            go = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !go && ui.memory(|m| m.focused().is_none()) {
                e.request_focus();
            }
            if let Some(e) = &error {
                ui.label(RichText::new(e).size(p.size.note).color(p.danger));
            }
            answers(ui, |ui| {
                let ready = !text.trim().is_empty();
                ui.add_enabled_ui(ready, |ui| go |= filled(ui, p, "Look it up", p.accent));
                close = plain(ui, p, "Cancel");
            });
        });
        if close || modal.should_close() {
            return;
        }
        if go && !text.trim().is_empty() {
            self.look_up(&text);
        } else {
            self.open = Some(Open::Link { text, error });
        }
    }

    /// The one dialog with everything: whose it is, the login, what it can reach, and
    /// whether the AI may use it.
    fn offer_dialog(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        mut shown: Box<Shown>,
        running: &[(&str, &str)],
    ) {
        let (mut yes, mut no) = (false, false);
        // What it says about itself stands beside what it wants, never above: nobody
        // should have to scroll past pictures to see what they say yes to.
        let both = STORY_WIDTH + STORY_GAP + WIDTH;
        let story = !shown.story.is_empty();
        let beside = story && ctx.content_rect().width() >= both + 80.0;
        let modal = dialog("offer", if beside { both } else { WIDTH }).show(ctx, |ui| {
            shown.header(ui, p);
            // The buttons stay in sight in a small window.
            let most = (ctx.content_rect().height() - 220.0).max(120.0);
            let area = |name: &str| {
                egui::ScrollArea::vertical()
                    .id_salt(name)
                    .max_height(most)
                    .min_scrolled_height(most)
                    .auto_shrink([false, true])
            };
            if beside {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = STORY_GAP;
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.set_width(STORY_WIDTH);
                        area("story").show(ui, |ui| shown.story(ui, p));
                    });
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.set_width(WIDTH);
                        area("wants").show(ui, |ui| shown.body(ui, p));
                    });
                });
            } else {
                area("wants").show(ui, |ui| {
                    shown.body(ui, p);
                    if story {
                        shown.story(ui, p);
                    }
                });
            }
            if let Some(e) = &shown.error {
                ui.add_space(8.0);
                ui.label(RichText::new(e).color(p.danger));
            }
            let (go, stay) = shown.buttons();
            answers(ui, |ui| {
                yes = filled(ui, p, &go, p.accent);
                no = plain(ui, p, &stay);
            });
        });
        if no || modal.should_close() {
            return;
        }
        if !(yes && self.put_in_place(&mut shown, running)) {
            self.open = Some(Open::Offer(shown));
        }
    }

    fn login_dialog(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        id: &'static str,
        name: &'static str,
        mut forms: Vec<Form>,
    ) {
        let (mut save, mut close, mut forget) = (false, false, false);
        let any = forms
            .iter()
            .any(|f| self.logins.address(id, &f.login.key).is_some());
        let modal = dialog("login", WIDTH).show(ctx, |ui| {
            title_line(ui, p, &format!("{name} login"));
            for f in &mut forms {
                section(ui);
                f.ui(ui, p);
            }
            answers(ui, |ui| {
                save = filled(ui, p, "Save", p.accent);
                close = plain(ui, p, "Cancel");
                if any {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        forget = theme::text_button(ui, "Forget it", p.size.body, Tone::Danger)
                            .on_hover_text("hubba forgets the address and the key")
                            .clicked();
                    });
                }
            });
        });
        if forget {
            for f in &forms {
                self.logins.remove(id, &f.login.key);
            }
        } else if save {
            // With several, the ones left empty can wait.
            let one = forms.len() == 1;
            let mut fine = true;
            for f in forms.iter_mut().filter(|f| one || !f.untouched()) {
                fine &= f.save(id, &mut self.logins);
            }
            if !fine {
                self.open = Some(Open::Login { id, name, forms });
            }
        } else if !close && !modal.should_close() {
            self.open = Some(Open::Login { id, name, forms });
        }
    }

    fn remove_dialog(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        id: &'static str,
        name: &'static str,
        mut error: Option<String>,
    ) {
        let (mut yes, mut no) = (false, false);
        let modal = dialog("remove", WIDTH).show(ctx, |ui| {
            title_line(ui, p, &format!("Remove {name}?"));
            ui.label(
                RichText::new("hubba forgets its login and what it was allowed to do.")
                    .color(p.text),
            );
            note(
                ui,
                p,
                "What it saved is put aside in hubba's data folder, not deleted.",
            );
            if let Some(e) = &error {
                ui.label(RichText::new(e).color(p.danger));
            }
            answers(ui, |ui| {
                yes = filled(ui, p, "Remove", p.danger);
                no = plain(ui, p, "Cancel");
            });
        });
        if no || modal.should_close() {
            return;
        }
        if yes {
            error = install::remove(id, self.ctx.data_dir()).err();
            if error.is_none() {
                self.newer.remove(id);
                self.ctx.request_repaint();
                return;
            }
        }
        self.open = Some(Open::Remove { id, name, error });
    }
}

fn name_of<'a>(id: &'a str, running: &[(&str, &'a str)]) -> &'a str {
    let found = running.iter().find(|(i, _)| *i == id);
    found.map_or(id, |(_, name)| name)
}

impl Shown {
    /// The addresses for web pages that are asked about here.
    fn web(&self) -> &[WebAddress] {
        match &self.update {
            Some((_, changes)) => &changes.web,
            None => self.offer.plugin().declared_web(),
        }
    }

    fn is_file(&self) -> bool {
        self.offer.release().is_none()
    }

    /// An update from GitHub that wants nothing the installed version doesn't have.
    fn nothing_to_ask(&self) -> bool {
        !self.is_file() && self.wants_nothing_new()
    }

    fn wants_nothing_new(&self) -> bool {
        self.update.as_ref().is_some_and(|(_, changes)| {
            changes.hosts.is_empty()
                && changes.web.is_empty()
                && changes.logins.is_empty()
                && !changes.new_owner
                // Only the AI reads those, and it isn't let in.
                && (changes.tools.is_empty() || !self.ai)
        })
    }

    fn buttons(&self) -> (String, String) {
        match &self.update {
            None => ("Install".into(), "Cancel".into()),
            Some(_) if self.is_file() && self.wants_nothing_new() => {
                ("Update".into(), "Cancel".into())
            }
            Some(_) if self.is_file() => ("Allow and update".into(), "Cancel".into()),
            Some((have, _)) => (
                "Allow and update".into(),
                format!("Keep {}", number(&have.version)),
            ),
        }
    }

    fn header(&self, ui: &mut Ui, p: &Palette) {
        let plugin = self.offer.plugin();
        let link = |ui: &mut Ui, text: &str, to: String| {
            ui.hyperlink_to(RichText::new(text).size(p.size.note).color(p.accent), &to)
                .on_hover_text(to);
        };
        ui.horizontal(|ui| {
            Frame::new()
                .fill(p.chip)
                .corner_radius(p.corner.card)
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(38.0, 38.0),
                        Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            let icon = RichText::new(plugin.icon()).size(p.size.section);
                            ui.label(icon.color(p.accent));
                        },
                    );
                });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let title = match self.update {
                    Some(_) => format!("Update {}?", plugin.name()),
                    None => plugin.name().to_owned(),
                };
                title_line(ui, p, &title);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let release = match &self.offer.source {
                        Source::GitHub(release) => release,
                        Source::File(name) => {
                            note(ui, p, &format!("From the file {name}"));
                            return;
                        }
                    };
                    let owner = release.repo.name.split('/').next().unwrap_or_default();
                    let version = number(&release.version);
                    if let Some((have, _)) = &self.update {
                        let have = number(&have.version);
                        note(ui, p, &format!("{have} to {version} · "));
                        let news = format!("{}/releases", page(&release.repo));
                        link(ui, "What's new", news);
                    } else {
                        note(ui, p, &format!("Version {version} · by "));
                        link(ui, owner, page(&release.repo));
                        note(ui, p, " on GitHub");
                    }
                });
            });
        });
        if self.update.is_none() && !plugin.description().is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(plugin.description()).color(p.text));
        }
    }

    /// What it is for, by whoever made it.
    fn story(&mut self, ui: &mut Ui, p: &Palette) {
        section(ui);
        heading(ui, p, "In its maker's words");
        self.story.ui(ui, p);
        if let Some(release) = self.offer.release() {
            let to = format!("{}#readme", page(&release.repo));
            let more = RichText::new("Read more on GitHub").size(p.size.note);
            ui.hyperlink_to(more.color(p.accent), to);
        }
    }

    fn body(&mut self, ui: &mut Ui, p: &Palette) {
        let plugin = self.offer.plugin();
        if self.is_file() {
            section(ui);
            if let Some(repo) = &self.instead_of {
                ui.label(
                    RichText::new(format!(
                        "⚠ This takes the place of the one from github.com/{repo}, which then no \
                         longer updates from there."
                    ))
                    .color(p.warning),
                );
            }
            ui.label(
                RichText::new(if self.installed {
                    "The saved data and the login are kept. hubba can't check who made this \
                     file, so only go on if you trust where you got it."
                } else {
                    "hubba can't check who made this file, so only install it if you trust \
                     where you got it."
                })
                .color(p.text),
            );
            note(
                ui,
                p,
                "It won't update by itself. When there is a newer file, add that one the same way.",
            );
        } else if self.own_file {
            section(ui);
            ui.label(
                RichText::new(format!(
                    "This takes the place of your own file {}.wasm. Its data is kept.",
                    plugin.id()
                ))
                .color(p.warning),
            );
        }
        if let Some((_, changes)) = &self.update {
            if changes.new_owner {
                section(ui);
                ui.label(
                    RichText::new(
                        "⚠ The project has a new owner on GitHub since you installed it.",
                    )
                    .color(p.warning),
                );
            }
        }
        for f in &mut self.forms {
            section(ui);
            f.ui(ui, p);
        }
        if self.update.is_none() && !self.forms.is_empty() {
            note(ui, p, "You can also do this later.");
        }
        let (hosts, title) = match &self.update {
            Some((_, changes)) => (&changes.hosts[..], "It now also wants to reach"),
            None if self.forms.is_empty() => (plugin.declared_hosts(), "It can reach"),
            None => (plugin.declared_hosts(), "It can also reach"),
        };
        if !hosts.is_empty() {
            section(ui);
            heading(ui, p, title);
            for host in hosts {
                ui.label(RichText::new(host).color(p.text));
            }
        }
        let web = self.web();
        if !web.is_empty() {
            section(ui);
            let title = match self.update {
                Some(_) => "It now also wants to show web pages from",
                None => "It can show web pages from",
            };
            heading(ui, p, title);
            for w in web {
                ui.label(RichText::new(w.name(plugin.logins())).color(p.text));
                if let Some(also) = w.also_text() {
                    note(ui, p, &also);
                }
            }
            note(ui, p, "It can't see what is on them or how you sign in.");
        }
        let nothing = hosts.is_empty() && web.is_empty();
        if self.update.is_some() {
            if self.is_file() {
                self.as_before(ui, p);
            } else {
                note(ui, p, "The rest is the same as before.");
            }
        } else {
            if nothing {
                section(ui);
            }
            let only = if nothing && self.forms.is_empty() {
                "It can't use the network, and it"
            } else {
                "Nothing else. It"
            };
            let rest = "can't see your files, programs or other plugins.";
            note(ui, p, &format!("{only} {rest}"));
        }
        self.ai_part(ui, p);
    }

    /// For a file on top of another: what it wants that the other one wanted too. It may be
    /// from someone else, so they see all of it.
    fn as_before(&self, ui: &mut Ui, p: &Palette) {
        let Some((_, new)) = &self.update else { return };
        let plugin = self.offer.plugin();
        let logins = plugin.logins().iter().map(|l| &l.name);
        let logins = logins.filter(|n| !new.logins.contains(n));
        let hosts = plugin.declared_hosts().iter();
        let hosts = hosts.filter(|h| !new.hosts.contains(h)).cloned();
        let web = plugin.declared_web().iter();
        let web = web.filter(|w| !new.web.contains(w));
        let all: Vec<String> = logins
            .map(|n| format!("Your {n}"))
            .chain(hosts)
            .chain(web.map(|w| format!("Web pages: {}", w.name(plugin.logins()))))
            .collect();
        let nothing_new = new.hosts.is_empty() && new.web.is_empty() && new.logins.is_empty();
        section(ui);
        if all.is_empty() {
            let text = if nothing_new {
                "It can't use the network, as before."
            } else {
                "Nothing else."
            };
            note(ui, p, text);
        } else {
            heading(ui, p, "It can reach, as before");
            for one in all {
                ui.label(RichText::new(one).color(p.text));
            }
        }
        note(ui, p, "It can't see your files, programs or other plugins.");
    }

    fn ai_part(&mut self, ui: &mut Ui, p: &Palette) {
        let tools = self.offer.plugin().tools();
        let text = match &self.update {
            // Only worth asking about if the AI reads them.
            Some((_, changes)) if self.ai && !changes.tools.is_empty() => format!(
                "What it offers your AI is new or has changed: {}.",
                changes.tools.join(", ")
            ),
            Some(_) => return,
            None if tools.is_empty() => return,
            None => "Off until you say yes. You can change it later.".to_owned(),
        };
        section(ui);
        ui.horizontal(|ui| {
            theme::toggle(ui, &mut self.ai);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new("Let my AI use it").color(p.text));
                note(ui, p, &text);
                let n = tools.len();
                let see = match n {
                    1 => "See the 1 thing it can do with it".to_owned(),
                    n => format!("See the {n} things it can do with it"),
                };
                egui::CollapsingHeader::new(RichText::new(see).size(p.size.note).color(p.muted))
                    .show(ui, |ui| {
                        for t in &tools {
                            ui.label(RichText::new(&t.name).size(p.size.note).monospace());
                            note(ui, p, &t.description);
                        }
                    });
            });
        });
    }
}

impl Shelf {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.pictures.is_empty() && self.new.is_empty()
    }

    fn ui(&mut self, ui: &mut Ui, p: &Palette) {
        for img in std::mem::take(&mut self.new) {
            let options = egui::TextureOptions::LINEAR;
            self.pictures
                .push(ui.ctx().load_texture("readme", img, options));
        }
        let fit = |t: &egui::TextureHandle, w: f32, h: f32| {
            let corner = p.corner.button;
            egui::Image::from_texture(t)
                .max_size(egui::vec2(w, h))
                .corner_radius(corner)
        };
        if let Some(t) = self.pictures.get(self.at) {
            ui.add(fit(t, ui.available_width(), 230.0));
        }
        if self.pictures.len() > 1 {
            ui.horizontal(|ui| {
                for (i, t) in self.pictures.iter().enumerate() {
                    let small = egui::Button::image(fit(t, 72.0, 44.0)).selected(i == self.at);
                    if pointed(ui.add(small))
                        .on_hover_text("Show this picture")
                        .clicked()
                    {
                        self.at = i;
                    }
                }
            });
        }
        if !self.pictures.is_empty() {
            ui.add_space(4.0);
        }
        for t in &self.text {
            ui.label(RichText::new(t).color(p.text));
        }
    }
}

fn dialog(name: &str, width: f32) -> theme::Dialog {
    theme::Dialog::new(("hubba-plugins", name), width)
}

fn title_line(ui: &mut Ui, p: &Palette, text: &str) {
    let text = RichText::new(text).size(p.size.question);
    ui.label(text.title(p).color(p.text));
}

fn heading(ui: &mut Ui, p: &Palette, text: &str) {
    theme::section_label(ui, p, text);
}

fn note(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(p.size.note).color(p.muted));
}

fn section(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
}

/// The row of buttons at the bottom, from the right.
fn answers(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(14.0);
    theme::answers(ui, add);
}

/// Where to get a plugin from, picked in [`add_button`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Add {
    /// [`Manager::add`]
    GitHub,
    /// [`Manager::add_file`]
    File,
}

/// "+ Add" and its menu, for beside the list's title.
pub fn add_button(ui: &mut Ui, p: &Palette) -> Option<Add> {
    let b = pointed(ui.add(egui::Button::new("+ Add ▾").corner_radius(p.corner.button)));
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "+ Add"));
    let menu = egui::Popup::menu(&b).show(|ui| {
        ui.set_min_width(150.0);
        if ui.button("From GitHub…").clicked() {
            return Some(Add::GitHub);
        }
        let file = ui.button("From a file…").on_hover_text(
            "A .wasm file that you or your AI built, or that you got from someone. You can also \
             drop it on the window.",
        );
        file.clicked().then_some(Add::File)
    });
    menu.and_then(|m| m.inner)
}

/// A button at the right end of a setting.
fn at_right(ui: &mut Ui, p: &Palette, text: &str) -> bool {
    let layout = Layout::right_to_left(Align::Center);
    ui.with_layout(layout, |ui| plain(ui, p, text)).inner
}

fn pointed(r: egui::Response) -> egui::Response {
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn filled(ui: &mut Ui, p: &Palette, text: &str, fill: egui::Color32) -> bool {
    let b = egui::Button::new(RichText::new(text).color(p.on_accent(ui.is_enabled())))
        .filled(p, fill)
        .corner_radius(p.corner.button);
    pointed(ui.add(b)).clicked()
}

fn plain(ui: &mut Ui, p: &Palette, text: &str) -> bool {
    pointed(ui.add(egui::Button::new(text).corner_radius(p.corner.button))).clicked()
}
