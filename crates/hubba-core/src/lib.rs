//! # hubba-core
//!
//! Everything a plugin needs lives here:
//!
//! - [`Plugin`]: the trait every feature implements (UI, search items, agent tools).
//! - [`PluginContext`]: what the app hands a plugin when it starts (where to store data).
//! - [`JsonStore`]: simple, safe, local JSON storage that picks up changes made by
//!   other processes (for example the MCP server writing while the window is open).
//! - [`search`]: the fuzzy, word-order-independent matcher used by the global search bar.
//! - [`theme`]: colours and small widgets so plugins look like the rest of the app.
//!
//! Plugins depend only on this crate. `egui` and `serde_json` are re-exported so plugins
//! always use the same versions as the app.

pub mod plugin;
pub mod search;
pub mod storage;
pub mod theme;
pub mod time;

pub use egui;
pub use serde_json;

pub use plugin::{Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};
pub use storage::JsonStore;
