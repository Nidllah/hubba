//! One running plugin file: the wasmi store, the functions hubba gives it (`hubba.*`
//! imports, see `crates/hubba-plugin/ABI.md`) and how hubba calls it.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hubba_core::serde_json::value::RawValue;
use hubba_core::serde_json::{self, json, Value};
use hubba_core::storage::{is_set_aside, Held};
use hubba_core::{JsonStore, NavStatus, PluginContext};
use serde::{Deserialize, Serialize};
use wasmi::errors::{ErrorKind, LinkerError};
use wasmi::{Caller, Config, Engine, Extern, Linker, Memory, Module, Store, TrapCode, TypedFunc};

use crate::http::{Request, Target};
use crate::limits::{self, charge, cost, units, Limits, FUEL_WINDOW};
use crate::login::{self, Given, Login, Logins};
use crate::permissions::Permissions;
use crate::ws::Poll;

/// The ABI versions this hubba can run. Never drop one: old plugin files must keep working.
pub const SUPPORTED_API: std::ops::RangeInclusive<i32> = 1..=1;

/// How the reason ends when a plugin was made for a newer hubba than this one.
pub const TOO_OLD: &str = "update hubba";

/// Longest a tool call may wait for the network, all its requests together.
const WAIT: Duration = Duration::from_secs(120);

/// The time a [`Host::sealed`] plugin is told (2026-01-01): always the same.
const SEALED_NOW: i64 = 1_767_225_600_000;

/// A plugin's file as the text it is. hubba never looks inside, and a tree of JSON values
/// takes up to 40 times the memory.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Text(Box<RawValue>);

impl Default for Text {
    fn default() -> Self {
        Self(RawValue::NULL.to_owned())
    }
}

pub fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::default();
        config.consume_fuel(true);
        Engine::new(&config)
    })
}

/// Where a request or connection goes, and why it may.
#[derive(Clone)]
pub enum Place {
    /// A host from `info.net` the user allowed.
    Host(Target),
    /// The user's own server, as they gave it for this login.
    Login(Login, Given),
}

/// What hubba keeps for one plugin instance (the store's data).
pub struct Host {
    /// The plugin's id once known (`info`); stores can't be opened before.
    pub id: String,
    /// Which build of the plugin this is (the file's checksum).
    pub build: String,
    /// It is only being asked who it is and what tools it has (`info`, `tools`). It sees no
    /// files, clock or network then, so the answer depends on the file alone: what a person
    /// was shown before installing is what every AI is told later.
    pub sealed: bool,
    ctx: PluginContext,
    input: Vec<u8>,
    output: Vec<u8>,
    result: Vec<u8>,
    stores: HashMap<String, JsonStore<Text>>,
    /// Files it has saved since it was started (see [`Host::before_first_save`]).
    saved: HashSet<String>,
    /// Why a file it couldn't read was left as it is, with what it wanted to save dropped.
    not_replaced: Option<String>,
    /// Files nobody else can save now, and how many times the plugin asked for each. Let
    /// go of when the call ends, at the latest.
    held: HashMap<String, (Held, u32)>,
    /// Fuel put aside while it holds a file (see `store_hold`).
    put_aside: u64,
    /// How long it may still wait for others to finish saving in this call.
    turn_wait: Duration,
    limits: Limits,
    panic: Option<String>,
    /// Log lines it may still write in this call.
    log_lines: u32,
    /// How long it may still wait for the network in this call.
    wait: Duration,
    random: u64,
    pub location: String,
    pub nav: NavStatus,
    pub search_revision: Option<u64>,
    /// The page being drawn (see `ui.rs`).
    pub frame: crate::ui::FrameState,
    /// Hosts the plugin said it wants to reach (`info.net`).
    pub net: Vec<String>,
    /// Logins it asks the user for (`info.logins`).
    pub logins: Vec<Login>,
    /// Addresses it may show web pages from (`info.web`).
    pub web: Vec<crate::web::WebAddress>,
    /// What it tried to reach that the user hasn't decided on yet: hosts, or
    /// "http://<host>" for one it wants without encryption.
    pub asked: std::collections::BTreeSet<String>,
    permissions: Option<Permissions>,
    given: Option<Logins>,
    requests: crate::http::Requests,
    pub sockets: crate::ws::Sockets,
}

