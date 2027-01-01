//! # hubba-wasm: your own plugins
//!
//! hubba's built-in plugins (Tasks, Devices) are compiled into the app. Your own plugins
//! are WebAssembly files in the `my-plugins` folder of the data folder instead, so an
//! update of hubba never removes them. Write one in Rust with the `hubba-plugin` crate
//! (see `examples/plugins/`), or in any language that follows
//! `crates/hubba-plugin/ABI.md`.
//!
//! Each file runs in its own sandbox (wasmi, an interpreter: ~0.1 MB of memory per plugin,
//! no compiler in the app). A plugin that crashes, loops forever or uses too much memory
//! is stopped and started fresh on its next use; the rest of hubba keeps running.
//!
//! [`WasmPlugin`] wraps one file as an ordinary [`Plugin`], so the window, the search bar
//! and the MCP server treat it exactly like a built-in plugin.

mod clean;
mod from_file;
pub mod github;
mod http;
pub mod install;
mod limits;
pub mod login;
pub mod manage;
pub mod permissions;
mod readme;
mod runtime;
pub mod suggest;
mod ui;
pub mod web;
mod ws;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::Read as _;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use hubba_core::egui::{self, RichText};
use hubba_core::serde_json::{self, json, Value};
use hubba_core::theme::{self, FilledButton, ThemedText};
use hubba_core::{
    NavStatus, Plugin, PluginContext, SearchAction, SearchItem, ToolResult, ToolSpec,
};
use serde::Deserialize;
use wasmi::Module;

use limits::{FUEL_TOOL, FUEL_WINDOW};
use login::{Login, Logins};
use runtime::{Fail, Host, Instance};

pub use runtime::SUPPORTED_API;

/// The folder in the data folder that holds plugin files (`*.wasm`).
pub const FOLDER: &str = "my-plugins";

/// Where plugin files go for this data folder.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// Is it called `….wasm`?
pub fn is_plugin_file(file: &Path) -> bool {
    file.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("wasm"))
}

/// A fingerprint of the plugin files and the list of installed ones (names, sizes, change
/// times): changes whenever a file is added, replaced or removed. A handful of `stat` calls.
pub fn stamp(data_dir: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut entries: Vec<(std::ffi::OsString, u64, Option<std::time::SystemTime>)> =
        std::fs::read_dir(folder(data_dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                is_plugin_file(Path::new(&e.file_name())) || e.file_name() == "installed.json"
            })
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((e.file_name(), m.len(), m.modified().ok()))
            })
            .collect();
    entries.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    entries.hash(&mut h);
    h.finish()
}

/// A plugin file that could not be started, and why.
#[derive(Clone, Debug)]
pub struct LoadError {
    pub file: PathBuf,
    pub error: String,
}

/// Load every `*.wasm` file in [`folder`]. `taken` are the built-in plugins' ids. A file
/// that wants an id already in use, or one that could be mistaken for it, is not started.
///
/// An id is a plugin's saved data, its permissions and its tools' names, so who gets it
/// matters: `lamps.wasm` (what hubba names it when installing) goes before any other file
/// that says it is `lamps`.
pub fn load_all(ctx: &PluginContext, taken: &[&str]) -> (Vec<WasmPlugin>, Vec<LoadError>) {
    let dir = folder(ctx.data_dir());
    if ctx.background_services() {
        // So people find where plugin files go (only the window creates it).
        let _ = std::fs::create_dir_all(&dir);
        web::finish_forgetting(ctx.data_dir());
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_plugin_file(p))
        .collect();
    files.sort();
    let (mut loaded, mut errors) = (Vec::new(), Vec::new());
    let installed = install::installed(ctx.data_dir());
    for file in files {
        let known = |mut p: WasmPlugin| {
            if let Some(i) = installed.get(p.id) {
                i.check(p.id, &file, &p.sha256)?;
                p.from = Some(if i.is_from_file() {
                    "a file on this computer"
                } else {
                    intern(&format!("github.com/{}", i.repo.name))
                });
            }
            Ok(p)
        };
        match WasmPlugin::load(&file, ctx).and_then(known) {
            Ok(p) => loaded.push(p),
            Err(error) => errors.push(LoadError { file, error }),
        }
    }
    let named_after_its_id = |p: &WasmPlugin| p.file.file_stem().is_some_and(|s| s == p.id);
    loaded.sort_by_key(|p| !named_after_its_id(p));
    let mut plugins: Vec<WasmPlugin> = Vec::new();
    for p in loaded {
        let own = plugins.iter().map(|o| (o.id, o.name));
        let built_in = taken.iter().map(|id| (*id, *id));
        match in_the_way(p.id, p.name, built_in.chain(own)) {
            Some(error) => errors.push(LoadError {
                file: p.file,
                error,
            }),
            None => plugins.push(p),
        }
    }
    plugins.sort_by(|a, b| a.file.cmp(&b.file));
    (plugins, errors)
}

