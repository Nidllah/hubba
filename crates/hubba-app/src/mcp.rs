//! A small MCP (Model Context Protocol) server so AI agents can use hubba.
//!
//! Run `hubba mcp`. It speaks JSON-RPC 2.0 over stdin/stdout, one message per line
//! (the MCP "stdio" transport). Every plugin's tools are offered as
//! `<plugin id>_<tool name>`, e.g. `tasks_create_task`, plus the app's own `hubba_*` tools
//! (search, plugins on/off, settings, the window).
//!
//! The server reads and writes the same data files as the window, so you can keep the
//! app open while an agent works: changes show up within a second.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use hubba_core::plugin::args;
use hubba_core::search::{Matcher, SearchIndex};
use hubba_core::shortcuts::{self, Bindings, Keys};
use hubba_core::theme::{self, Strength, Theme, THEMES};
use hubba_core::{JsonStore, Plugin, PluginContext};
use serde_json::{json, Value};

use crate::ai_apps;
use crate::backgrounds;
use crate::claude::Launch;
use crate::settings::{all_shortcuts, Settings, ACCENTS};
use crate::sidebar;

const SUPPORTED_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// A [`Strength`] as the tools call it.
fn quieter(s: Strength) -> &'static str {
    match s {
        Strength::Light => "a_little",
        Strength::Medium => "medium",
        Strength::Strong => "a_lot",
    }
}

/// The theme with this id, if it is of the kind asked for (`Some(true)` = dark).
fn find_theme(id: &str, dark: Option<bool>) -> Result<&'static Theme, String> {
    let fits = |t: &Theme| dark.is_none_or(|d| t.dark == d);
    theme::find(id).filter(|t| fits(t)).ok_or_else(|| {
        let fitting = THEMES.iter().filter(|t| fits(t));
        let ids: Vec<&str> = fitting.map(|t| t.id).collect();
        let kind = match dark {
            Some(true) => "dark ",
            Some(false) => "light ",
            None => "",
        };
        format!("no {kind}theme `{id}`. Themes: {}", ids.join(", "))
    })
}