impl Host {
    pub fn new(ctx: PluginContext) -> Self {
        Self {
            id: String::new(),
            build: String::new(),
            sealed: false,
            ctx,
            input: Vec::new(),
            output: Vec::new(),
            result: Vec::new(),
            stores: HashMap::new(),
            saved: HashSet::new(),
            not_replaced: None,
            held: HashMap::new(),
            put_aside: 0,
            turn_wait: Duration::ZERO,
            limits: Limits::default(),
            panic: None,
            log_lines: 0,
            wait: Duration::ZERO,
            random: 0,
            location: String::new(),
            nav: NavStatus::Idle,
            search_revision: None,
            frame: crate::ui::FrameState::default(),
            net: Vec::new(),
            logins: Vec::new(),
            web: Vec::new(),
            asked: std::collections::BTreeSet::new(),
            permissions: None,
            given: None,
            requests: crate::http::Requests::default(),
            sockets: crate::ws::Sockets::default(),
        }
    }

    /// Check a request against what the plugin declared and the user decided, and give it
    /// the user's address and key if it is for one of the `logins`.
    fn check_request(&mut self, mut request: Request) -> Result<(Request, Place), Value> {
        if self.sealed {
            return Err(json!({"error": "no network while hubba asks for `info` or `tools`"}));
        }
        if let Some((key, path)) = login::split(request.url()) {
            let Some(login) = self.logins.iter().find(|l| l.key == key).cloned() else {
                return Err(json!({
                    "error": format!("{key:?} is not in this plugin's `logins` (in `info`)"),
                }));
            };
            let given = self.given(&login).ok_or_else(|| login::missing(&login))?;
            let (url, key) =
                login::fill(&login, &given, path).map_err(|e| json!({ "error": e }))?;
            request.log_in(url, key);
            return Ok((request, Place::Login(login, given)));
        }
        let Some(target) = crate::http::Target::of(request.url()) else {
            return Err(json!({"error": "only http:// and https:// URLs can be reached"}));
        };
        let host = &target.host;
        if !self.net.contains(host) {
            return Err(json!({
                "error": format!("{host} is not in this plugin's `net` list (in `info`)"),
            }));
        }
        self.allowed(&target)?;
        Ok((request, Place::Host(target)))
    }

    /// What the user gave for a login, as it is now.
    fn given(&mut self, login: &Login) -> Option<Given> {
        let data_dir = self.ctx.data_dir();
        self.given
            .get_or_insert_with(|| Logins::open(data_dir))
            .given(&self.id, login)
    }

    pub(crate) fn data_dir(&self) -> &std::path::Path {
        self.ctx.data_dir()
    }

    /// The address the user gave for one of the `logins`.
    pub(crate) fn login_address(&mut self, key: &str) -> Option<String> {
        let data_dir = self.ctx.data_dir();
        self.given
            .get_or_insert_with(|| Logins::open(data_dir))
            .address(&self.id, key)
    }

    /// May it show web pages from here?
    pub(crate) fn web_verdict(
        &mut self,
        origin: &str,
        also: &[String],
    ) -> crate::permissions::Verdict {
        let id = self.id.clone();
        self.permissions().of(&id).web(origin, also)
    }

    /// May a connection to `place` stay open?
    fn still_allowed(&mut self, place: &Place) -> Result<(), Value> {
        match place {
            Place::Host(target) => self.allowed(target),
            Place::Login(login, with) if self.given(login).as_ref() == Some(with) => Ok(()),
            Place::Login(login, _) if self.given(login).is_some() => {
                Err(json!({"error": "the user changed the login: connect again"}))
            }
            Place::Login(login, _) => Err(login::missing(login)),
        }
    }

    fn permissions(&mut self) -> &mut Permissions {
        let data_dir = self.ctx.data_dir();
        self.permissions
            .get_or_insert_with(|| Permissions::open(data_dir))
    }

    /// Has the user allowed the plugin to reach a host it declared?
    fn allowed(&mut self, target: &Target) -> Result<(), Value> {
        use crate::permissions::Verdict;
        let host = target.host.clone();
        let id = self.id.clone();
        let (place, entry) = if target.plain {
            (
                format!("{host} over http:// (not encrypted)"),
                crate::permissions::plain(&host),
            )
        } else {
            (host.clone(), host)
        };
        match self.permissions().check(&id, target) {
            Verdict::Allowed => {
                self.asked.remove(&entry);
                Ok(())
            }
            Verdict::Refused => Err(json!({
                "error": format!("the user did not allow this plugin to reach {place}"),
                "permission": "refused",
            })),
            Verdict::Ask => {
                if self.asked.insert(entry) {
                    self.ctx.request_repaint();
                }
                Err(json!({
                    "error": format!(
                        "waiting for the user to allow this plugin to reach {place}: \
                         they can allow it on the plugin's page in the hubba window"
                    ),
                    "permission": "ask",
                }))
            }
        }
    }