/// Names of hubba's own pages: a plugin called "Settings" would be taken for them.
const HUBBAS_NAMES: [&str; 5] = ["hubba", "settings", "files", "networks", "search"];

/// Why a plugin can't have this id and name next to `others` (id and name of each).
///
/// Tools are called `<id>_<tool>`, so with a plugin `lamps`, one called `lamps_all` could
/// answer for the tool `all_off` of the first.
pub fn in_the_way<'a>(
    id: &str,
    name: &str,
    others: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let starts = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.starts_with('_'))
    };
    if id == "hubba" || starts(id, "hubba") {
        return Some(format!("the id `{id}` is hubba's own"));
    }
    let lower = name.to_lowercase();
    if HUBBAS_NAMES.contains(&lower.as_str()) {
        return Some(format!("the name \"{name}\" is hubba's own"));
    }
    for (other_id, other_name) in others {
        if id == other_id {
            return Some(format!("another plugin already uses the id `{id}`"));
        }
        if starts(id, other_id) || starts(other_id, id) {
            return Some(format!(
                "its id `{id}` is too close to the plugin `{other_id}`: \
                 their tools' names could be mixed up"
            ));
        }
        if lower == other_name.to_lowercase() {
            return Some(format!("another plugin is already called \"{name}\""));
        }
    }
    None
}

/// Shown when a plugin wants to reach a host over `http://` (T-153).
const HTTP_WARNING: &str = "Not encrypted (http://). Anyone on the same network can read and change what is sent, also passwords and keys. Only allow it on a network you trust.";

/// What the plugin says about itself (`info`, see ABI.md).
#[derive(Deserialize, Default)]
#[serde(default)]
struct Info {
    id: String,
    name: String,
    icon: String,
    description: String,
    guide: String,
    has_settings: bool,
    settings_title: String,
    /// Hosts the plugin wants to reach (each needs the user's yes).
    net: Vec<String>,
    /// The user's own servers it wants to use (each needs their address and key).
    logins: Vec<Login>,
    /// Addresses it wants to show web pages from (each needs the user's yes).
    web: Vec<web::WebAddress>,
}

/// The [`Plugin`] trait hands out `&'static str`s. Plugin files are loaded at runtime, so
/// their texts are kept once for the life of the process (the same text is stored once,
/// however often a plugin is reloaded).
fn intern(s: &str) -> &'static str {
    static TEXTS: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut texts = TEXTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let texts = texts.get_or_insert_with(HashSet::new);
    if let Some(s) = texts.get(s) {
        return s;
    }
    let s: &'static str = Box::leak(s.to_owned().into_boxed_str());
    texts.insert(s);
    s
}

/// What is in a plugin file, unless it is too big to be one.
fn read_file(file: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(limits::PLUGIN_FILE + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("can't read it: {e}"))?;
    if limits::units(bytes.len()) > limits::PLUGIN_FILE {
        return Err(format!(
            "the file is larger than {} MB",
            limits::PLUGIN_FILE >> 20
        ));
    }
    Ok(bytes)
}

fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[derive(Default)]
struct State {
    /// `None` after a crash: started again on the next call.
    instance: Option<Instance>,
    /// Why it stopped last time (shown on its page until it works again).
    crashed: Option<String>,
    /// Frames in a row that took far too long to draw.
    slow_frames: u32,
}

/// Work a plugin may do on its own in the background (`refresh`, once a second), in fuel:
/// a few percent of one processor core, saved up for bigger jobs now and then. Over that,
/// it is refreshed less often, so a plugin can't quietly use the computer for something
/// else (mining, say).
struct Background {
    left: u64,
    at: Instant,
}

impl Background {
    const PER_SECOND: f64 = 30_000_000.0;
    const MOST: u64 = 1_500_000_000;

    fn new() -> Self {
        Self {
            left: Self::MOST,
            at: Instant::now(),
        }
    }

    /// What it may use now, after what came back since last time.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positive, and capped right after"
    )]
    fn left(&mut self) -> u64 {
        let back = self.at.elapsed().as_secs_f64() * Self::PER_SECOND;
        self.at = Instant::now();
        self.left = self.left.saturating_add(back as u64).min(Self::MOST);
        self.left
    }
}

/// A frame that uses this much of its limit takes about half a second.
const SLOW_FRAME: u64 = FUEL_WINDOW / 2;
/// So many of those in a row and the plugin is stopped.
const SLOW_FRAMES: u32 = 20;

