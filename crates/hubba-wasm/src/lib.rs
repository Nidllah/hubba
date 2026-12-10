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

mod runtime;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hubba_core::egui::{self, RichText};
use hubba_core::serde_json::{json, Value};
use hubba_core::{theme, NavStatus, Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};
use serde::Deserialize;
use wasmi::Module;

use runtime::{Fail, Instance, FUEL_TOOL, FUEL_WINDOW};

pub use runtime::SUPPORTED_API;

/// The folder in the data folder that holds plugin files (`*.wasm`).
pub const FOLDER: &str = "my-plugins";

/// Where plugin files go for this data folder.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// A plugin file that could not be started, and why.
#[derive(Clone, Debug)]
pub struct LoadError {
    pub file: PathBuf,
    pub error: String,
}

/// Start every `*.wasm` file in [`folder`], in file-name order. `taken` are ids already in
/// use (the built-in plugins): a file with one of those, or a duplicate, is not started.
pub fn load_all(ctx: &PluginContext, taken: &[&str]) -> (Vec<WasmPlugin>, Vec<LoadError>) {
    let dir = folder(ctx.data_dir());
    if ctx.background_services() {
        // So people find where plugin files go (only the window creates it).
        let _ = std::fs::create_dir_all(&dir);
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wasm"))
        })
        .collect();
    files.sort();
    let mut ids: HashSet<String> = taken.iter().map(|s| (*s).to_owned()).collect();
    ids.insert("hubba".into());
    let (mut plugins, mut errors) = (Vec::new(), Vec::new());
    for file in files {
        match WasmPlugin::load(&file, ctx) {
            Ok(p) if !ids.insert(p.id.to_owned()) => errors.push(LoadError {
                file,
                error: format!("another plugin already uses the id `{}`", p.id),
            }),
            Ok(p) => plugins.push(p),
            Err(error) => errors.push(LoadError { file, error }),
        }
    }
    (plugins, errors)
}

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
}

/// One plugin file, running.
pub struct WasmPlugin {
    file: PathBuf,
    module: Module,
    ctx: PluginContext,
    /// The running instance and its last crash. A `RefCell` because the [`Plugin`] trait
    /// asks for some answers (`tools`, `search_items`) through `&self`, and every answer
    /// needs a call into the plugin. A plugin is only used from one thread.
    state: RefCell<State>,
    /// Work allowed per tool call (see [`WasmPlugin::set_tool_fuel`]).
    tool_fuel: u64,
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    description: &'static str,
    guide: &'static str,
    has_settings: bool,
    settings_title: &'static str,
}

impl WasmPlugin {
    /// Read, check and start one plugin file.
    pub fn load(file: &Path, ctx: &PluginContext) -> Result<Self, String> {
        let bytes = std::fs::read(file).map_err(|e| format!("can't read it: {e}"))?;
        let module = Module::new(runtime::engine(), &bytes[..])
            .map_err(|e| format!("not a valid WebAssembly file: {e}"))?;
        let mut instance = Instance::start(&module, ctx.clone())?;
        let info = instance
            .request(&json!({"method": "info"}), FUEL_WINDOW)
            .map_err(|e| match e {
                Fail::Answer(e) | Fail::Crash(e) => format!("`info` failed: {e}"),
            })?;
        let info: Info =
            serde_json::from_value(info).map_err(|e| format!("`info` is not valid: {e}"))?;
        if !valid_id(&info.id) {
            return Err(format!(
                "id {:?} must be 1-32 characters a-z, 0-9 or _, starting with a letter",
                info.id
            ));
        }
        if info.name.trim().is_empty() {
            return Err("`info` has no name".into());
        }
        instance.store.data_mut().id.clone_from(&info.id);
        let plugin = Self {
            file: file.to_owned(),
            module,
            ctx: ctx.clone(),
            state: RefCell::new(State {
                instance: Some(instance),
                crashed: None,
            }),
            tool_fuel: FUEL_TOOL,
            id: intern(&info.id),
            name: intern(info.name.trim()),
            icon: intern(if info.icon.is_empty() {
                "•"
            } else {
                &info.icon
            }),
            description: intern(&info.description),
            guide: intern(&info.guide),
            has_settings: info.has_settings,
            settings_title: intern(if info.settings_title.is_empty() {
                info.name.trim()
            } else {
                &info.settings_title
            }),
        };
        // Let it load its data and report its sidebar state before it's first drawn.
        plugin.send(&json!({"method": "refresh"}), FUEL_WINDOW);
        Ok(plugin)
    }

    /// How much work one tool call may do before it is stopped (about one unit per
    /// instruction; the default allows a few seconds).
    pub fn set_tool_fuel(&mut self, fuel: u64) {
        self.tool_fuel = fuel;
    }

