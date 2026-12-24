//! # hubba-plugin: your own hubba plugin, in Rust
//!
//! A plugin made with this crate is one `.wasm` file. Put it in the `my-plugins` folder of
//! hubba's data folder (`hubba where` prints it); an open hubba loads it within a second.
//! Updates of hubba never touch that folder, and every plugin API version keeps working, so your plugin survives
//! updates.
//!
//! The plugin runs in a sandbox: it can save JSON files in its own data folder, offer
//! tools to AI agents (MCP) and items to the search bar, and draw its own page with
//! hubba's widgets ([`Ui`]). Nothing else, unless hubba offers it here.
//!
//! ```ignore
//! use hubba_plugin::{json, register, Info, JsonStore, Plugin, Tool, ToolResult, Value};
//!
//! #[derive(serde::Serialize, serde::Deserialize, Default)]
//! struct Data { count: u64 }
//!
//! struct Counter { data: JsonStore<Data> }
//!
//! impl Plugin for Counter {
//!     fn info() -> Info {
//!         Info { id: "counter", name: "Counter", ..Info::default() }
//!     }
//!     fn new() -> Self {
//!         Self { data: JsonStore::open("data.json") }
//!     }
//!     fn refresh(&mut self) {
//!         self.data.reload_if_changed();
//!     }
//!     fn tools(&self) -> Vec<Tool> {
//!         vec![Tool::new("add", "Add one to the counter. Returns the new count.", json!({"type": "object"}))]
//!     }
//!     fn call_tool(&mut self, name: &str, _args: Value) -> ToolResult {
//!         match name {
//!             "add" => Ok(json!(self.data.update(|d| { d.count += 1; d.count }))),
//!             _ => Err(format!("unknown tool: {name}")),
//!         }
//!     }
//! }
//!
//! register!(Counter);
//! ```
//!
//! Build it with `cargo build --release --target wasm32-unknown-unknown`. The whole
//! walk-through is in `examples/plugins/README.md` in the hubba repository.

pub mod http;
mod store;
mod sys;
mod ui;
pub mod ws;

#[doc(hidden)]
pub mod __private;

pub use serde;
pub use serde_json::{self, json, Value};
pub use store::JsonStore;
pub use ui::{Text, Ui};

/// The plugin API version this crate speaks (see `ABI.md`).
pub const API_VERSION: i32 = 1;

/// What a plugin says about itself. Only `id` and `name` are required:
///
/// ```ignore
/// Info { id: "weather", name: "Weather", icon: "☀", ..Info::default() }
/// ```
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Info {
    /// Stable, short id: 1-32 characters `a-z`, `0-9`, `_`, starting with a letter. Used for
    /// the data folder and tool names. **Never change it**, or the plugin loses its data.
    pub id: &'static str,
    /// Name shown in the sidebar.
    pub name: &'static str,
    /// A short symbol or letter for the sidebar.
    pub icon: &'static str,
    /// One sentence about what the plugin does.
    pub description: &'static str,
    /// What an AI agent should know to use the tools well, in short plain sentences. The
    /// first paragraph is sent to every AI that connects; keep it to a few lines.
    pub guide: &'static str,
    /// `true` if the plugin has a section on the Settings page ([`Plugin::settings_ui`]).
    pub has_settings: bool,
    /// Host names the plugin wants to reach over the network, e.g.
    /// `&["api.open-meteo.com", "homeassistant.local"]`. Only these, and only after the
    /// user allowed each one (see [`http`] and [`ws`]). Plain `http://` is asked about separately, with
    /// a warning: use `https://` where you can.
    pub net: &'static [&'static str],
    /// The user's own servers the plugin works with, such as their Home Assistant. hubba
    /// asks the user for the address and key, and the plugin never sees the key.
    pub logins: &'static [Login],
    /// Addresses the plugin shows finished web pages from, with [`Ui::web_page`]. Only
    /// these, and only after the user allowed each one. Needs hubba 0.2.32. Build your page
    /// from hubba's own widgets if you can: a web page is for when a good one already
    /// exists.
    pub web: &'static [WebAddress],
}

/// An address the plugin shows web pages from ([`Info::web`]):
///
/// ```ignore
/// web: &[WebAddress {
///     address: "https://www.example.com",
///     also: &["cdn.example.net"],
/// }],
/// ```
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct WebAddress {
    /// `https://www.example.com`, without a path: the page can go anywhere on that address
    /// and nowhere else. Or `login:<key>`: the address the user gave for that one of your
    /// [`Info::logins`]. (Only the address. The user signs in on the page itself.)
    pub address: &'static str,
    /// Other hosts its pages load things from (pictures, scripts, maps), if they do. Each
    /// name covers its subdomains, and so does the host in `address`. The user sees the
    /// list; anything else a page asks for is blocked.
    pub also: &'static [&'static str],
}