/// One plugin file, running.
pub struct WasmPlugin {
    file: PathBuf,
    /// Of the file.
    sha256: String,
    /// Where it was installed from ("github.com/…", "a file on this computer"); `None` for a
    /// file the user put in the folder themselves.
    from: Option<&'static str>,
    module: Module,
    ctx: PluginContext,
    /// The running instance and its last crash. A `RefCell` because the [`Plugin`] trait
    /// asks for some answers (`tools`, `search_items`) through `&self`, and every answer
    /// needs a call into the plugin. A plugin is only used from one thread.
    state: RefCell<State>,
    /// Its tools, as the file itself says (see [`runtime::Host::sealed`]).
    tools: Vec<ToolSpec>,
    background: RefCell<Background>,
    /// Refreshes left out because it used too much.
    skipped: Cell<u64>,
    /// Work allowed per tool call (see [`WasmPlugin::set_tool_fuel`]).
    tool_fuel: u64,
    /// Hosts it may ask to reach (`info.net`).
    net: Vec<String>,
    /// Logins it asks the user for (`info.logins`).
    logins: Vec<Login>,
    /// Addresses it may ask to show web pages from (`info.web`).
    web: Vec<web::WebAddress>,
    /// What the user had given for them when it started.
    given: RefCell<Vec<Option<login::Given>>>,
    /// The user's network decisions, opened on first use (only plugins with `net`).
    permissions: RefCell<Option<permissions::Permissions>>,
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    description: &'static str,
    guide: &'static str,
    has_settings: bool,
    settings_title: &'static str,
}

impl WasmPlugin {
    /// Read and check one plugin file. (Which one to trust with its id is up to
    /// [`load_all`].) It is asked who it is and what tools it has, sealed
    /// off from everything; it only starts for real when it's first used.
    pub fn load(file: &Path, ctx: &PluginContext) -> Result<Self, String> {
        Self::read(&read_file(file)?, file, ctx)
    }

    /// The same for a file already in memory.
    pub(crate) fn read(bytes: &[u8], file: &Path, ctx: &PluginContext) -> Result<Self, String> {
        // hubba must start even if a file finds a bug in the engine.
        std::panic::catch_unwind(AssertUnwindSafe(|| Self::describe(bytes, file, ctx)))
            .unwrap_or_else(|_| Err("hubba could not read this file".into()))
    }

    fn describe(bytes: &[u8], file: &Path, ctx: &PluginContext) -> Result<Self, String> {
        // The engine would answer with a list of bytes.
        if !bytes.starts_with(b"\0asm") {
            return Err("not a WebAssembly file: something else is in it".into());
        }
        let module = Module::new(runtime::engine(), bytes)
            .map_err(|e| format!("not a valid WebAssembly file: {e}"))?;
        let mut host = Host::new(ctx.clone());
        host.sealed = true;
        let mut sealed = Instance::start(&module, host)?;
        let info = sealed
            .request(&json!({"method": "info"}), FUEL_WINDOW)
            .map_err(|e| match e {
                Fail::Answer(e) | Fail::Crash(e) => format!("`info` failed: {e}"),
            })?;
        let info: Info =
            serde_json::from_value(info).map_err(|e| format!("`info` is not valid: {e}"))?;
        if !valid_id(&info.id) || runtime::device_name(&info.id) {
            return Err(format!(
                "id {:?} must be 1-32 characters a-z, 0-9 or _, starting with a letter",
                clean::line(&info.id, 40)
            ));
        }
        let name = clean::line(&info.name, 40);
        if name.is_empty() {
            return Err("`info` has no name".into());
        }
        sealed.store.data_mut().id.clone_from(&info.id);
        let tools = sealed.request(&json!({"method": "tools"}), FUEL_WINDOW);
        let tools = match tools {
            Ok(t) => read_tools(t),
            Err(Fail::Answer(e) | Fail::Crash(e)) => {
                eprintln!("hubba plugin {}: `tools` failed: {e}", info.id);
                Vec::new()
            }
        };
        let mut net: Vec<String> = Vec::new();
        for host in &info.net {
            let host = host.trim().to_ascii_lowercase();
            if !http::valid_host(&host) {
                eprintln!(
                    "hubba plugin {}: {:?} in `net` is not a host name",
                    info.id,
                    clean::line(&host, 80)
                );
            } else if !net.contains(&host) && net.len() < MAX_HOSTS {
                net.push(host);
            }
        }
        let (logins, wrong) = login::read(info.logins);
        for why in wrong {
            eprintln!("hubba plugin {}: {why}", info.id);
        }
        let (web, wrong) = web::read(info.web, &logins);
        for why in wrong {
            eprintln!("hubba plugin {}: {why}", info.id);
        }
        let title = clean::line(&info.settings_title, 40);
        let icon = clean::line(&info.icon, 8);
        Ok(Self {
            file: file.to_owned(),
            sha256: github::sha256(bytes),
            from: None,
            module,
            ctx: ctx.clone(),
            state: RefCell::default(),
            tools,
            background: RefCell::new(Background::new()),
            skipped: Cell::new(0),
            tool_fuel: FUEL_TOOL,
            net,
            logins,
            web,
            given: RefCell::default(),
            permissions: RefCell::new(None),
            id: intern(&info.id),
            icon: intern(if icon.is_empty() { "•" } else { &icon }),
            description: intern(&clean::line(&info.description, 300)),
            guide: intern(&clean::text(&info.guide, 8000)),
            has_settings: info.has_settings,
            settings_title: intern(if title.is_empty() { &name } else { &title }),
            name: intern(&name),
        })
    }