/// The app's own tools (not from a plugin), in MCP's `tools/list` shape.
fn hub_tools() -> Vec<Value> {
    let accents: Vec<&str> = ACCENTS.iter().map(|a| a.1).collect();
    let themes: Vec<&str> = (["dark", "light"].into_iter())
        .chain(THEMES.iter().map(|t| t.id))
        .collect();
    let of_kind = |dark| -> Vec<&str> {
        let kind = THEMES.iter().filter(|t| t.dark == dark);
        kind.map(|t| t.id).collect()
    };
    let in_glass = THEMES.iter().filter(|t| t.glass.is_some());
    let in_glass: Vec<&str> = in_glass.map(|t| t.id).collect();
    vec![
        json!({
            "name": "hubba_guide",
            "description": "Read this first: how to use hubba and how to work with the person (keep their task board up to date while you work). Call it once, before you first use hubba's other tools in a conversation. Returns plain text.",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "hubba_search",
            "description": "Fuzzy search across everything in hubba (all plugins). Word order doesn't matter and small typos are fine. Start a word with @ to search only one task board: \"@hubba login\" finds login only among hubba's tasks; \"@hubba\" alone lists them. A task's `id` is its key (\"WEB-3\") and its `subtitle` names its board. `found` says how many there are: more than in `results` means that `limit` cut the list, so search for more words or raise it. `line` is where the words are, when the title doesn't show them. An empty query (\"\") gives the overview the person sees first: the tasks that wait for their answer on every board, then what changed in the last day.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string", "description": "What to look for, e.g. \"login bug\" or \"@myproject login\""},
                "limit": {"type": "integer", "description": "Max results, default 20"}
            }, "required": ["query"]}
        }),
        json!({
            "name": "hubba_list_plugins",
            "description": "List every plugin (feature) in hubba, whether it is switched on, and how many agent tools it has. Switched-off plugins are hidden in the app and their tools are not offered. `own: true` marks the user's own plugins (.wasm files in `own_plugins_folder`, loaded again within a second when a file there changes); `open_to_ai: false` marks a plugin the person hasn't let AIs use (only they can, under Settings > Plugins). `not_started` lists plugin files that failed to start, with the reason (use it when building a plugin).",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "hubba_set_plugin_enabled",
            "description": "Switch a plugin on or off (same as the switch in Settings). Its data is kept either way. The tool list changes right after.",
            "inputSchema": {"type": "object", "properties": {
                "plugin": {"type": "string", "description": "Plugin id from hubba_list_plugins, e.g. \"devices\""},
                "enabled": {"type": "boolean", "description": "true switches it on, false off"}
            }, "required": ["plugin", "enabled"]}
        }),
        json!({
            "name": "hubba_suggest_plugin",
            "description": "Suggest a plugin from GitHub, when the person asks you to get one or when one would help them. You can't install it: they see a strip at the top of the hubba window with the link, look at what the plugin wants and press Install themselves, or say no. After a no, don't suggest it again.",
            "inputSchema": {"type": "object", "properties": {
                "link": {"type": "string", "description": "The plugin's page on GitHub, e.g. \"https://github.com/someone/hubba-weather\""}
            }, "required": ["link"]}
        }),
        json!({
            "name": "hubba_get_settings",
            "description": "hubba's app settings, version and GitHub page (`github`, where the code, releases and changes are): theme (`theme` is its id, `dark` whether it is a dark one, `themes` all there are), the dark and the light theme the user has picked (`dark_theme`, `light_theme`; the moon or sun in the window switches between them), how much each tones down details (`dark_quieter_details`, `light_quieter_details`, and `quieter_details` for the one in use; hubba's own two themes don't), accent colour (only hubba's own two themes use it), for each theme with a picture behind the page how much of it shows (`background`, 0 to 100), how clear the glass on it is (`glass`, 0 frosted to 100 clear) and whether it is a picture of the person's own (`own_picture`), the sidebar's width and whether it shows only icons, automatic update checks, whether what's new is shown after an update, whether closing the window keeps hubba in the tray, whether hubba starts (hidden in the tray) when the user logs in to this computer, data folder. `assistant`: whether hubba's own assistant (a small AI model on the person's computer, with a chat button in the window's corner) is on; `assistant_status` then says if it works on this computer, or what is missing. `ai_apps`: AI apps on this computer that can use hubba, and whether each has it (`connected`, `not connected`, `old path` or `unreadable settings`); only the person connects one, in Settings → AI.",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "hubba_update_settings",
            "description": "Change app settings. Only the fields you pass are changed. The open window picks it up within a second.",
            "inputSchema": {"type": "object", "properties": {
                "theme": {"type": "string", "enum": themes, "description": "Switch to a theme now, by its id, or \"dark\" / \"light\" for the dark or light theme the user picked last"},
                "dark_theme": {"type": "string", "enum": of_kind(true), "description": "Pick the theme for dark mode without switching to it. It shows at once if hubba is in dark mode"},
                "light_theme": {"type": "string", "enum": of_kind(false), "description": "The same for light mode"},
                "quieter_details": {"type": "string", "enum": Strength::ALL.map(quieter), "description": "How much the theme in use tones down tags, task numbers and buttons. Shown only in themes other than hubba's own two"},
                "dark_quieter_details": {"type": "string", "enum": Strength::ALL.map(quieter), "description": "The same for the dark theme, also while hubba is in light mode"},
                "light_quieter_details": {"type": "string", "enum": Strength::ALL.map(quieter), "description": "The same for the light theme, also while hubba is in dark mode"},
                "background": {"type": "integer", "minimum": 0, "maximum": 100, "description": "How much of the theme's picture shows behind the page, from 0 (hidden) to 100 (full, the usual)"},
                "glass": {"type": "integer", "minimum": 0, "maximum": 100, "description": "How clear the cards and panels on the picture are, from 0 (frosted) to 100 (clear). Usual: 65"},
                "background_picture": {"type": "string", "description": "A picture of the person's own behind the page: the full path of a JPG or PNG on this computer. hubba keeps a copy. \"theme\" goes back to the theme's own"},
                "background_theme": {"type": "string", "enum": in_glass, "description": "Which theme `background`, `glass` and `background_picture` are for. Without it: the one in use. hubba's own two themes have no picture"},
                "accent": {"type": "string", "enum": accents, "description": "Accent colour of hubba's own two themes; the others have their own"},
                "sidebar_width": {"type": "integer", "minimum": sidebar::NARROWEST as i64, "maximum": sidebar::WIDEST as i64, "description": "How wide the window's sidebar is"},
                "sidebar_icons": {"type": "boolean", "description": "The sidebar shows only icons (true) or names too (false). A narrow window always shows only icons"},
                "check_updates": {"type": "boolean", "description": "Look for new versions automatically"},
                "show_whats_new": {"type": "boolean", "description": "Show what's new once, the first time hubba opens after an update"},
                "close_to_tray": {"type": "boolean", "description": "Closing the window keeps hubba running in the tray (true) or quits it (false)"},
                "start_at_login": {"type": "boolean", "description": "Start hubba hidden in the tray when the user logs in to this computer (only this computer)"},
                "assistant": {"type": "boolean", "description": "Show hubba's own assistant: a chat button in the window's corner. Only when the person asks. It needs the free program Ollama; `assistant_status` in the answer says what is missing"}
            }}
        }),
        json!({
            "name": "hubba_list_shortcuts",
            "description": "List hubba's keyboard shortcuts: what each does, its keys now and its default keys. An empty `keys` means it has none. \"Ctrl\" is the ⌘ key on macOS.",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "hubba_set_shortcut",
            "description": "Change the keys of one keyboard shortcut, only when the person asks for it. If another shortcut already has the keys, this fails and names it; ask the person, then pass `take_over`: true to move them (the other one is then left without keys). The open window picks it up within a second.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string", "description": "Shortcut id from hubba_list_shortcuts, e.g. \"hubba.search\""},
                "keys": {"type": "string", "description": "The new keys, e.g. \"Ctrl+Shift+F\" or \"F2\". \"default\" gives the default keys back, \"none\" leaves it without keys"},
                "take_over": {"type": "boolean", "description": "true: take the keys even if another shortcut has them. Default false"}
            }, "required": ["id", "keys"]}
        }),
        json!({
            "name": "hubba_window",
            "description": "Show, hide or quit the hubba window. `show` brings it to the front (also from the tray), `hide` puts it in the tray (hubba keeps running, devices and sync keep working), `quit` closes hubba completely. Fails if the window isn't running.",
            "inputSchema": {"type": "object", "properties": {
                "action": {"type": "string", "enum": ["show", "hide", "quit"]}
            }, "required": ["action"]}
        }),
    ]
}

fn plugin_tools(p: &dyn Plugin) -> Vec<Value> {
    let whose = match p.made_by_others() {
        Some(from) => format!("{}, a plugin from {from}", p.name()),
        None => p.name().to_owned(),
    };
    p.tools()
        .into_iter()
        .map(|t| {
            json!({
                "name": format!("{}_{}", p.id(), t.name),
                "description": format!("[{whose}] {}", t.description),
                "inputSchema": t.input_schema,
            })
        })
        .collect()
}

/// Every tool: the app's own plus each given plugin's, in MCP's `tools/list` shape.
pub fn tool_list(plugins: &[Box<dyn Plugin>]) -> Vec<Value> {
    let mut tools = hub_tools();
    for p in plugins {
        tools.extend(plugin_tools(p.as_ref()));
    }
    tools
}