/// Something the user logs in to ([`Info::logins`]). hubba asks for the address and the key,
/// keeps them, and puts them into the plugin's requests:
///
/// ```ignore
/// Login {
///     key: "home",
///     name: "Home Assistant",
///     address: "http://homeassistant.local:8123",
///     secret: "Long-lived access token",
///     help: "In Home Assistant: your profile, Security, Long-lived access tokens.",
///     header: "Authorization: Bearer {secret}",
///     first_message: r#"{"type": "auth", "access_token": "{secret}"}"#,
/// }
/// ```
///
/// Leave out what your server doesn't need with `..Login::EMPTY`. (`..Login::default()` doesn't
/// compile inside `logins: &[..]`.)
///
/// Then ask for `login:home/api/states` with [`http`], or connect to
/// `login:home/api/websocket` with [`ws`]. Until the user has logged in, that ends with an
/// error whose [`http::HttpError::permission`] is `Some("ask")`.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Login {
    /// Your name for it, as in `login:<key>/<path>`: `a-z`, `0-9`, `_`. Never change it, or
    /// the user has to log in again.
    pub key: &'static str,
    /// What it is a login to, shown to the user.
    pub name: &'static str,
    /// The address most people have, as a suggestion. May be empty.
    pub address: &'static str,
    /// What the server calls its key. Empty: ask only for the address.
    pub secret: &'static str,
    /// Where to find the key, in one line.
    pub help: &'static str,
    /// The header that carries the key, with `{secret}` where it goes.
    pub header: &'static str,
    /// What to say first on every [`ws`] connection, with `{secret}` where the key goes.
    /// For servers that want it there and not in a header.
    pub first_message: &'static str,
}

impl Login {
    /// Nothing filled in, for `..Login::EMPTY`.
    pub const EMPTY: Self = Self {
        key: "",
        name: "",
        address: "",
        secret: "",
        help: "",
        header: "",
        first_message: "",
    };
}

/// A tool an AI agent can call (exposed over MCP as `<plugin id>_<name>`).
#[derive(Clone, Debug, serde::Serialize)]
pub struct Tool {
    /// snake_case, unique within the plugin.
    pub name: String,
    /// What the tool does and what it returns, written for an AI. Be concrete.
    pub description: String,
    /// JSON Schema of the arguments (an object schema).
    pub input_schema: Value,
}

impl Tool {
    pub fn new(name: &str, description: &str, input_schema: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

/// Something the plugin offers to hubba's search bar.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct SearchItem {
    /// Handed back to [`Plugin::open_item`] when the user picks it.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// Searchable but not shown.
    pub keywords: String,
    /// Typing `@scope` in the search keeps only items with that scope.
    pub scopes: Vec<String>,
}

/// Something hubba's search bar (Ctrl+K) can do in the plugin.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Action {
    /// Handed back to [`Plugin::run_action`] when the user picks it.
    pub id: String,
    /// What happens, starting with the verb: "Turn off the lamps".
    pub title: String,
    /// Searchable but not shown.
    pub keywords: String,
}

/// How the plugin's sidebar entry looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavStatus {
    #[default]
    Idle,
    /// Faint green with one dash per item (at most 5): something is live.
    Active(u32),
    /// A small "!": the plugin wants the user.
    Attention,
}

/// A tool's answer: JSON on success, a message for the AI on error.
pub type ToolResult = Result<Value, String>;