    /// How much work one tool call may do before it is stopped (about one unit per
    /// instruction; the default allows a few seconds).
    pub fn set_tool_fuel(&mut self, fuel: u64) {
        self.tool_fuel = fuel;
    }

    /// What the plugin tried to reach that the user hasn't allowed or refused yet:
    /// hosts, or "http://<host>" for one it wants to reach without encryption.
    pub fn asked_hosts(&self) -> Vec<String> {
        self.reported(|h| h.asked.iter().cloned().collect())
    }

    /// Hosts the plugin may ask to reach (`net` in its `info`).
    pub fn declared_hosts(&self) -> &[String] {
        &self.net
    }

    /// What the user decided for this plugin's network access.
    pub fn network_decisions(&self) -> permissions::PluginDecisions {
        self.with_permissions(|p| p.of(self.id))
    }

    /// Declared hosts the user hasn't allowed or refused yet: the page asks about them.
    /// "http://<host>" when the plugin wants to reach it without encryption.
    pub fn undecided_hosts(&self) -> Vec<String> {
        if self.net.is_empty() {
            return Vec::new();
        }
        let decided = self.network_decisions();
        self.net
            .iter()
            .filter_map(|h| decided.question(h))
            .collect()
    }

    /// The user's answer: may this plugin reach `host` ("http://<host>": also without
    /// encryption)? Only hosts it declared count. The plugin gets a `refresh` afterwards,
    /// so it can try again right away.
    pub fn allow_host(&self, host: &str, allow: bool) {
        let host = host.trim().to_ascii_lowercase();
        let bare = host.strip_prefix("http://").unwrap_or(&host);
        if !self.net.iter().any(|h| h == bare) {
            return;
        }
        self.with_permissions(|p| p.decide(self.id, &host, allow));
        if let Some(i) = self.state.borrow_mut().instance.as_mut() {
            let running = i.store.data_mut();
            running.asked.remove(&host);
            running.asked.remove(bare);
        }
        self.access_changed();
    }

    /// The user allowed or took back something: connections that go against it are closed,
    /// and the plugin can try again right away.
    fn access_changed(&self) {
        if let Some(i) = self.state.borrow_mut().instance.as_mut() {
            i.store.data_mut().check_sockets();
        }
        self.send(&json!({"method": "refresh"}), FUEL_WINDOW);
        self.ctx.request_repaint();
    }

    /// The user's own servers the plugin wants to use (`logins` in its `info`).
    pub fn logins(&self) -> &[Login] {
        &self.logins
    }

    /// The logins the user hasn't given yet.
    pub fn missing_logins(&self) -> Vec<&Login> {
        if self.logins.is_empty() {
            return Vec::new();
        }
        let mut given = Logins::open(self.ctx.data_dir());
        self.logins
            .iter()
            .filter(|l| given.given(self.id, l).is_none())
            .collect()
    }

    /// The address the user gave for a login. (There is nothing that gives back the key.)
    pub fn login_address(&self, key: &str) -> Option<String> {
        Logins::open(self.ctx.data_dir()).address(self.id, key)
    }

    /// The user typed the address and key for a login. An empty `secret` keeps the key
    /// there is, if the address still leads to the same server.
    pub fn log_in(&self, key: &str, address: &str, secret: &str) -> Result<(), String> {
        let login = self.logins.iter().find(|l| l.key == key);
        let login = login.ok_or_else(|| format!("there is no login {key:?}"))?;
        Logins::open(self.ctx.data_dir()).set(self.id, login, address, secret)?;
        self.notice_logins();
        self.access_changed();
        Ok(())
    }

    /// Forget the address and key of a login.
    pub fn log_out(&self, key: &str) {
        Logins::open(self.ctx.data_dir()).remove(self.id, key);
        self.notice_logins();
        self.access_changed();
    }

