//! # hubba-core
//!
//! Everything a plugin needs lives here:
//!
//! - [`Plugin`]: the trait every feature implements (UI, search items, agent tools).
//! - [`PluginContext`]: what the app hands a plugin when it starts (where to store data).
//! - [`JsonStore`]: simple, safe, local JSON storage that picks up changes made by
//!   other processes (for example the MCP server writing while the window is open).
//! - [`edit`]: how text fields are left (saved, or put back with Esc), the same everywhere.
//! - [`exe`]: where the running hubba is.
//! - [`focus`]: moving through hubba with Tab.
//! - [`history`]: old versions of data files, few and compressed.
//! - [`search`]: the fuzzy, word-order-independent matcher used by the global search bar.
//! - [`shortcuts`]: keyboard shortcuts the user can change.
//! - [`sync`]: hand data to other devices (via the devices plugin) and merge theirs.
//! - [`web_page`]: a web page inside a plugin's page.
//! - [`theme`]: colours and small widgets so plugins look like the rest of the app.
//!
//! Plugins depend only on this crate. `egui` and `serde_json` are re-exported so plugins
//! always use the same versions as the app.

pub mod chat;
pub mod edit;
pub mod exe;
pub mod focus;
pub mod fonts;
pub mod history;
pub mod plugin;
pub mod search;
pub mod shortcuts;
pub mod signs;
pub mod storage;
pub mod sync;
pub mod theme;
pub mod time;
pub mod web;
pub mod web_page;
pub mod window;

/// Version of the plugin API (the [`Plugin`] trait and the types it uses).
///
/// Bump it only for a change that breaks existing plugins, and note the change in
/// `AGENTS.md`. Adding a trait method *with a default implementation* is not breaking.
pub const API_VERSION: u32 = 1;

pub use egui;
pub use serde_json;

pub use plugin::{
    Banner, BannerTone, Mark, MarkBox, NavList, NavListLook, NavStatus, Notice, Plugin,
    PluginContext, SearchAction, SearchItem, Sign, StartGroup, StartItem, ToolResult, ToolSpec,
};
pub use storage::JsonStore;