/// Everything a plugin can do. Only [`Plugin::info`] and [`Plugin::new`] are required.
pub trait Plugin: Sized + 'static {
    /// Who the plugin is. Called before [`Plugin::new`].
    fn info() -> Info;

    /// Create the plugin: open its files ([`JsonStore::open`]).
    fn new() -> Self;

    /// Called before every tool call and about once a second in the window. Reload files
    /// that another process (hubba's MCP server) may have changed:
    /// `self.data.reload_if_changed();`
    fn refresh(&mut self) {}

    /// Tools for AI agents. Always the same list: hubba asks once, on a copy of the plugin
    /// that has no saved data. For things that vary, use an argument.
    fn tools(&self) -> Vec<Tool> {
        Vec::new()
    }

    /// Run one of [`Plugin::tools`]. `args` is a JSON object (see [`args`]).
    fn call_tool(&mut self, name: &str, _args: Value) -> ToolResult {
        Err(format!("unknown tool: {name}"))
    }

    /// Everything to show in hubba's search bar.
    fn search_items(&self) -> Vec<SearchItem> {
        Vec::new()
    }

    /// A number that changes whenever [`Plugin::search_items`] would change, e.g.
    /// [`JsonStore::generation`]. `None` = ask again after every refresh.
    fn search_revision(&self) -> Option<u64> {
        None
    }

    /// The user picked one of the plugin's search results.
    fn open_item(&mut self, _item_id: &str) {}

    /// What the search bar can do in the plugin right now, at most 50. `on_page`: the
    /// plugin's page is the one shown. Enter does it at once, so only offer what the user
    /// can undo or do the other way again. An AI doesn't see these: make each one a tool too.
    fn actions(&self, _on_page: bool) -> Vec<Action> {
        Vec::new()
    }

    /// The user picked one of [`Plugin::actions`]; the plugin's page is shown now.
    fn run_action(&mut self, _action_id: &str) {}

    /// Show the start view.
    fn go_home(&mut self) {}

    /// Where on its page the plugin is (for the back/forward buttons). Empty = start view.
    fn location(&self) -> String {
        String::new()
    }

    /// Go back to a place [`Plugin::location`] returned earlier.
    fn go_to_location(&mut self, location: &str) {
        if location.is_empty() {
            self.go_home();
        } else {
            self.open_item(location);
        }
    }

    /// The sidebar entry's look.
    fn nav_status(&self) -> NavStatus {
        NavStatus::Idle
    }

    /// The user switched the plugin off.
    fn switched_off(&mut self) {}

    /// Draw the plugin's page, every frame while it is shown (see [`Ui`]). A plugin that
    /// draws nothing gets a page listing its tools.
    fn ui(&mut self, _ui: &mut Ui) {}

    /// Draw the plugin's section on the Settings page. Needs `has_settings: true` in
    /// [`Plugin::info`].
    fn settings_ui(&mut self, _ui: &mut Ui) {}
}

/// Milliseconds since 1970-01-01 UTC. (`std::time::SystemTime::now()` doesn't work in a
/// plugin: there is no clock in the sandbox.)
pub fn now_ms() -> i64 {
    sys::now_ms()
}

/// 64 random bits, e.g. for ids. Not for cryptography.
pub fn random_u64() -> u64 {
    sys::random()
}

/// Ask hubba's window to redraw soon.
pub fn request_repaint() {
    sys::request_repaint();
}

/// Write to hubba's log (stderr of the hubba process).
pub fn log_info(text: &str) {
    sys::log(2, text);
}

/// Write a warning to hubba's log.
pub fn log_warning(text: &str) {
    sys::log(1, text);
}

/// Write an error to hubba's log.
pub fn log_error(text: &str) {
    sys::log(0, text);
}

/// Helpers for reading tool arguments.
pub mod args {
    use serde_json::Value;

    pub fn str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
        args.get(key).and_then(Value::as_str)
    }

    pub fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
        str(args, key).ok_or_else(|| format!("missing required string argument `{key}`"))
    }

    pub fn i64(args: &Value, key: &str) -> Option<i64> {
        args.get(key).and_then(Value::as_i64)
    }

    pub fn bool(args: &Value, key: &str) -> Option<bool> {
        args.get(key).and_then(Value::as_bool)
    }

    pub fn string_list(args: &Value, key: &str) -> Option<Vec<String>> {
        args.get(key).and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
    }
}

/// Make the type a hubba plugin. Write it once, after `impl Plugin for YourType`:
///
/// ```ignore
/// hubba_plugin::register!(Counter);
/// ```
#[macro_export]
macro_rules! register {
    ($plugin:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn hubba_api_version() -> i32 {
            $crate::API_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn hubba_call(input_len: i32) -> i32 {
            ::std::thread_local! {
                static PLUGIN: ::core::cell::RefCell<::core::option::Option<$plugin>> =
                    const { ::core::cell::RefCell::new(::core::option::Option::None) };
            }
            PLUGIN.with(|p| $crate::__private::call::<$plugin>(p, input_len))
        }
    };
}

#[cfg(test)]
mod tests {
    use super::{Info, Login};

    /// Mostly that it compiles: `..Login::default()` doesn't, here.
    #[test]
    fn a_login_names_only_what_the_server_needs() {
        fn info() -> Info {
            Info {
                logins: &[Login {
                    key: "printer",
                    header: "X-Api-Key: {secret}",
                    ..Login::EMPTY
                }],
                ..Info::default()
            }
        }
        assert_eq!(info().logins[0].first_message, "");
    }
}