    /// With another login it starts over: it may still be waiting to try again, or have the
    /// lamps of another home in mind. What it saved stays. (The login may have been changed
    /// in another hubba: the window and `hubba mcp` each run the plugin.)
    fn notice_logins(&self) {
        if self.logins.is_empty() {
            return;
        }
        let mut all = Logins::open(self.ctx.data_dir());
        let now: Vec<_> = self.logins.iter().map(|l| all.given(self.id, l)).collect();
        if self.given.replace(now.clone()) != now {
            let mut state = self.state.borrow_mut();
            state.instance = None;
            state.crashed = None;
        }
    }

    fn with_permissions<R>(&self, f: impl FnOnce(&mut permissions::Permissions) -> R) -> R {
        let mut slot = self.permissions.borrow_mut();
        f(slot.get_or_insert_with(|| permissions::Permissions::open(self.ctx.data_dir())))
    }

    /// What the list in Settings needs to know about it.
    pub fn about(&self) -> manage::About {
        let installed = self.from.and_then(|_| {
            let mut all = install::installed(self.ctx.data_dir());
            all.remove(self.id)
        });
        manage::About::new(self, installed)
    }

    /// The file this plugin was loaded from.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// How often a `refresh` was left out because the plugin does too much on its own.
    pub fn skipped_refreshes(&self) -> u64 {
        self.skipped.get()
    }

    /// Why the plugin stopped working last time, if it did and hasn't worked since.
    pub fn crash(&self) -> Option<String> {
        self.state.borrow().crashed.clone()
    }

    /// Call the plugin, starting it again first if it crashed before. A crash is
    /// remembered (shown on its page) and the instance thrown away.
    fn call(&self, request: &Value, fuel: u64) -> Result<Value, Fail> {
        let mut state = self.state.borrow_mut();
        self.start(&mut state, fuel, request["method"] != "refresh")?;
        let result = state
            .instance
            .as_mut()
            .expect("started above")
            .request(request, fuel);
        match &result {
            Err(Fail::Crash(e)) => {
                eprintln!("hubba plugin {}: stopped: {e}", self.id);
                state.instance = None;
                state.crashed = Some(e.clone());
            }
            Ok(_) => state.crashed = None,
            Err(Fail::Answer(_)) => {}
        }
        result
    }

    /// Start it if it isn't running: on its first use, or after a crash. `refresh`: let it
    /// load its data, unless that is what comes next anyway.
    fn start(&self, state: &mut State, fuel: u64, refresh: bool) -> Result<(), Fail> {
        if state.instance.is_none() {
            // In the window a crashed plugin waits for "Start it again", so one that
            // crashes on every call can't keep restarting. Elsewhere (`hubba mcp`) the
            // next tool call starts it fresh.
            if self.ctx.background_services() {
                if let Some(e) = &state.crashed {
                    return Err(Fail::Crash(e.clone()));
                }
            }
            let mut host = Host::new(self.ctx.clone());
            self.id.clone_into(&mut host.id);
            self.sha256.clone_into(&mut host.build);
            host.net.clone_from(&self.net);
            host.logins.clone_from(&self.logins);
            host.web.clone_from(&self.web);
            let mut fresh = match Instance::start(&self.module, host) {
                Ok(i) => i,
                Err(e) => {
                    state.crashed = Some(e.clone());
                    return Err(Fail::Crash(e));
                }
            };
            if refresh {
                if let Err(Fail::Crash(e)) = fresh.request(&json!({"method": "refresh"}), fuel) {
                    state.crashed = Some(e.clone());
                    return Err(Fail::Crash(e));
                }
            }
            state.instance = Some(fresh);
        }
        Ok(())
    }

    /// Call and ignore the answer (crashes are still remembered).
    fn send(&self, request: &Value, fuel: u64) {
        let _ = self.call(request, fuel);
    }

    /// Read something the plugin reported (`set_*`), without calling it.
    fn reported<T: Default>(&self, f: impl FnOnce(&runtime::Host) -> T) -> T {
        self.state
            .borrow()
            .instance
            .as_ref()
            .map_or_else(T::default, |i| f(i.store.data()))
    }