    /// Close `handle` if the user took back their yes since it was opened.
    fn check_socket(&mut self, handle: i64) {
        if let Some(place) = self.sockets.due_for_check(handle) {
            if let Err(why) = self.still_allowed(&place) {
                self.sockets.end(handle, why);
            }
        }
    }

    /// The same for every open connection, now.
    pub fn check_sockets(&mut self) {
        for (handle, place) in self.sockets.places() {
            if let Err(why) = self.still_allowed(&place) {
                self.sockets.end(handle, why);
            }
        }
    }

    /// The length of the next message or, negative, why there is none (see ABI.md).
    fn next_message(&mut self, handle: i64, wait: Option<Duration>) -> i32 {
        self.check_socket(handle);
        match self.sockets.poll(handle, wait) {
            Poll::Message(text) => give(self, text.into_bytes()),
            Poll::Nothing => -1,
            Poll::Connecting => -2,
            Poll::Closed => -3,
        }
    }

    /// How long a call may wait for the network at most. Never in the window: it would
    /// freeze. Elsewhere only a tool call has time to wait (see [`Instance::request`]).
    fn patience(&self, timeout_ms: i64) -> Option<Duration> {
        (!self.ctx.background_services())
            .then(|| Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0)).min(self.wait))
    }

    /// Where a redirect may take a request: declared, and allowed when it started.
    fn may_reach(&mut self) -> impl Fn(&crate::http::Target) -> bool + Send + 'static {
        use crate::permissions::Verdict;
        let id = self.id.clone();
        let allowed = self.permissions().of(&id);
        let net = self.net.clone();
        move |t| net.contains(&t.host) && allowed.reach(t) == Verdict::Allowed
    }

    fn store(&mut self, name: &str) -> Res<&mut JsonStore<Text>> {
        if !valid_store_name(name) {
            return Err(wasmi::Error::new(format!("bad file name {name:?}")));
        }
        if self.id.is_empty() {
            return Err(wasmi::Error::new("files can't be used before `info`"));
        }
        if !self.stores.contains_key(name) && self.stores.len() >= limits::FILES {
            return Err(too_many_files());
        }
        let (ctx, id) = (&self.ctx, &self.id);
        Ok(self
            .stores
            .entry(name.to_owned())
            .or_insert_with(|| ctx.store(id, name).saved_often()))
    }

    /// Load the newest `name` and keep everyone else from saving it until the answer is
    /// dropped. `None`: they take too long.
    fn turn(&mut self, name: &str) -> Res<Option<Held>> {
        let wait = self.turn_wait;
        let store = self.store(name)?;
        if let Ok(held) = store.hold_within(Duration::ZERO) {
            return Ok(Some(held));
        }
        let start = Instant::now();
        let held = store.hold_within(wait).ok();
        self.turn_wait = wait.saturating_sub(start.elapsed());
        Ok(held)
    }

    /// Others wait for a file it holds, so it can't wait for the network meanwhile.
    fn holds_nothing(&self) -> Res<()> {
        if self.held.is_empty() {
            return Ok(());
        }
        Err(wasmi::Error::new(
            "it waited for the network in the middle of saving (inside `update`): \
             get the answer first, then save",
        ))
    }

    /// Why something it saved isn't in the file, if so. That change is dropped.
    pub fn take_unsaved(&mut self) -> Option<String> {
        let mut why = self.not_replaced.take();
        for store in self.stores.values_mut() {
            if let Some(reason) = store.unsaved().map(str::to_owned) {
                store.forget_unsaved();
                why = Some(reason);
            }
        }
        why
    }

    /// Is there room to save `len` bytes as `name`?
    fn room_for(&self, name: &str, len: usize) -> Res<()> {
        let (mut files, mut total) = (1, units(len));
        let folder = std::fs::read_dir(self.ctx.plugin_dir(&self.id));
        for f in folder.into_iter().flatten().flatten() {
            let Ok(meta) = f.metadata() else { continue };
            let other = f.file_name();
            if meta.is_file()
                && !other.eq_ignore_ascii_case(name)
                && !other.to_str().is_some_and(is_set_aside)
            {
                files += 1;
                total += meta.len();
            }
        }
        if files > limits::FILES {
            return Err(too_many_files());
        }
        if total > limits::FILES_TOTAL {
            return Err(wasmi::Error::new(format!(
                "its saved data is more than {} MB",
                limits::FILES_TOTAL >> 20
            )));
        }
        Ok(())
    }
}

impl Host {
    /// Save `value` as `name`, during our turn if there is one.
    fn save(&mut self, name: &str, value: Text) -> Res<()> {
        self.before_first_save(name)?;
        self.store(name)?
            .update_within(Duration::ZERO, |v| *v = value);
        Ok(())
    }