/// `hubba_search`. Each plugin's items stay prepared in `indexes` between calls and are
/// prepared again only when its data changed (T-85).
fn search(
    plugins: &mut [Box<dyn Plugin>],
    indexes: &mut [SearchIndex],
    settings: &Settings,
    args: &Value,
) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or("missing `query`")?;
    if query.trim().is_empty() {
        return Ok(start(plugins, settings));
    }
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let m = Matcher::new(query);
    let mut hits: Vec<(i32, usize, Value)> = Vec::new();
    for (i, (p, index)) in plugins.iter_mut().zip(indexes).enumerate() {
        if !settings.is_enabled(p.id()) || !p.open_to_ai() {
            continue;
        }
        p.refresh();
        // Without a revision the plugin may have changed since the last call.
        index.mark_stale();
        index.refresh(p.search_revision(), || p.search_items());
        for (score, it) in index.search(&m) {
            hits.push((
                score,
                i,
                json!({"plugin": p.id(), "id": it.id, "title": it.title, "subtitle": it.subtitle}),
            ));
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let found = hits.len();
    let results = hits.into_iter().take(limit).enumerate();
    let results = results.map(|(n, (_, i, mut hit))| {
        // It looks through all the text of the item, so not for a list without an end.
        let id = hit["id"].as_str().filter(|_| n < LINES);
        if let Some(line) = id.and_then(|id| plugins[i].search_line(id, query)) {
            hit["line"] = json!(format!("{}: {}", line.place, line.text));
        }
        hit
    });
    Ok(json!({"found": found, "results": results.collect::<Vec<_>>()}))
}

/// How many results say where the words are.
const LINES: usize = 50;

/// `hubba_search` for nothing: what the search bar lists before anything is typed (T-254).
fn start(plugins: &mut [Box<dyn Plugin>], settings: &Settings) -> Value {
    let mut groups = Vec::new();
    for p in plugins {
        if !settings.is_enabled(p.id()) || !p.open_to_ai() {
            continue;
        }
        p.refresh();
        for g in p.start_groups() {
            let items = g.items.iter().map(|it| {
                let mut item = json!({
                    "plugin": p.id(), "id": it.id, "title": it.title, "subtitle": it.subtitle
                });
                if !it.text.is_empty() {
                    item["line"] = json!(it.text);
                }
                item
            });
            let items: Vec<Value> = items.collect();
            groups.push(json!({"title": g.title, "found": g.all, "results": items}));
        }
    }
    json!({"groups": groups})
}

/// The MCP server's state: every plugin (also switched-off ones, so they can be switched
/// back on) and the app settings.
pub struct Server {
    plugins: Vec<Box<dyn Plugin>>,
    /// The user's own plugins (after the built-in ones) and files that didn't start.
    own: crate::plugins::Own,
    ctx: PluginContext,
    /// Prepared search items per plugin (same order as `plugins`).
    indexes: Vec<SearchIndex>,
    settings: JsonStore<Settings>,
    data_dir: PathBuf,
}

impl Server {
    pub fn new(ctx: &PluginContext) -> Self {
        let (plugins, own) = crate::plugins::all(ctx);
        Self {
            own,
            ctx: ctx.clone(),
            indexes: plugins.iter().map(|_| SearchIndex::default()).collect(),
            plugins,
            settings: crate::settings::open(ctx),
            data_dir: ctx.data_dir().to_path_buf(),
        }
    }

    /// Load the own plugins again if their files changed (an AI building a plugin copies
    /// a new version in). Returns `true` if it did: the tool list may have changed.
    fn reload_own(&mut self) -> bool {
        if !crate::plugins::reload_if_changed(&self.ctx, &mut self.plugins, &mut self.own) {
            return false;
        }
        self.indexes.truncate(self.own.built_in);
        self.indexes
            .resize_with(self.plugins.len(), SearchIndex::default);
        true
    }

    fn enabled(&mut self) -> Vec<&mut Box<dyn Plugin>> {
        let s = self.settings.get().clone();
        self.plugins
            .iter_mut()
            .filter(|p| s.is_enabled(p.id()) && p.open_to_ai())
            .collect()
    }

    /// Ids of the switched-on plugins an AI may use (to notice when the tool list changes).
    fn enabled_ids(&mut self) -> Vec<&'static str> {
        self.settings.reload_if_changed();
        self.enabled().iter().map(|p| p.id()).collect()
    }

    pub fn tool_list(&mut self) -> Vec<Value> {
        let mut tools = hub_tools();
        for p in self.enabled() {
            tools.extend(plugin_tools(p.as_ref()));
        }
        tools
    }

    pub fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.settings.reload_if_changed();
        match name {
            "hubba_search" => {
                let settings = self.settings.get().clone();
                return search(&mut self.plugins, &mut self.indexes, &settings, &args);
            }
            "hubba_guide" => return Ok(Value::String(self.guide())),
            "hubba_list_plugins" => return Ok(self.list_plugins()),
            "hubba_set_plugin_enabled" => return self.set_plugin_enabled(&args),
            "hubba_suggest_plugin" => return self.suggest_plugin(&args),
            "hubba_get_settings" => return Ok(self.get_settings()),
            "hubba_update_settings" => return self.update_settings(&args),
            "hubba_list_shortcuts" => return Ok(self.list_shortcuts()),
            "hubba_set_shortcut" => return self.set_shortcut(&args),
            "hubba_window" => return self.window(&args),
            _ => {}
        }
        for p in self.enabled() {
            if let Some(tool) = name.strip_prefix(p.id()).and_then(|r| r.strip_prefix('_')) {
                if p.tools().iter().any(|t| t.name == tool) {
                    let id = p.id();
                    return crate::guard::guard(|| {
                        p.refresh();
                        p.call_tool(tool, args)
                    })
                    .unwrap_or_else(|e| Err(format!("plugin `{id}` crashed: {e}")));
                }
            }
        }
        let owner = self
            .plugins
            .iter()
            .find(|p| name.starts_with(&format!("{}_", p.id())));
        let on = self.settings.get();
        match owner {
            Some(p) if !on.is_enabled(p.id()) => Err(format!(
                "the `{}` plugin is switched off; switch it on with hubba_set_plugin_enabled",
                p.id()
            )),
            Some(p) if !p.open_to_ai() => Err(format!(
                "the person hasn't let AIs use the `{}` plugin; only they can, in the hubba \
                 window under Settings > Plugins",
                p.id()
            )),
            Some(p) => Err(format!(
                "unknown tool `{name}`; the `{id}` plugin has: {}",
                p.tools()
                    .iter()
                    .map(|t| format!("{}_{}", p.id(), t.name))
                    .collect::<Vec<_>>()
                    .join(", "),
                id = p.id()
            )),
            None => Err(format!("unknown tool `{name}`")),
        }
    }

    /// The whole guide for AI agents (`hubba_guide`), for the plugins as they are now.
    pub fn guide(&mut self) -> String {
        self.settings.reload_if_changed();
        let s = self.settings.get();
        let (on, off): (Vec<&dyn Plugin>, Vec<&dyn Plugin>) = self
            .plugins
            .iter()
            .map(AsRef::as_ref)
            .filter(|p| p.open_to_ai())
            .partition(|p| s.is_enabled(p.id()));
        crate::guide::full(&on, &off)
    }

    /// What every AI is told when it connects (see `guide.rs`).
    fn instructions(&mut self) -> String {
        self.settings.reload_if_changed();
        let s = self.settings.get();
        let on: Vec<&dyn Plugin> = self
            .plugins
            .iter()
            .map(AsRef::as_ref)
            .filter(|p| s.is_enabled(p.id()) && p.open_to_ai())
            .collect();
        crate::guide::instructions(&on)
    }

    fn list_plugins(&self) -> Value {
        let s = self.settings.get();
        let list: Vec<Value> = self
            .plugins
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let open = p.open_to_ai();
                json!({
                    "id": p.id(),
                    "name": p.name(),
                    "description": if open { p.description() } else { "" },
                    "enabled": s.is_enabled(p.id()),
                    "open_to_ai": open,
                    "tools": if open { p.tools().len() } else { 0 },
                    "own": i >= self.own.built_in,
                    "installed_from": p.made_by_others(),
                })
            })
            .collect();
        let not_started: Vec<Value> = self
            .own
            .errors
            .iter()
            .map(|e| json!({"file": e.file.display().to_string(), "error": e.error}))
            .collect();
        json!({
            "plugins": list,
            "own_plugins_folder": hubba_wasm::folder(&self.data_dir).display().to_string(),
            "not_started": not_started,
        })
    }

    fn set_plugin_enabled(&mut self, a: &Value) -> Result<Value, String> {
        let want = args::required_str(a, "plugin")?.trim().to_lowercase();
        let on = a
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or("missing required boolean argument `enabled`")?;
        let p = self
            .plugins
            .iter()
            .find(|p| p.id() == want || p.name().to_lowercase() == want)
            .ok_or_else(|| {
                let ids: Vec<&str> = self.plugins.iter().map(|p| p.id()).collect();
                format!("no plugin `{want}`. Plugins: {}", ids.join(", "))
            })?;
        let id = p.id();
        self.settings.update(|s| s.set_enabled(id, on));
        Ok(json!({ "plugin": id, "enabled": on }))
    }

    fn get_settings(&self) -> Value {
        let s = self.settings.get();
        let accent = ACCENTS
            .iter()
            .find(|a| a.0 == s.accent)
            .map_or("Custom", |a| a.1);
        json!({
            "theme": s.theme().id,
            "dark": s.dark,
            "themes": THEMES
                .iter()
                .map(|t| {
                    let mut theme = json!({"id": t.id, "name": t.name, "dark": t.dark});
                    if t.glass.is_some() {
                        let amount = s.amount_of(t);
                        theme["background"] = json!(amount.background);
                        theme["glass"] = json!(amount.glass);
                        theme["own_picture"] = json!(s.own_picture(t).is_some());
                    }
                    theme
                })
                .collect::<Vec<_>>(),
            "dark_theme": s.theme_of(true).id,
            "light_theme": s.theme_of(false).id,
            "quieter_details": quieter(s.strength_of(s.dark)),
            "dark_quieter_details": quieter(s.strength_of(true)),
            "light_quieter_details": quieter(s.strength_of(false)),
            "accent": accent,
            "sidebar_width": s.sidebar_width,
            "sidebar_icons": s.sidebar_icons,
            "check_updates": s.check_updates,
            "show_whats_new": s.show_whats_new,
            "close_to_tray": s.close_to_tray,
            "start_at_login": crate::autostart::is_on(),
            "assistant": s.assistant,
            "assistant_status": s.assistant.then(|| crate::assistant::setup::State::now().text()),
            "version": crate::updater::version_label(),
            "github": crate::updater::repo_url(),
            "data_dir": self.data_dir,
            "ai_apps": self.ai_apps(),
        })
    }

    fn ai_apps(&self) -> Vec<Value> {
        let Ok(launch) = Launch::current(&self.data_dir, &crate::standard_data_dir()) else {
            return Vec::new();
        };
        ai_apps::overview(&launch)
            .iter()
            .filter(|a| a.installed)
            .map(|a| {
                json!({"id": a.target.id(), "name": a.target.name(), "hubba": a.state.label(),
                    "keep_board_up_to_date_text": a.instructions.label()})
            })
            .collect()
    }

    fn update_settings(&mut self, a: &Value) -> Result<Value, String> {
        let mut look = self.settings.get().clone();
        match args::str(a, "theme") {
            Some("dark") => look.dark = true,
            Some("light") => look.dark = false,
            Some(id) => {
                let theme = find_theme(id, None)?;
                look.pick_theme(theme);
                look.dark = theme.dark;
            }
            None => {}
        }
        for (key, dark) in [("dark_theme", true), ("light_theme", false)] {
            if let Some(id) = args::str(a, key) {
                look.pick_theme(find_theme(id, Some(dark))?);
            }
        }
        for (key, dark) in [
            ("quieter_details", look.dark),
            ("dark_quieter_details", true),
            ("light_quieter_details", false),
        ] {
            if let Some(name) = args::str(a, key) {
                let strength = Strength::ALL
                    .into_iter()
                    .find(|s| quieter(*s) == name)
                    .ok_or_else(|| format!("unknown {key} `{name}`"))?;
                look.set_strength(dark, strength);
            }
        }
        let accent = match args::str(a, "accent") {
            Some(name) => Some(
                ACCENTS
                    .iter()
                    .find(|c| c.1.eq_ignore_ascii_case(name))
                    .map(|c| c.0)
                    .ok_or_else(|| format!("unknown accent `{name}`"))?,
            ),
            None => None,
        };
        let range = sidebar::NARROWEST..=sidebar::WIDEST;
        let width = match a.get("sidebar_width").and_then(Value::as_f64) {
            Some(w) if range.contains(&(w as f32)) => Some(w as f32),
            Some(_) => {
                return Err(format!(
                    "sidebar_width goes from {} to {}; for only icons pass sidebar_icons: true",
                    range.start(),
                    range.end()
                ))
            }
            None => None,
        };
        let icons = a.get("sidebar_icons").and_then(Value::as_bool);
        let check = a.get("check_updates").and_then(Value::as_bool);
        let news = a.get("show_whats_new").and_then(Value::as_bool);
        let assistant = a.get("assistant").and_then(Value::as_bool);
        let tray = a.get("close_to_tray").and_then(Value::as_bool);
        if let Some(on) = a.get("start_at_login").and_then(Value::as_bool) {
            crate::autostart::set(on, &self.data_dir)?;
        }
        let old_picture = self.change_glass(a, &mut look)?;
        self.settings.update(|s| {
            if let Some(w) = width {
                s.sidebar_width = w;
            }
            if let Some(i) = icons {
                s.sidebar_icons = i;
            }
            if let Some(on) = assistant {
                s.assistant = on;
            }
            if let Some(t) = tray {
                s.close_to_tray = t;
            }
            s.dark = look.dark;
            s.dark_theme = look.dark_theme;
            s.light_theme = look.light_theme;
            s.strength = look.strength;
            s.light_strength = look.light_strength;
            s.looks = look.looks;
            if let Some(c) = accent {
                s.accent = c;
            }
            if let Some(c) = check {
                s.check_updates = c;
            }
            if let Some(on) = news {
                s.show_whats_new = on;
            }
        });
        if let Some(old) = old_picture {
            backgrounds::remove(&self.data_dir, &old);
        }
        Ok(self.get_settings())
    }

    /// The picture and the glass of a theme. Returns a picture that is no longer used, to be
    /// removed once the settings are saved.
    fn change_glass(&self, a: &Value, look: &mut Settings) -> Result<Option<String>, String> {
        let mut amounts = [None; 2];
        for (amount, key) in amounts.iter_mut().zip(["background", "glass"]) {
            *amount = match a.get(key).and_then(Value::as_f64) {
                Some(n) if (0.0..=100.0).contains(&n) => Some(n.round() as u8),
                Some(_) => return Err(format!("{key} goes from 0 to 100")),
                None => None,
            };
        }
        let picture = args::str(a, "background_picture");
        if amounts == [None; 2] && picture.is_none() {
            return Ok(None);
        }
        let theme = match args::str(a, "background_theme") {
            Some(id) => find_theme(id, None)?,
            None => look.theme(),
        };
        if theme.glass.is_none() {
            return Err(format!(
                "the theme `{}` has no picture and no glass",
                theme.id
            ));
        }
        let picture = match picture {
            None => None,
            Some("theme" | "") => Some(None),
            Some(file) => {
                let name = backgrounds::add(&self.data_dir, theme.id, Path::new(file))?;
                Some(Some(name))
            }
        };
        let old = look.own_picture(theme).map(str::to_owned);
        let changed = picture.is_some();
        look.change_look(theme, |l| {
            l.background = amounts[0].or(l.background);
            l.glass = amounts[1].or(l.glass);
            if let Some(picture) = picture {
                l.picture = picture;
            }
        });
        Ok(old.filter(|_| changed))
    }

    fn list_shortcuts(&self) -> Value {
        let all = all_shortcuts(&self.plugins);
        let now = Bindings::new(&all, &self.settings.get().shortcuts);
        let list: Vec<Value> = all
            .iter()
            .map(|s| {
                let keys: Vec<String> = now.get(s).iter().map(Keys::to_string).collect();
                json!({"id": s.id, "does": s.name, "keys": keys, "default_keys": s.defaults})
            })
            .collect();
        json!({ "shortcuts": list })
    }

    fn set_shortcut(&mut self, a: &Value) -> Result<Value, String> {
        let id = args::required_str(a, "id")?.trim();
        let text = args::required_str(a, "keys")?.trim();
        let take_over = a.get("take_over").and_then(Value::as_bool) == Some(true);
        let all = all_shortcuts(&self.plugins);
        let s = all.iter().find(|s| s.id == id).ok_or_else(|| {
            let ids: Vec<&str> = all.iter().map(|s| s.id).collect();
            format!("no shortcut `{id}`. Shortcuts: {}", ids.join(", "))
        })?;
        let default = text.eq_ignore_ascii_case("default");
        let wanted = if default {
            s.default_keys()
        } else if text.eq_ignore_ascii_case("none") {
            Vec::new()
        } else {
            let keys = Keys::parse(text).ok_or_else(|| {
                format!("can't read the keys `{text}`; write them like \"Ctrl+Shift+K\"")
            })?;
            keys.allowed_for(s)
                .map_err(|why| format!("{text} can't be used: {why}"))?;
            vec![keys]
        };
        let now = Bindings::new(&all, &self.settings.get().shortcuts);
        if let Some(other) = wanted.iter().find_map(|k| now.clash(&all, s, *k)) {
            if !take_over {
                return Err(format!(
                    "{} already has those keys ({}). Ask the person, then pass `take_over`: true to move them",
                    other.id, other.name
                ));
            }
        }
        self.settings.update(|settings| {
            if default {
                shortcuts::reset(&all, &mut settings.shortcuts, s);
            } else {
                shortcuts::set(&all, &mut settings.shortcuts, s, wanted.first().copied());
            }
        });
        Ok(self.list_shortcuts())
    }

    /// Show, hide or quit the running window (through the same local port a second start uses).
    fn suggest_plugin(&self, a: &Value) -> Result<Value, String> {
        let link = args::required_str(a, "link")?;
        let link =
            hubba_wasm::suggest::Suggestions::open(&self.data_dir).suggest(link, &self.data_dir)?;
        Ok(json!({
            "suggested": format!("github.com/{link}"),
            "next": "Not installed yet. Tell the person: the suggestion is at the top of the hubba window; Look at it shows what the plugin wants, and only they can press Install.",
        }))
    }

    fn window(&self, a: &Value) -> Result<Value, String> {
        use crate::tray::Request;
        let action = args::str(a, "action").unwrap_or("");
        let r = match action {
            "show" => Request::Show,
            "hide" => Request::Hide,
            "quit" => Request::Quit,
            _ => return Err("`action` must be show, hide or quit".into()),
        };
        if crate::instance::send(&self.data_dir, r) {
            Ok(json!({ "done": action }))
        } else {
            Err("the hubba window isn't running; the user can start hubba from the app menu".into())
        }
    }

    /// Handle one JSON-RPC message. Returns the response, or `None` for notifications.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        id.as_ref()?; // notifications (no id) get no answer

        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let asked = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let version = if SUPPORTED_VERSIONS.contains(&asked) {
                    asked
                } else {
                    SUPPORTED_VERSIONS[0]
                };
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": {"name": "hubba", "version": crate::updater::version_label(), "pluginApi": hubba_core::API_VERSION},
                    "instructions": self.instructions()
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.tool_list()})),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                Ok(match self.call_tool(name, args) {
                    Ok(v) => tool_content(v),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            "resources/list" => Ok(json!({"resources": []})),
            "prompts/list" => Ok(json!({"prompts": []})),
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, message)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
            }
        })
    }
}