    /// Start it again after a crash (the "Start it again" button).
    pub fn restart(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.instance = None;
            state.crashed = None;
        }
        self.send(&json!({"method": "refresh"}), FUEL_WINDOW);
    }

    /// Let the plugin draw its page (`"ui"`) or settings (`"settings_ui"`) into `ui`.
    /// `bottom`: where the visible page ends. Returns how many widgets it drew, or `None` if
    /// it isn't running.
    fn draw(&self, ui: &mut egui::Ui, method: &str, bottom: Option<f32>) -> Option<u32> {
        let mut state = self.state.borrow_mut();
        self.start(&mut state, FUEL_WINDOW, true).ok()?;
        let instance = state.instance.as_mut()?;
        instance.store.data().sockets.drawing();
        ui::begin(instance.store.data_mut(), ui, bottom);
        let result = instance.request(&json!({"method": method}), FUEL_WINDOW);
        let widgets = ui::end(instance.store.data_mut(), ui);
        let slow = instance.used(FUEL_WINDOW) > SLOW_FRAME;
        state.slow_frames = if slow { state.slow_frames + 1 } else { 0 };
        let result = match result {
            Ok(_) if state.slow_frames >= SLOW_FRAMES => {
                state.slow_frames = 0;
                Err(Fail::Crash("its page takes too long to draw".into()))
            }
            r => r,
        };
        if let Err(Fail::Crash(e)) = result {
            eprintln!("hubba plugin {}: stopped: {e}", self.id);
            state.instance = None;
            state.crashed = Some(e);
            ui.ctx().request_repaint();
            return None;
        }
        Some(widgets)
    }

    /// Shown when the plugin stopped working, instead of its page.
    fn crash_card(&self, ui: &mut egui::Ui, err: &str) {
        let p = theme::palette(ui.ctx());
        theme::card(&p, false).show(ui, |ui| {
            ui.label(
                RichText::new(format!("{} stopped working", self.name))
                    .size(p.size.section)
                    .title(&p),
            );
            ui.label(RichText::new(err).monospace().color(p.warning));
            ui.label(RichText::new("The rest of hubba is fine. Its data is safe.").color(p.muted));
            if ui
                .button("Start it again")
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.restart();
            }
        });
    }

    /// Says that the plugin waits for a login, above its page.
    fn login_card(&self, ui: &mut egui::Ui) {
        let missing = self.missing_logins();
        let Some(login) = missing.first() else {
            return;
        };
        let p = theme::palette(ui.ctx());
        theme::card(&p, false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("Log in to {}", login.name))
                    .size(p.size.group)
                    .title(&p),
            );
            ui.label(RichText::new(format!("{} needs it to work.", self.name)).color(p.muted));
            ui.add_space(6.0);
            let b = egui::Button::new(RichText::new("Log in…").color(p.on_fill).bold(&p));
            if ui
                .add(b.filled(&p, p.accent))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                manage::ask_to_log_in(ui.ctx(), self.id);
            }
        });
        ui.add_space(12.0);
    }

    /// Asks once per declared host the user hasn't answered yet, above the plugin's page.
    fn network_cards(&self, ui: &mut egui::Ui) {
        let hosts = self.undecided_hosts();
        if hosts.is_empty() {
            return;
        }
        let p = theme::palette(ui.ctx());
        for host in hosts {
            theme::card(&p, false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!("{} wants to reach {host}", self.name))
                        .size(p.size.group)
                        .title(&p),
                );
                if host.starts_with("http://") {
                    ui.label(RichText::new(HTTP_WARNING).color(p.warning));
                }
                let text = "It can only reach the addresses you allow.";
                ui.label(RichText::new(text).color(p.muted));
                web::change_later(ui, &p, self.id);
                ui.add_space(6.0);
                if let Some(answer) = web::allow_or_not(ui, &p) {
                    self.allow_host(&host, answer);
                }
            });
            ui.add_space(12.0);
        }
    }

    /// Settings: one switch per declared host (on = allowed).
    fn network_settings(&self, ui: &mut egui::Ui) {
        let p = theme::palette(ui.ctx());
        let decided = self.network_decisions();
        theme::section_label(ui, &p, "Network");
        let http = decided.wants_http.iter().filter(|h| self.net.contains(h));
        let entries = self.net.iter().cloned();
        for host in &entries
            .chain(http.map(|h| permissions::plain(h)))
            .collect::<Vec<_>>()
        {
            let plain = host.strip_prefix("http://");
            let mut on = decided.allowed_hosts.contains(host)
                && plain.is_none_or(|h| decided.allowed_hosts.iter().any(|a| a == h));
            ui.horizontal(|ui| {
                if theme::toggle(ui, &mut on).changed() {
                    self.allow_host(host, on);
                }
                ui.label(RichText::new(host).monospace());
                if plain.is_some() {
                    ui.label(RichText::new("not encrypted").small().color(p.warning))
                        .on_hover_text(HTTP_WARNING);
                }
                if !on && !decided.refused_hosts.contains(host) {
                    ui.label(RichText::new("not answered yet").small().color(p.muted));
                }
            });
        }
        ui.label(
            RichText::new(format!(
                "{} can only reach the addresses switched on.",
                self.name
            ))
            .small()
            .color(p.muted),
        );
    }

    /// The page of a plugin that draws none: what it is and which tools it offers.
    fn info_card(&self, ui: &mut egui::Ui) {
        let p = theme::palette(ui.ctx());
        let tools = self.tools();
        theme::card(&p, false).show(ui, |ui| {
            ui.label(
                RichText::new(format!("{} {}", self.icon, self.name))
                    .size(p.size.section)
                    .title(&p),
            );
            if !self.description.is_empty() {
                ui.label(self.description);
            }
            if !tools.is_empty() {
                ui.add_space(8.0);
                let open = self.open_to_ai();
                let title = if open {
                    "Tools your AI can use"
                } else {
                    "Tools for your AI"
                };
                theme::section_label(ui, &p, title);
                if !open {
                    let off = "Switched off. You can let your AI use them in Settings > Plugins.";
                    ui.label(RichText::new(off).color(p.muted));
                }
                for t in &tools {
                    ui.label(RichText::new(format!("{}_{}", self.id, t.name)).monospace());
                    ui.label(RichText::new(&t.description).color(p.muted));
                }
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(match self.from {
                    Some(from) => format!("From {from}"),
                    None => format!("Your plugin · {}", self.file.display()),
                })
                .small()
                .color(p.muted),
            );
        });
    }
}