    /// A new version of a plugin may understand its old files wrongly, or drop what it
    /// doesn't know, without noticing. So the file as the last version left it goes to the
    /// old versions first, however new the newest one there is.
    fn before_first_save(&mut self, name: &str) -> Res<()> {
        if !self.saved.insert(name.to_owned()) {
            return Ok(());
        }
        let build = self.build.clone();
        let store = self.store(name)?;
        let last = store.history_dir().join("saved-by");
        if std::fs::read_to_string(&last).is_ok_and(|b| b == build) {
            return Ok(());
        }
        let kept = store
            .keep_version()
            .and_then(|()| std::fs::create_dir_all(store.history_dir()))
            .and_then(|()| std::fs::write(&last, &build));
        if let Err(e) = kept {
            // Never let history get in the way of saving.
            eprintln!(
                "hubba plugin {}: could not keep the old {name}: {e}",
                self.id
            );
        }
        Ok(())
    }

    /// Put `name` aside, for a plugin that can't read it.
    fn set_aside(&mut self, name: &str) -> Res<std::io::Result<()>> {
        let (mut files, mut total) = (1, 0);
        let folder = std::fs::read_dir(self.ctx.plugin_dir(&self.id));
        for f in folder.into_iter().flatten().flatten() {
            let old = f.file_name();
            let aside = old.to_str().is_some_and(is_set_aside);
            if aside || old.eq_ignore_ascii_case(name) {
                files += usize::from(aside);
                total += f.metadata().map_or(0, |m| m.len());
            }
        }
        let store = self.store(name)?;
        Ok(
            if files > limits::SET_ASIDE || total > limits::FILES_TOTAL {
                store.keep_version()
            } else {
                store.set_aside()
            },
        )
    }
}

fn too_many_files() -> wasmi::Error {
    wasmi::Error::new(format!("it keeps more than {} files", limits::FILES))
}

/// Names that are devices and not files on Windows, whatever comes after a dot.
pub fn device_name(stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&s.as_str())
        || (s.len() == 4
            && (s.starts_with("com") || s.starts_with("lpt"))
            && s.ends_with(|c: char| c.is_ascii_digit()))
}