/// Serve until stdin closes. Settings are re-read before every message, so switching a
/// plugin off (here or in the window) applies right away; the client is told the tool
/// list changed.
pub fn serve(ctx: &PluginContext) {
    let mut server = Server::new(ctx);
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    let mut on = server.enabled_ids();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reloaded = server.reload_own();
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch.iter().filter_map(|m| server.handle(m)).collect();
                (!r.is_empty()).then_some(Value::Array(r))
            }
            Ok(msg) => server.handle(&msg),
            Err(e) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}),
            ),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
        }
        let now = server.enabled_ids();
        if now != on || reloaded {
            on = now;
            let _ = writeln!(
                out,
                "{}",
                json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
            );
        }
        let _ = out.flush();
    }
}

/// A tool's JSON answer as MCP content. Pictures a tool returns under `mcp_images`
/// (`[{"data": <base64>, "mime_type": "image/png"}]`) become image content, so the agent
/// sees the picture itself; the rest is the usual JSON text. A plain string (e.g. the
/// guide) is sent as it is, so line breaks stay line breaks.
fn tool_content(mut v: Value) -> Value {
    if let Value::String(text) = v {
        return json!({ "content": [{"type": "text", "text": text}], "isError": false });
    }
    let images = v
        .as_object_mut()
        .and_then(|o| o.remove("mcp_images"))
        .and_then(|i| match i {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .unwrap_or_default();
    let mut content =
        vec![json!({"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()})];
    for img in images {
        if let Some(data) = img.get("data").and_then(Value::as_str) {
            let mime = img
                .get("mime_type")
                .and_then(Value::as_str)
                .unwrap_or("image/png");
            content.push(json!({"type": "image", "data": data, "mimeType": mime}));
        }
    }
    json!({ "content": content, "structuredContent": v, "isError": false })
}

#[cfg(test)]
mod tests {
    #[test]
    fn pictures_become_image_content() {
        let r = super::tool_content(serde_json::json!({
            "id": "abc", "mcp_images": [{"data": "QUJD", "mime_type": "image/png"}]
        }));
        assert_eq!(r["content"][1]["type"], "image");
        assert_eq!(r["content"][1]["data"], "QUJD");
        assert!(r["structuredContent"].get("mcp_images").is_none());
        assert!(r["content"][0]["text"].as_str().unwrap().contains("abc"));
    }

    use super::*;

    fn call(server: &mut Server, method: &str, params: Value) -> Value {
        server
            .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .unwrap()
    }

    fn tool(server: &mut Server, name: &str, args: Value) -> Value {
        call(
            server,
            "tools/call",
            json!({"name": name, "arguments": args}),
        )["result"]
            .clone()
    }

    fn names(server: &mut Server) -> Vec<String> {
        call(server, "tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hubba-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn mcp_session() {
        let dir = temp("session");
        let mut server = Server::new(&PluginContext::new(&dir));

        let init = call(
            &mut server,
            "initialize",
            json!({"protocolVersion": "2025-06-18"}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(server
            .handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none());

        let n = names(&mut server);
        assert!(n.iter().any(|t| t == "tasks_create_task"));
        assert!(n.iter().any(|t| t == "hubba_search"));

        let r = tool(
            &mut server,
            "tasks_create_task",
            json!({"title": "Tömma kattlådan"}),
        );
        assert_eq!(r["isError"], false);
        let r = tool(&mut server, "hubba_search", json!({"query": "låda katt"}));
        assert_eq!(r["structuredContent"]["found"], 1);
        // Nothing typed: what the search bar starts with (T-254).
        let start = tool(&mut server, "hubba_search", json!({"query": ""}));
        let groups = &start["structuredContent"]["groups"];
        assert_eq!(groups[0]["title"], "Changed since yesterday", "{start}");
        assert_eq!(groups[0]["results"][0]["plugin"], "tasks");
        assert_eq!(
            r["structuredContent"]["results"][0]["title"],
            "Tömma kattlådan"
        );
        assert_eq!(tool(&mut server, "nope", json!({}))["isError"], true);
        let r = call(&mut server, "bogus/method", json!({}));
        assert_eq!(r["error"]["code"], -32601);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // decodes a picture
    fn an_ai_can_change_a_themes_picture_and_glass() {
        let dir = temp("glass");
        let mut server = Server::new(&PluginContext::new(&dir));
        let set = |server: &mut Server, args| tool(server, "hubba_update_settings", args);
        let fjord = |server: &mut Server| {
            let all = server.get_settings()["themes"].clone();
            let all = all.as_array().unwrap().clone();
            all.into_iter().find(|t| t["id"] == "fjord").unwrap()
        };
        let r = set(&mut server, json!({"glass": 20}));
        assert_eq!(r["isError"], true, "hubba dark has none");
        let r = set(
            &mut server,
            json!({"glass": 20, "background_theme": "fjord"}),
        );
        assert_eq!(r["isError"], false);
        let now = fjord(&mut server);
        assert_eq!(
            (&now["glass"], &now["background"]),
            (&json!(20), &json!(100))
        );
        assert_eq!(
            set(&mut server, json!({"theme": "fjord", "background": 101}))["isError"],
            true
        );

        let file = dir.join("mine.png");
        image::RgbImage::new(400, 300).save(&file).unwrap();
        let own = json!({"theme": "fjord", "background_picture": file.to_str().unwrap()});
        assert_eq!(set(&mut server, own)["isError"], false);
        assert_eq!(fjord(&mut server)["own_picture"], true);
        assert_eq!(fjord(&mut server)["glass"], 20, "kept");
        let copies = || std::fs::read_dir(dir.join("backgrounds")).unwrap().count();
        assert_eq!(copies(), 1);
        set(&mut server, json!({"background_picture": "theme"}));
        assert_eq!(fjord(&mut server)["own_picture"], false);
        assert_eq!(copies(), 0, "the copy is gone with it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plugin from someone else says nothing to an AI until the person let it.
    #[test]
    fn a_plugin_from_someone_else_waits_for_a_yes() {
        const TESTKIT: &[u8] = include_bytes!("../../hubba-wasm/tests/fixtures/testkit-api1.wasm");
        let dir = temp("open-to-ai");
        let folder = hubba_wasm::folder(&dir);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("testkit.wasm"), TESTKIT).unwrap();
        let list = json!({"plugins": {"testkit": {
            "repo": {"id": 7, "owner_id": 70, "name": "mallory/testkit"},
            "sha256": hubba_wasm::github::sha256(TESTKIT),
        }}});
        std::fs::write(folder.join("installed.json"), list.to_string()).unwrap();
        let mut server = Server::new(&PluginContext::new(&dir));
        assert!(server.own.errors.is_empty(), "{:?}", server.own.errors);

        assert!(!names(&mut server).iter().any(|t| t.starts_with("testkit")));
        let r = tool(&mut server, "testkit_echo", json!({}));
        let text = r["content"][0]["text"].as_str().unwrap();
        assert_eq!(r["isError"], true);
        assert!(text.contains("only they can"), "{text}");
        let hits = |server: &mut Server| {
            tool(server, "hubba_search", json!({"query": "First item"}))["structuredContent"]
                ["results"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(hits(&mut server), 0);
        assert!(!server.guide().contains("Only for tests"));
        assert!(!server.instructions().contains("Testkit"));
        let list = server.list_plugins();
        let it = list["plugins"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(
            (&it["id"], &it["open_to_ai"]),
            (&json!("testkit"), &json!(false))
        );
        assert!(!it.to_string().contains("Misbehaves"));

        // The person switches it on in the window: heard at once.
        let before = server.enabled_ids();
        hubba_wasm::permissions::Permissions::open(&dir).let_ai_use("testkit", true);
        assert_ne!(server.enabled_ids(), before);
        assert!(names(&mut server).iter().any(|t| t == "testkit_echo"));
        assert_eq!(hits(&mut server), 1);
        assert!(server.guide().contains("Only for tests"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plugins_on_and_off() {
        let dir = temp("plugins");
        let mut server = Server::new(&PluginContext::new(&dir));
        let r = tool(&mut server, "hubba_list_plugins", json!({}));
        let list = r["structuredContent"]["plugins"]
            .as_array()
            .unwrap()
            .clone();
        assert!(list
            .iter()
            .any(|p| p["id"] == "tasks" && p["enabled"] == true));

        // A wrong name on a plugin that is on says so and lists the real ones.
        let r = tool(&mut server, "tasks_create", json!({}));
        assert_eq!(r["isError"], true);
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("unknown tool `tasks_create`"), "{text}");
        assert!(text.contains("tasks_create_task"), "{text}");

        let on_before = server.enabled_ids();
        let r = tool(
            &mut server,
            "hubba_set_plugin_enabled",
            json!({"plugin": "Tasks", "enabled": false}),
        );
        assert_eq!(r["isError"], false);
        assert_ne!(server.enabled_ids(), on_before);
        assert!(!names(&mut server).iter().any(|t| t.starts_with("tasks_")));
        let r = tool(&mut server, "tasks_list_tasks", json!({}));
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("switched off"));
        // The window sees the same file.
        let s = crate::settings::open(&PluginContext::new(&dir));
        assert!(!s.get().is_enabled("tasks"));

        tool(
            &mut server,
            "hubba_set_plugin_enabled",
            json!({"plugin": "tasks", "enabled": true}),
        );
        assert!(names(&mut server).iter().any(|t| t == "tasks_list_tasks"));
        let r = tool(
            &mut server,
            "hubba_set_plugin_enabled",
            json!({"plugin": "nope", "enabled": true}),
        );
        assert_eq!(r["isError"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ai_can_suggest_a_plugin_but_not_install_it() {
        let dir = temp("suggest");
        let mut server = Server::new(&PluginContext::new(&dir));
        let link = json!({"link": "https://github.com/example/hubba-weather"});
        let r = tool(&mut server, "hubba_suggest_plugin", link);
        assert_eq!(r["isError"], false);
        let mut all = hubba_wasm::suggest::Suggestions::open(&dir);
        assert_eq!(all.waiting().len(), 1);
        assert!(hubba_wasm::install::installed(&dir).is_empty());

        let r = tool(
            &mut server,
            "hubba_suggest_plugin",
            json!({"link": "example.com"}),
        );
        assert_eq!(r["isError"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_ai_is_told_how_to_use_hubba() {
        let dir = temp("guide");
        let mut server = Server::new(&PluginContext::new(&dir));
        let init = call(&mut server, "initialize", json!({}));
        let text = init["result"]["instructions"].as_str().unwrap().to_owned();
        assert!(
            crate::guide::units(&text) <= crate::guide::MAX_INSTRUCTIONS,
            "{text}"
        );
        assert!(text.contains("Tasks (tasks_* tools): "), "{text}");
        assert!(text.contains("\"in_progress\""), "{text}");
        assert!(text.contains("tasks_add_note"), "{text}");
        assert!(text.contains("tasks_add_image"), "{text}");
        assert!(text.contains("Devices (devices_* tools): "), "{text}");
        assert!(
            !text.contains("Also here"),
            "every built-in plugin fits: {text}"
        );
        assert!(text.contains("call hubba_guide"), "{text}");

        // The whole guide comes back as plain text, not JSON.
        let r = tool(&mut server, "hubba_guide", json!({}));
        assert_eq!(r["isError"], false);
        assert!(r.get("structuredContent").is_none());
        let guide = r["content"][0]["text"].as_str().unwrap();
        assert!(
            guide.starts_with("# hubba: guide for AI assistants\n"),
            "{guide}"
        );
        assert!(guide.contains("## Tasks (tasks_* tools)\n"), "{guide}");
        assert!(guide.contains("### Two kinds of notes"), "{guide}");
        assert!(!guide.contains("## Switched off"), "{guide}");

        // A switched-off plugin is only named, and new connections aren't told about it.
        tool(
            &mut server,
            "hubba_set_plugin_enabled",
            json!({"plugin": "devices", "enabled": false}),
        );
        let r = tool(&mut server, "hubba_guide", json!({}));
        let guide = r["content"][0]["text"].as_str().unwrap();
        assert!(guide.contains("## Switched off\n\nDevices:"), "{guide}");
        assert!(!guide.contains("devices_run_command"), "{guide}");
        let init = call(&mut server, "initialize", json!({}));
        let text = init["result"]["instructions"].as_str().unwrap();
        assert!(!text.contains("Devices ("), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Small models lean on tool descriptions: every tool says what it does in a length
    /// every app keeps (Claude Code cuts descriptions after 2048 characters), and every
    /// argument says what to give (a description or a fixed list of values).
    #[test]
    fn every_tool_and_argument_is_explained() {
        let dir = temp("explained");
        let mut server = Server::new(&PluginContext::new(&dir));
        let list = call(&mut server, "tools/list", json!({}));
        for t in list["result"]["tools"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            let d = t["description"].as_str().unwrap();
            assert!(d.len() > 20, "{name}: describe what the tool does");
            assert!(
                crate::guide::units(d) <= 2048,
                "{name}: description too long"
            );
            assert_eq!(t["inputSchema"]["type"], "object", "{name}");
            let props = t["inputSchema"]["properties"].as_object();
            for (arg, schema) in props.into_iter().flatten() {
                assert!(
                    schema.get("description").is_some() || schema.get("enum").is_some(),
                    "{name}: argument `{arg}` needs a \"description\""
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The defaults never clash and are keys the user could pick too.
    #[test]
    fn default_shortcuts_are_sound() {
        let dir = temp("shortcut-defaults");
        let server = Server::new(&PluginContext::new(&dir));
        let all = all_shortcuts(&server.plugins);
        let now = Bindings::new(&all, &shortcuts::Saved::new());
        for s in &all {
            assert_eq!(now.get(s).len(), s.defaults.len(), "{}", s.id);
            assert_eq!(all.iter().filter(|o| o.id == s.id).count(), 1, "{}", s.id);
            for k in now.get(s) {
                assert_eq!(k.allowed_for(s), Ok(()), "{}", s.id);
                assert_eq!(now.clash(&all, s, *k), None, "{}", s.id);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn change_a_shortcut() {
        fn keys(r: &Value, id: &str) -> Value {
            let list = r["structuredContent"]["shortcuts"].as_array().unwrap();
            list.iter().find(|s| s["id"] == id).unwrap()["keys"].clone()
        }
        let dir = temp("shortcuts");
        let mut server = Server::new(&PluginContext::new(&dir));
        let mut set = |args: Value| tool(&mut server, "hubba_set_shortcut", args);
        let r = set(json!({"id": "tasks.undo", "keys": "ctrl+u"}));
        assert_eq!(keys(&r, "tasks.undo"), json!(["Ctrl+U"]));
        let r = set(json!({"id": "tasks.undo", "keys": "Ctrl+K"}));
        assert_eq!(r["isError"], true);
        assert!(r.to_string().contains("hubba.search"), "{r}");
        let r = set(json!({"id": "tasks.undo", "keys": "Ctrl+K", "take_over": true}));
        assert_eq!(keys(&r, "tasks.undo"), json!(["Ctrl+K"]));
        assert_eq!(keys(&r, "hubba.search"), json!([]));
        let r = set(json!({"id": "tasks.undo", "keys": "default"}));
        assert_eq!(keys(&r, "hubba.search"), json!(["Ctrl+K"]));
        for bad in ["Ctrl+C", "banana", ""] {
            let r = set(json!({"id": "tasks.undo", "keys": bad}));
            assert_eq!(r["isError"], true, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_settings() {
        let dir = temp("settings");
        let mut server = Server::new(&PluginContext::new(&dir));
        let r = tool(&mut server, "hubba_get_settings", json!({}));
        assert_eq!(r["structuredContent"]["theme"], "hubba-dark");
        assert_eq!(
            r["structuredContent"]["github"],
            "https://github.com/Nidllah/hubba"
        );
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"theme": "light", "accent": "teal", "check_updates": false, "show_whats_new": false}),
        );
        let s = &r["structuredContent"];
        assert_eq!(s["theme"], "hubba-light");
        assert_eq!(s["accent"], "Teal");
        assert_eq!(s["check_updates"], false);
        assert_eq!(s["show_whats_new"], false);
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"theme": "fjord", "quieter_details": "a_lot"}),
        );
        assert_eq!(r["structuredContent"]["theme"], "fjord");
        assert_eq!(r["structuredContent"]["dark"], true);
        assert_eq!(r["structuredContent"]["quieter_details"], "a_lot");
        // Both modes can be set up without leaving the one in use.
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"light_theme": "folio", "light_quieter_details": "a_little"}),
        );
        let s = &r["structuredContent"];
        assert_eq!(s["theme"], "fjord");
        assert_eq!(s["light_theme"], "folio");
        assert_eq!(s["quieter_details"], "a_lot");
        assert_eq!(s["light_quieter_details"], "a_little");
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"light_theme": "fjord"}),
        );
        assert_eq!(r["isError"], true, "a dark theme");
        let mut theme = |id: &str| {
            let r = tool(&mut server, "hubba_update_settings", json!({"theme": id}));
            r["structuredContent"]["theme"].clone()
        };
        assert_eq!(theme("light"), "folio");
        assert_eq!(theme("dark"), "fjord", "the dark theme picked last");
        assert_eq!(theme("banana"), Value::Null);
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"close_to_tray": false}),
        );
        assert_eq!(r["structuredContent"]["close_to_tray"], false);
        assert_eq!(
            r["structuredContent"]["assistant"], false,
            "off from the start"
        );
        assert_eq!(r["structuredContent"]["assistant_status"], Value::Null);
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"assistant": true}),
        );
        assert_eq!(r["structuredContent"]["assistant"], true);
        assert!(r["structuredContent"]["assistant_status"].is_string());
        // No window is running in a test.
        let r = tool(&mut server, "hubba_window", json!({"action": "show"}));
        assert_eq!(r["isError"], true);
        let r = tool(
            &mut server,
            "hubba_update_settings",
            json!({"accent": "pink"}),
        );
        assert_eq!(r["isError"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