impl Plugin for WasmPlugin {
    fn id(&self) -> &'static str {
        self.id
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn icon(&self) -> &'static str {
        self.icon
    }

    fn description(&self) -> &'static str {
        self.description
    }

    fn agent_guide(&self) -> &'static str {
        self.guide
    }

    fn made_by_others(&self) -> Option<&'static str> {
        self.from
    }

    fn open_to_ai(&self) -> bool {
        self.from.is_none() || self.with_permissions(|p| p.ai_may_use(self.id))
    }

    fn nav_status(&self) -> NavStatus {
        if self.state.borrow().crashed.is_some() {
            return NavStatus::Attention;
        }
        self.reported(|h| h.nav)
    }

    fn refresh(&mut self) {
        self.notice_logins();
        let window = self.ctx.background_services();
        if window && self.background.borrow_mut().left() < FUEL_WINDOW {
            self.skipped.set(self.skipped.get() + 1);
            return;
        }
        self.send(&json!({"method": "refresh"}), FUEL_WINDOW);
        if window {
            let used = match &self.state.borrow().instance {
                Some(i) => i.used(FUEL_WINDOW),
                None => FUEL_WINDOW,
            };
            let mut background = self.background.borrow_mut();
            background.left = background.left.saturating_sub(used);
        }
    }

    /// Told, and then really gone: nothing of it stays in memory.
    fn switched_off(&mut self) {
        if self.state.borrow().instance.is_some() {
            self.send(&json!({"method": "switched_off"}), FUEL_WINDOW);
        }
        *self.state.borrow_mut() = State::default();
    }

    fn search_items(&self) -> Vec<SearchItem> {
        let Ok(Value::Array(items)) = self.call(&json!({"method": "search_items"}), FUEL_WINDOW)
        else {
            return Vec::new();
        };
        items
            .into_iter()
            .take(MAX_SEARCH_ITEMS)
            .filter_map(|v| serde_json::from_value::<WireSearchItem>(v).ok())
            .map(|i| SearchItem {
                id: i.id,
                title: clean::line(&i.title, 300),
                subtitle: clean::line(&i.subtitle, 300),
                keywords: clean::line(&i.keywords, 2000),
                scopes: i.scopes.into_iter().take(20).collect(),
                codes: String::new(),
                waits: false,
            })
            .collect()
    }

    fn search_revision(&self) -> Option<u64> {
        self.reported(|h| h.search_revision)
    }

    fn open_item(&mut self, item_id: &str) {
        self.send(&json!({"method": "open_item", "id": item_id}), FUEL_WINDOW);
    }

    fn actions(&self, on_page: bool) -> Vec<SearchAction> {
        let request = json!({"method": "actions", "on_page": on_page});
        let Ok(Value::Array(actions)) = self.call(&request, FUEL_WINDOW) else {
            return Vec::new();
        };
        actions
            .into_iter()
            .take(MAX_ACTIONS)
            .filter_map(|v| serde_json::from_value::<WireAction>(v).ok())
            .map(|a| SearchAction {
                id: a.id,
                title: clean::line(&a.title, 100),
                keywords: clean::line(&a.keywords, 300),
                // `place` stays empty, so the plugin's name is shown: it can't look like
                // hubba's own.
                ..SearchAction::default()
            })
            .filter(|a| !a.title.is_empty())
            .collect()
    }

    fn run_action(&mut self, action_id: &str) {
        self.send(
            &json!({"method": "run_action", "id": action_id}),
            FUEL_WINDOW,
        );
    }

    fn go_home(&mut self) {
        self.send(&json!({"method": "go_home"}), FUEL_WINDOW);
    }

    fn location(&self) -> String {
        self.reported(|h| h.location.clone())
    }

    fn go_to_location(&mut self, location: &str) {
        self.send(
            &json!({"method": "go_to_location", "location": location}),
            FUEL_WINDOW,
        );
    }

    fn tools(&self) -> Vec<ToolSpec> {
        self.tools.clone()
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        let result = self.call(
            &json!({"method": "call_tool", "name": name, "args": args}),
            self.tool_fuel,
        );
        // Never say it's done when it only happened in this process's memory.
        let mut state = self.state.borrow_mut();
        let running = state.instance.as_mut().map(|i| i.store.data_mut());
        if let Some(why) = running.and_then(Host::take_unsaved) {
            return Err(format!(
                "this could not be saved ({why}): look at what is there now before you try again"
            ));
        }
        match result {
            Ok(v) => Ok(v),
            Err(Fail::Answer(e)) => Err(e),
            Err(Fail::Crash(e)) => Err(format!("the {} plugin stopped working: {e}", self.name)),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        const MARGIN: egui::Margin = egui::Margin::symmetric(24, 20);
        // What a plugin draws lies mostly loose on the page.
        let p = theme::palette(ui.ctx());
        ui.painter().add(p.calm_page(ui.clip_rect()));
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let bottom = ui.cursor().top() + height - f32::from(MARGIN.bottom);
                egui::Frame::new().inner_margin(MARGIN).show(ui, |ui| {
                    if let Some(err) = self.crash() {
                        self.crash_card(ui, &err);
                        return;
                    }
                    self.login_card(ui);
                    self.network_cards(ui);
                    self.web_cards(ui);
                    if self.draw(ui, "ui", Some(bottom)) == Some(0) {
                        self.info_card(ui);
                    }
                });
                hubba_core::focus::follow(ui);
            });
    }

    fn has_settings(&self) -> bool {
        self.has_settings || !self.net.is_empty() || !self.web.is_empty()
    }

    fn settings_title(&self) -> &'static str {
        self.settings_title
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        if !self.net.is_empty() {
            self.network_settings(ui);
            if self.has_settings || !self.web.is_empty() {
                ui.add_space(12.0);
            }
        }
        if !self.web.is_empty() {
            self.web_settings(ui);
            if self.has_settings {
                ui.add_space(12.0);
            }
        }
        if !self.has_settings {
            return;
        }
        if let Some(err) = self.crash() {
            let p = theme::palette(ui.ctx());
            ui.label(RichText::new(format!("It stopped working: {err}")).color(p.warning));
        } else {
            self.draw(ui, "settings_ui", None);
        }
    }
}