/// `settings.json`, `notes-2.json`: no folders, no dots except the `.json`.
pub fn valid_store_name(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|stem| {
        (1..=64).contains(&stem.len())
            && !device_name(stem)
            && stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// Why a call into the plugin failed.
#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    /// The plugin answered with an error (e.g. a tool call it refused). It still works.
    Answer(String),
    /// The plugin crashed, ran too long or broke the rules. It must be started again.
    Crash(String),
}

pub struct Instance {
    pub store: Store<Host>,
    call: TypedFunc<i32, i32>,
}

impl Instance {
    pub fn start(module: &Module, host: Host) -> Result<Self, String> {
        let mut store = Store::new(engine(), host);
        store.limiter(|h| &mut h.limits);
        store.set_fuel(FUEL_WINDOW).map_err(|e| e.to_string())?;
        let instance =
            linker()
                .instantiate_and_start(&mut store, module)
                .map_err(|e| match missing(&e) {
                    Some(new) => {
                        format!("it needs `{new}`, which this hubba doesn't have: {TOO_OLD}")
                    }
                    None => describe(&e, store.data_mut()),
                })?;
        let version = instance
            .get_typed_func::<(), i32>(&store, "hubba_api_version")
            .map_err(|_| "not a hubba plugin (no `hubba_api_version`)".to_owned())?
            .call(&mut store, ())
            .map_err(|e| describe(&e, store.data_mut()))?;
        if !SUPPORTED_API.contains(&version) {
            return Err(format!(
                "made for plugin API {version}, this hubba runs {}-{}: {TOO_OLD}",
                SUPPORTED_API.start(),
                SUPPORTED_API.end()
            ));
        }
        let call = instance
            .get_typed_func::<i32, i32>(&store, "hubba_call")
            .map_err(|_| "not a hubba plugin (no `hubba_call`)".to_owned())?;
        if !matches!(
            instance.get_export(&store, "memory"),
            Some(Extern::Memory(_))
        ) {
            return Err("not a hubba plugin (no exported `memory`)".into());
        }
        Ok(Self { store, call })
    }

    /// Fuel the last call used, out of `given`.
    pub fn used(&self, given: u64) -> u64 {
        given.saturating_sub(self.store.get_fuel().unwrap_or(0))
    }

    /// Send one request (see ABI.md) and return the plugin's JSON answer.
    pub fn request(&mut self, request: &Value, fuel: u64) -> Result<Value, Fail> {
        let input = serde_json::to_vec(request).map_err(|e| Fail::Crash(e.to_string()))?;
        let len = i32::try_from(input.len()).map_err(|_| Fail::Crash("request too big".into()))?;
        let host = self.store.data_mut();
        host.input = input;
        host.output.clear();
        host.panic = None;
        host.limits.hit = false;
        host.log_lines = limits::LOG_LINES;
        host.wait = match request["method"].as_str() {
            Some("call_tool") => WAIT,
            _ => Duration::ZERO,
        };
        host.put_aside = 0;
        host.turn_wait = if host.ctx.background_services() {
            limits::TURN_WAIT_WINDOW
        } else {
            limits::TURN_WAIT_TOOL
        };
        self.store
            .set_fuel(fuel)
            .map_err(|e| Fail::Crash(e.to_string()))?;
        let status = self.call.call(&mut self.store, len);
        let host = self.store.data_mut();
        // Whatever happened, nobody has to wait for it any more.
        host.held.clear();
        let status = status.map_err(|e| Fail::Crash(describe(&e, host)))?;
        host.input = Vec::new();
        let output = std::mem::take(&mut host.output);
        match status {
            0 if output.is_empty() => Ok(Value::Null),
            0 => serde_json::from_slice(&output)
                .map_err(|e| Fail::Crash(format!("answered with broken JSON: {e}"))),
            _ => Err(Fail::Answer(String::from_utf8_lossy(&output).into_owned())),
        }
    }
}

/// A readable reason for a trap.
fn describe(err: &wasmi::Error, host: &mut Host) -> String {
    if std::mem::take(&mut host.limits.hit) {
        return "used too much memory and was stopped".into();
    }
    if let Some(msg) = host.panic.take() {
        return format!("crashed: {msg}");
    }
    match err.as_trap_code() {
        Some(TrapCode::OutOfFuel) => "took too long and was stopped (an endless loop?)".into(),
        _ => err.to_string(),
    }
}

fn memory(caller: &Caller<'_, Host>) -> Result<Memory, wasmi::Error> {
    match caller.get_export("memory") {
        Some(Extern::Memory(m)) => Ok(m),
        _ => Err(wasmi::Error::new("plugin has no exported memory")),
    }
}

fn range(ptr: i32, len: i32, most: usize) -> Result<(usize, usize), wasmi::Error> {
    let (Ok(ptr), Ok(len)) = (usize::try_from(ptr), usize::try_from(len)) else {
        return Err(wasmi::Error::new("negative pointer or length"));
    };
    if len > most {
        return Err(wasmi::Error::new("too much data in one go"));
    }
    Ok((ptr, len))
}

fn read_bytes(c: &mut Caller<'_, Host>, ptr: i32, len: i32, most: usize) -> Res<Vec<u8>> {
    let (ptr, len) = range(ptr, len, most)?;
    charge(c, units(len) / cost::COPY)?;
    let mut buf = vec![0; len];
    memory(c)?
        .read(c, ptr, &mut buf)
        .map_err(|_| wasmi::Error::new("pointer outside the plugin's memory"))?;
    Ok(buf)
}

/// Text of at most `most` bytes: longer is an error.
pub fn read_str(c: &mut Caller<'_, Host>, ptr: i32, len: i32, most: usize) -> Res<String> {
    String::from_utf8(read_bytes(c, ptr, len, most)?)
        .map_err(|_| wasmi::Error::new("text is not UTF-8"))
}

/// Text of which only the first `most` bytes are of interest.
pub fn read_start(c: &mut Caller<'_, Host>, ptr: i32, len: i32, most: usize) -> Res<String> {
    // Three more, so a character isn't cut in half before it can be left out whole.
    let some = len.min(i32::try_from(most + 3).unwrap_or(i32::MAX));
    let bytes = read_bytes(c, ptr, some, most + 3)?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        Err(e) if some < len && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return Err(wasmi::Error::new("text is not UTF-8")),
    };
    Ok(crate::clean::start(text, most).to_owned())
}

/// Copy `which` (input or result) of the host into the plugin's memory at `ptr`.
fn copy_out(
    caller: &mut Caller<'_, Host>,
    ptr: i32,
    which: fn(&Host) -> &[u8],
) -> Result<(), wasmi::Error> {
    let len = which(caller.data()).len();
    charge(caller, units(len) / cost::COPY)?;
    let mem = memory(caller)?;
    let (data, host) = mem.data_and_store_mut(caller);
    let bytes = which(host);
    let start = usize::try_from(ptr).map_err(|_| wasmi::Error::new("negative pointer"))?;
    data.get_mut(start..start + bytes.len())
        .ok_or_else(|| wasmi::Error::new("pointer outside the plugin's memory"))?
        .copy_from_slice(bytes);
    Ok(())
}