    /// The file this plugin was loaded from.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Why the plugin stopped working last time, if it did and hasn't worked since.
    pub fn crash(&self) -> Option<String> {
        self.state.borrow().crashed.clone()
    }

    /// Call the plugin, starting it again first if it crashed before. A crash is
    /// remembered (shown on its page) and the instance thrown away.
    fn call(&self, request: &Value, fuel: u64) -> Result<Value, Fail> {
        let mut state = self.state.borrow_mut();
        if state.instance.is_none() {
            let mut fresh = match Instance::start(&self.module, self.ctx.clone()) {
                Ok(i) => i,
                Err(e) => {
                    state.crashed = Some(e.clone());
                    return Err(Fail::Crash(e));
                }
            };
            self.id.clone_into(&mut fresh.store.data_mut().id);
            // A fresh start has no data loaded yet.
            if request["method"] != "refresh" {
                if let Err(Fail::Crash(e)) = fresh.request(&json!({"method": "refresh"}), fuel) {
                    state.crashed = Some(e.clone());
                    return Err(Fail::Crash(e));
                }
            }
            state.instance = Some(fresh);
        }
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

    fn info_page(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui.ctx());
        let tools = self.tools();
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(24, 20))
            .show(ui, |ui| {
                theme::card(&p, false).show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{} {}", self.icon, self.name))
                            .size(18.0)
                            .strong(),
                    );
                    if !self.description.is_empty() {
                        ui.label(self.description);
                    }
                    if let Some(err) = self.crash() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("It stopped working:").color(p.warning));
                        ui.label(RichText::new(err).monospace().color(p.warning));
                        ui.label(
                            RichText::new("The rest of hubba is fine. It starts again when used.")
                                .color(p.muted),
                        );
                        if ui.button("Start it again").clicked() {
                            self.send(&json!({"method": "refresh"}), FUEL_WINDOW);
                        }
                    }
                    if !tools.is_empty() {
                        ui.add_space(8.0);
                        theme::section_label(ui, &p, "Tools your AI can use");
                        for t in &tools {
                            ui.label(RichText::new(format!("{}_{}", self.id, t.name)).monospace());
                            ui.label(RichText::new(&t.description).color(p.muted));
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("Your plugin · {}", self.file.display()))
                            .small()
                            .color(p.muted),
                    );
                });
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

    fn nav_status(&self) -> NavStatus {
        if self.state.borrow().crashed.is_some() {
            return NavStatus::Attention;
        }
        self.reported(|h| h.nav)
    }

    fn refresh(&mut self) {
        self.send(&json!({"method": "refresh"}), FUEL_WINDOW);
    }

    fn switched_off(&mut self) {
        self.send(&json!({"method": "switched_off"}), FUEL_WINDOW);
    }

    fn search_items(&self) -> Vec<SearchItem> {
        let Ok(Value::Array(items)) = self.call(&json!({"method": "search_items"}), FUEL_WINDOW)
        else {
            return Vec::new();
        };
        items
            .into_iter()
            .filter_map(|v| serde_json::from_value::<WireSearchItem>(v).ok())
            .map(|i| SearchItem {
                id: i.id,
                title: i.title,
                subtitle: i.subtitle,
                keywords: i.keywords,
                scopes: i.scopes,
            })
            .collect()
    }

    fn search_revision(&self) -> Option<u64> {
        self.reported(|h| h.search_revision)
    }

    fn open_item(&mut self, item_id: &str) {
        self.send(&json!({"method": "open_item", "id": item_id}), FUEL_WINDOW);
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
        let Ok(Value::Array(tools)) = self.call(&json!({"method": "tools"}), FUEL_WINDOW) else {
            return Vec::new();
        };
        tools
            .into_iter()
            .filter_map(|v| serde_json::from_value::<WireTool>(v).ok())
            .filter(|t| valid_id(&t.name))
            .map(|t| ToolSpec {
                name: t.name,
                description: t.description,
                input_schema: t
                    .input_schema
                    .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
            })
            .collect()
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        match self.call(
            &json!({"method": "call_tool", "name": name, "args": args}),
            self.tool_fuel,
        ) {
            Ok(v) => Ok(v),
            Err(Fail::Answer(e)) => Err(e),
            Err(Fail::Crash(e)) => Err(format!("the {} plugin stopped working: {e}", self.name)),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        self.info_page(ui);
    }

    fn has_settings(&self) -> bool {
        self.has_settings
    }

    fn settings_title(&self) -> &'static str {
        self.settings_title
    }
}

#[derive(Deserialize)]
struct WireTool {
    name: String,
    #[serde(default)]
    description: String,
    input_schema: Option<Value>,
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