/// Most hosts a plugin can ask for, tools it can offer, and items it can add to a search.
const MAX_HOSTS: usize = 32;
const MAX_TOOLS: usize = 100;
const MAX_SEARCH_ITEMS: usize = 20_000;
/// Most things it can offer to do from the search bar.
const MAX_ACTIONS: usize = 50;
/// Longest `input_schema`, as JSON.
const MAX_SCHEMA: usize = 20_000;

/// A plugin's answer to `tools`. Its texts are read by every AI that connects.
fn read_tools(answer: Value) -> Vec<ToolSpec> {
    let Value::Array(tools) = answer else {
        return Vec::new();
    };
    let any = || json!({"type": "object", "properties": {}});
    tools
        .into_iter()
        .filter_map(|v| serde_json::from_value::<WireTool>(v).ok())
        .filter(|t| valid_id(&t.name))
        .take(MAX_TOOLS)
        .map(|t| ToolSpec {
            name: t.name,
            description: clean::text(&t.description, 2048),
            input_schema: t
                .input_schema
                .filter(|s| s.is_object() && s.to_string().len() <= MAX_SCHEMA)
                .map_or_else(any, clean::json),
        })
        .collect()
}

#[derive(Deserialize)]
struct WireTool {
    name: String,
    #[serde(default)]
    description: String,
    input_schema: Option<Value>,
}

#[derive(Deserialize)]
struct WireAction {
    id: String,
    title: String,
    #[serde(default)]
    keywords: String,
}

#[derive(Deserialize)]
struct WireSearchItem {
    id: String,
    title: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    keywords: String,
    #[serde(default)]
    scopes: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::{intern, valid_id};

    #[test]
    fn ids() {
        assert!(valid_id("weather"));
        assert!(valid_id("home_assistant2"));
        for bad in ["", "Weather", "2fast", "a-b", "a b", &"x".repeat(33)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn interned_texts_are_kept_once() {
        let a = intern(&String::from("Weather"));
        let b = intern(&String::from("Weather"));
        assert!(std::ptr::eq(a, b));
    }
}