/// Hand `bytes` to the plugin as the result of an import: returns the length to read.
pub fn give(host: &mut Host, bytes: Vec<u8>) -> i32 {
    match i32::try_from(bytes.len()) {
        Ok(len) => {
            host.result = bytes;
            len
        }
        Err(_) => -1,
    }
}

/// 64 bits nobody can guess: a keyed hash (the key is random, one per run) of a counter.
fn random() -> i64 {
    static STATE: OnceLock<RandomState> = OnceLock::new();
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    STATE
        .get_or_init(RandomState::new)
        .hash_one((n, nanos))
        .cast_signed()
}

pub type Res<T> = Result<T, wasmi::Error>;

fn linker() -> &'static Linker<Host> {
    static LINKER: OnceLock<Linker<Host>> = OnceLock::new();
    LINKER.get_or_init(|| {
        let mut l = Linker::new(engine());
        add_imports(&mut l).expect("hubba imports are valid");
        crate::ui::add_imports(&mut l).expect("hubba ui imports are valid");
        l
    })
}

/// Something the plugin asks of hubba that only a newer one has.
fn missing(e: &wasmi::Error) -> Option<String> {
    match e.kind() {
        ErrorKind::Linker(LinkerError::MissingDefinition { name, .. })
            if name.module() == "hubba" =>
        {
            Some(name.name().to_owned())
        }
        _ => None,
    }
}

