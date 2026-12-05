//! App-wide settings, saved in `<data>/settings.json`. Shared by the window and `hubba mcp`.

use hubba_core::{JsonStore, PluginContext};

pub const ACCENTS: [(u32, &str); 4] = [
    (0x5b6cff, "Indigo"),
    (0x0ea5a4, "Teal"),
    (0xe8734a, "Orange"),
    (0xa855f7, "Purple"),
];

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub accent: u32,
    pub last_plugin: String,
    /// Ids of plugins the user switched off. A switched-off plugin is hidden from the
    /// sidebar and search, and its tools are not offered to agents. Its data is kept.
    pub disabled: Vec<String>,
    /// Look for new versions on GitHub at startup and every few hours.
    pub check_updates: bool,
    /// Closing the window keeps hubba running in the tray (devices and sync keep working).
    /// Off: closing the window quits hubba.
    pub close_to_tray: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true,
            accent: ACCENTS[0].0,
            last_plugin: String::new(),
            disabled: Vec::new(),
            check_updates: true,
            close_to_tray: true,
        }
    }
}

impl Settings {
    pub fn is_enabled(&self, plugin_id: &str) -> bool {
        !self.disabled.iter().any(|d| d == plugin_id)
    }

    pub fn set_enabled(&mut self, plugin_id: &str, on: bool) {
        self.disabled.retain(|d| d != plugin_id);
        if !on {
            self.disabled.push(plugin_id.to_owned());
        }
    }
}

pub fn open(ctx: &PluginContext) -> JsonStore<Settings> {
    JsonStore::open(ctx.data_dir().join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_plugins_on_and_off() {
        let mut s = Settings::default();
        assert!(s.is_enabled("tasks"));
        s.set_enabled("tasks", false);
        s.set_enabled("tasks", false);
        assert!(!s.is_enabled("tasks"));
        assert_eq!(s.disabled.len(), 1);
        s.set_enabled("tasks", true);
        assert!(s.is_enabled("tasks"));
    }
}