fn add_imports(l: &mut Linker<Host>) -> Result<(), wasmi::Error> {
    const M: &str = "hubba";
    l.func_wrap(
        M,
        "input_read",
        |mut c: Caller<'_, Host>, ptr: i32| -> Res<()> { copy_out(&mut c, ptr, |h| &h.input) },
    )?;
    l.func_wrap(
        M,
        "result_read",
        |mut c: Caller<'_, Host>, ptr: i32| -> Res<()> { copy_out(&mut c, ptr, |h| &h.result) },
    )?;
    l.func_wrap(
        M,
        "output_write",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<()> {
            let bytes = read_bytes(&mut c, ptr, len, limits::ANSWER)?;
            c.data_mut().output = bytes;
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "log",
        |mut c: Caller<'_, Host>, level: i32, ptr: i32, len: i32| -> Res<()> {
            charge(&mut c, cost::LOG)?;
            let text = read_start(&mut c, ptr, len, limits::LOG_LINE)?;
            let host = c.data_mut();
            if host.sealed || host.log_lines == 0 {
                return Ok(());
            }
            host.log_lines -= 1;
            let kind = match level {
                0 => "error",
                1 => "warning",
                _ => "info",
            };
            // One line: it can't pretend to be hubba's own, or steer a terminal.
            let text = crate::clean::line(&text, limits::LOG_LINE);
            eprintln!("hubba plugin {}: {kind}: {text}", host.id);
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "panic",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<()> {
            let text = read_start(&mut c, ptr, len, limits::LOG_LINE)?;
            c.data_mut().panic = Some(crate::clean::text(&text, limits::LOG_LINE));
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "store_read",
        |mut c: Caller<'_, Host>, p: i32, n: i32| -> Res<i32> {
            charge(&mut c, cost::FILE_CHECK)?;
            let name = read_str(&mut c, p, n, 100)?;
            let host = c.data_mut();
            if host.sealed {
                return Ok(-1);
            }
            let store = host.store(&name)?;
            store.reload_if_changed();
            let text = store.get().0.get();
            if text == "null" {
                return Ok(-1);
            }
            let bytes = text.as_bytes().to_vec();
            Ok(give(host, bytes))
        },
    )?;
    l.func_wrap(
        M,
        "store_write",
        |mut c: Caller<'_, Host>, p: i32, n: i32, ptr: i32, len: i32| -> Res<i32> {
            charge(&mut c, cost::FILE_WRITE)?;
            let name = read_str(&mut c, p, n, 100)?;
            let bytes = read_bytes(&mut c, ptr, len, limits::DATA)?;
            charge(&mut c, units(bytes.len()))?;
            let Ok(value) = serde_json::from_slice::<Text>(&bytes) else {
                return Ok(-1);
            };
            if !valid_store_name(&name) {
                return Ok(-1);
            }
            let host = c.data_mut();
            if host.sealed {
                return Ok(0);
            }
            host.room_for(&name, bytes.len())?;
            // If others take too long, hubba keeps the change and saves it later.
            let _turn = host.turn(&name)?;
            host.save(&name, value)?;
            Ok(0)
        },
    )?;
    l.func_wrap(
        M,
        "store_replace",
        |mut c: Caller<'_, Host>, p: i32, n: i32, ptr: i32, len: i32| -> Res<i32> {
            charge(&mut c, 2 * cost::FILE_WRITE)?;
            let name = read_str(&mut c, p, n, 100)?;
            let bytes = read_bytes(&mut c, ptr, len, limits::DATA)?;
            charge(&mut c, units(bytes.len()))?;
            let Ok(value) = serde_json::from_slice::<Text>(&bytes) else {
                return Ok(-1);
            };
            if !valid_store_name(&name) {
                return Ok(-1);
            }
            let host = c.data_mut();
            if host.sealed {
                return Ok(0);
            }
            host.room_for(&name, bytes.len())?;
            // Without a turn the file may be someone's newest: then it stays, and this is
            // not saved.
            let aside = match host.turn(&name)? {
                Some(turn) => host.set_aside(&name)?.map(|()| turn),
                None => Err(std::io::Error::other("another hubba is busy saving it")),
            };
            match aside {
                Ok(_turn) => {
                    host.save(&name, value)?;
                    Ok(0)
                }
                Err(e) => {
                    eprintln!("hubba plugin {}: {name} was left as it is: {e}", host.id);
                    host.not_replaced = Some(e.to_string());
                    Ok(-1)
                }
            }
        },
    )?;
    l.func_wrap(
        M,
        "store_hold",
        |mut c: Caller<'_, Host>, p: i32, n: i32| -> Res<i32> {
            charge(&mut c, cost::FILE_HOLD)?;
            let name = read_str(&mut c, p, n, 100)?;
            let host = c.data_mut();
            if host.sealed {
                return Ok(0);
            }
            if let Some((_, times)) = host.held.get_mut(&name) {
                *times += 1;
                return Ok(0);
            }
            let Some(turn) = host.turn(&name)? else {
                return Ok(-1);
            };
            let first = host.held.is_empty();
            host.held.insert(name, (turn, 1));
            if first {
                // The window may be waiting: no more work now than a call there may do.
                let left = c.get_fuel()?;
                let now = left.min(FUEL_WINDOW);
                c.data_mut().put_aside = left - now;
                c.set_fuel(now)?;
            }
            Ok(0)
        },
    )?;
    l.func_wrap(
        M,
        "store_release",
        |mut c: Caller<'_, Host>, p: i32, n: i32| -> Res<()> {
            charge(&mut c, cost::POLL)?;
            let name = read_str(&mut c, p, n, 100)?;
            let host = c.data_mut();
            let Some((_, times)) = host.held.get_mut(&name) else {
                return Ok(());
            };
            *times -= 1;
            if *times == 0 {
                host.held.remove(&name);
            }
            if host.held.is_empty() {
                let back = std::mem::take(&mut host.put_aside);
                let left = c.get_fuel()?;
                c.set_fuel(left + back)?;
            }
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "store_generation",
        |mut c: Caller<'_, Host>, p: i32, n: i32| -> Res<i64> {
            charge(&mut c, cost::FILE_CHECK)?;
            let name = read_str(&mut c, p, n, 100)?;
            if c.data().sealed {
                return Ok(0);
            }
            let store = c.data_mut().store(&name)?;
            store.reload_if_changed();
            Ok(i64::try_from(store.generation()).unwrap_or(i64::MAX))
        },
    )?;
    l.func_wrap(M, "now_ms", |c: Caller<'_, Host>| -> i64 {
        if c.data().sealed {
            return SEALED_NOW;
        }
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    })?;
    l.func_wrap(M, "random", |mut c: Caller<'_, Host>| -> i64 {
        let host = c.data_mut();
        if !host.sealed {
            return random();
        }
        // Different every time, the same every run (splitmix64).
        host.random = host.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = host.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)).cast_signed()
    })?;
    l.func_wrap(M, "request_repaint", |c: Caller<'_, Host>| {
        c.data().ctx.request_repaint();
    })?;
    l.func_wrap(
        M,
        "set_location",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<()> {
            let text = read_str(&mut c, ptr, len, limits::LOCATION)?;
            c.data_mut().location = text;
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "set_nav_status",
        |mut c: Caller<'_, Host>, kind: i32, count: i32| {
            c.data_mut().nav = match kind {
                1 => NavStatus::Active(u32::try_from(count).unwrap_or(0)),
                2 => NavStatus::Attention,
                _ => NavStatus::Idle,
            };
        },
    )?;
    l.func_wrap(
        M,
        "http_request",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<i64> {
            charge(&mut c, cost::REQUEST)?;
            let bytes = read_bytes(&mut c, ptr, len, limits::DATA)?;
            let host = c.data_mut();
            let request =
                crate::http::parse(&bytes).and_then(|r| host.check_request(r).map(|(r, _)| r));
            let ctx = host.ctx.clone();
            let may = host.may_reach();
            Ok(host.requests.start(&ctx, request, may))
        },
    )?;
    l.func_wrap(
        M,
        "http_poll",
        |mut c: Caller<'_, Host>, handle: i64| -> Res<i32> {
            charge(&mut c, cost::POLL)?;
            let host = c.data_mut();
            Ok(match host.requests.poll(handle, None) {
                Some(answer) => give(host, serde_json::to_vec(&answer).unwrap_or_default()),
                None => -1,
            })
        },
    )?;
    l.func_wrap(
        M,
        "http_wait",
        |mut c: Caller<'_, Host>, handle: i64, timeout_ms: i64| -> Res<i32> {
            charge(&mut c, cost::POLL)?;
            let host = c.data_mut();
            host.holds_nothing()?;
            let wait = host.patience(timeout_ms);
            let start = Instant::now();
            let answer = host.requests.poll(handle, wait);
            host.wait = host.wait.saturating_sub(start.elapsed());
            Ok(match answer {
                Some(answer) => give(host, serde_json::to_vec(&answer).unwrap_or_default()),
                None => -1,
            })
        },
    )?;
    l.func_wrap(
        M,
        "ws_open",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<i64> {
            charge(&mut c, cost::REQUEST)?;
            let bytes = read_bytes(&mut c, ptr, len, limits::DATA)?;
            let host = c.data_mut();
            let request = crate::http::parse(&bytes)
                .and_then(crate::http::Request::for_connection)
                .and_then(|r| host.check_request(r));
            let ctx = host.ctx.clone();
            Ok(host.sockets.open(&ctx, request))
        },
    )?;
    l.func_wrap(
        M,
        "ws_send",
        |mut c: Caller<'_, Host>, handle: i64, ptr: i32, len: i32| -> Res<i32> {
            charge(&mut c, cost::SEND)?;
            let text = read_str(&mut c, ptr, len, crate::ws::MESSAGE)?;
            let host = c.data_mut();
            host.check_socket(handle);
            Ok(if host.sockets.send(handle, text) {
                0
            } else {
                -1
            })
        },
    )?;
    l.func_wrap(
        M,
        "ws_poll",
        |mut c: Caller<'_, Host>, handle: i64| -> Res<i32> {
            charge(&mut c, cost::POLL)?;
            Ok(c.data_mut().next_message(handle, None))
        },
    )?;
    l.func_wrap(
        M,
        "ws_wait",
        |mut c: Caller<'_, Host>, handle: i64, timeout_ms: i64| -> Res<i32> {
            charge(&mut c, cost::POLL)?;
            let host = c.data_mut();
            host.holds_nothing()?;
            let wait = host.patience(timeout_ms);
            let start = Instant::now();
            let answer = host.next_message(handle, wait);
            host.wait = host.wait.saturating_sub(start.elapsed());
            Ok(answer)
        },
    )?;
    l.func_wrap(
        M,
        "ws_closed",
        |mut c: Caller<'_, Host>, handle: i64| -> Res<i32> {
            charge(&mut c, cost::POLL)?;
            let host = c.data_mut();
            Ok(match host.sockets.why_closed(handle) {
                Some(why) => give(host, serde_json::to_vec(&why).unwrap_or_default()),
                None => -1,
            })
        },
    )?;
    l.func_wrap(M, "ws_close", |mut c: Caller<'_, Host>, handle: i64| {
        c.data_mut().sockets.close(handle);
    })?;
    l.func_wrap(
        M,
        "set_search_revision",
        |mut c: Caller<'_, Host>, rev: i64| {
            c.data_mut().search_revision = u64::try_from(rev).ok();
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::valid_store_name;

    #[test]
    fn store_names_stay_inside_the_plugin_folder() {
        assert!(valid_store_name("settings.json"));
        assert!(valid_store_name("notes-2_b.json"));
        for bad in [
            "",
            ".json",
            "settings",
            "../x.json",
            "a/b.json",
            "a\\b.json",
            "a.b.json",
            "C:x.json",
            "nul.json",
            "Com1.json",
        ] {
            assert!(!valid_store_name(bad), "{bad}");
        }
    }
}
