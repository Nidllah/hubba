//! App-wide settings, saved in `<data>/settings.json`. Shared by the window and `hubba mcp`.

use hubba_core::shortcuts::{self, Shortcut};
use hubba_core::theme::{self, Palette, Strength, Theme};
use hubba_core::{JsonStore, Plugin, PluginContext};

pub const ACCENTS: [(u32, &str); 4] = [
    (0x5b6cff, "Indigo"),
    (0x0ea5a4, "Teal"),
    (0xe8734a, "Orange"),
    (0xa855f7, "Purple"),
];

pub const SEARCH: Shortcut = Shortcut {
    id: "hubba.search",
    name: "Search everything",
    defaults: &["Ctrl+K"],
    while_typing: true,
};
pub const BACK: Shortcut = Shortcut {
    id: "hubba.back",
    name: "Go back",
    defaults: &["Alt+Left"],
    while_typing: false,
};
pub const FORWARD: Shortcut = Shortcut {
    id: "hubba.forward",
    name: "Go forward",
    defaults: &["Alt+Right"],
    while_typing: false,
};

pub const NEW_TASK: Shortcut = Shortcut {
    id: "hubba.new_task",
    name: "New task",
    defaults: &[],
    while_typing: false,
};
pub const GO_TASKS: Shortcut = Shortcut {
    id: "hubba.go_tasks",
    name: "Go to Tasks",
    defaults: &[],
    while_typing: false,
};
pub const GO_DEVICES: Shortcut = Shortcut {
    id: "hubba.go_devices",
    name: "Go to Devices",
    defaults: &[],
    while_typing: false,
};
pub const GO_SETTINGS: Shortcut = Shortcut {
    id: "hubba.go_settings",
    name: "Go to Settings",
    defaults: &[],
    while_typing: false,
};

/// Every keyboard shortcut there is: the app's own, then each plugin's.
pub fn all_shortcuts(plugins: &[Box<dyn Plugin>]) -> Vec<Shortcut> {
    let mut all = vec![
        SEARCH,
        BACK,
        FORWARD,
        NEW_TASK,
        GO_TASKS,
        GO_DEVICES,
        GO_SETTINGS,
    ];
    for p in plugins {
        all.extend_from_slice(p.shortcuts());
    }
    all
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    /// Which of the two below is in use. The small moon or sun switches between them.
    pub dark: bool,
    /// The dark and the light theme picked last ([`Theme::id`]).
    pub dark_theme: String,
    pub light_theme: String,
    /// The accent colour of hubba's own two themes. The others have their own.
    pub accent: u32,
    /// How much the dark theme tones down the details ([`Settings::strength_of`]). Before
    /// T-192 it was the same for light themes, and an older hubba still reads it that way.
    pub strength: Strength,
    /// The same for the light theme. `None` until one of them was changed: as the dark one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_strength: Option<Strength>,
    /// How wide the sidebar is, and whether it shows only icons ([`crate::sidebar`]).
    pub sidebar_width: f32,
    pub sidebar_icons: bool,
    pub last_plugin: String,
    /// Ids of plugins the user switched off. A switched-off plugin is hidden from the
    /// sidebar and search, and its tools are not offered to agents. Its data is kept.
    pub disabled: Vec<String>,
    /// Look for new versions on GitHub at startup and every few hours.
    pub check_updates: bool,
    /// Closing the window keeps hubba running in the tray (devices and sync keep working).
    /// Off: closing the window quits hubba.
    pub close_to_tray: bool,
    /// Which mouse button goes back to the previous page (T-71).
    pub back_button: MouseButton,
    /// Which mouse button goes forward again.
    pub forward_button: MouseButton,
    /// hubba's own assistant, the bubble in the corner (T-32). `None` while it is being
    /// built: it isn't shown, and Settings doesn't mention it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assistant: Option<bool>,
    /// The other computer whose assistant was used last from here, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assistant_host: Option<String>,
    /// Keyboard shortcuts the user changed (T-101).
    pub shortcuts: shortcuts::Saved,
}

/// A mouse button that can be bound to back or forward in Settings (T-71).
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    /// The side button nearest the palm, "back" in web browsers (button 4).
    SideBack,
    /// The other side button, "forward" in web browsers (button 5).
    SideForward,
    /// Pressing the scroll wheel.
    Middle,
    Off,
}

impl MouseButton {
    pub const ALL: [Self; 4] = [Self::SideBack, Self::SideForward, Self::Middle, Self::Off];

    pub fn name(self) -> &'static str {
        match self {
            Self::SideBack => "Back side button",
            Self::SideForward => "Forward side button",
            Self::Middle => "Wheel click",
            Self::Off => "Off",
        }
    }

    pub fn egui(self) -> Option<hubba_core::egui::PointerButton> {
        match self {
            Self::SideBack => Some(hubba_core::egui::PointerButton::Extra1),
            Self::SideForward => Some(hubba_core::egui::PointerButton::Extra2),
            Self::Middle => Some(hubba_core::egui::PointerButton::Middle),
            Self::Off => None,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true,
            dark_theme: theme::HUBBA_DARK.id.to_owned(),
            light_theme: theme::HUBBA_LIGHT.id.to_owned(),
            accent: ACCENTS[0].0,
            strength: Strength::default(),
            light_strength: None,
            sidebar_width: crate::sidebar::WIDEST,
            sidebar_icons: false,
            last_plugin: String::new(),
            disabled: Vec::new(),
            check_updates: true,
            close_to_tray: true,
            back_button: MouseButton::SideBack,
            forward_button: MouseButton::SideForward,
            assistant: None,
            assistant_host: None,
            shortcuts: shortcuts::Saved::new(),
        }
    }
}

impl Settings {
    /// The theme to draw with.
    pub fn theme(&self) -> &'static Theme {
        self.theme_of(self.dark)
    }

    /// The dark or the light theme picked last. hubba's own if the saved one is unknown
    /// (the file may come from a newer version) or saved as the wrong kind.
    pub fn theme_of(&self, dark: bool) -> &'static Theme {
        let (id, own) = if dark {
            (&self.dark_theme, &theme::HUBBA_DARK)
        } else {
            (&self.light_theme, &theme::HUBBA_LIGHT)
        };
        theme::find(id).filter(|t| t.dark == dark).unwrap_or(own)
    }

    /// Pick the theme for its mode, dark or light. The mode hubba is in stays (T-192).
    pub fn pick_theme(&mut self, theme: &Theme) {
        let kind = if theme.dark {
            &mut self.dark_theme
        } else {
            &mut self.light_theme
        };
        theme.id.clone_into(kind);
    }

    /// How much the dark or the light theme tones down the details.
    pub fn strength_of(&self, dark: bool) -> Strength {
        if dark {
            self.strength
        } else {
            self.light_strength.unwrap_or(self.strength)
        }
    }

    pub fn set_strength(&mut self, dark: bool, strength: Strength) {
        // From here on they are separate: the other one stays what it was.
        let light = self.strength_of(false);
        self.light_strength = Some(if dark { light } else { strength });
        if dark {
            self.strength = strength;
        }
    }

    pub fn palette(&self) -> Palette {
        self.palette_of(self.dark)
    }

    /// The look of the dark or the light mode, whichever hubba is in.
    pub fn palette_of(&self, dark: bool) -> Palette {
        self.theme_of(dark)
            .palette(theme::hex(self.accent), self.strength_of(dark))
    }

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
    fn remembers_a_dark_and_a_light_theme() {
        let mut s = Settings::default();
        assert_eq!(s.theme().id, "hubba-dark");
        s.pick_theme(&theme::FJORD);
        assert_eq!(s.theme().id, "fjord");
        s.dark = false;
        assert_eq!(s.theme().id, "hubba-light", "Fjord is a dark theme");
        s.dark = true;
        assert_eq!(s.theme().id, "fjord", "and is still the dark one");
        s.pick_theme(&theme::FOLIO);
        assert_eq!(
            s.theme().id,
            "fjord",
            "picking a light theme stays in dark mode"
        );
        assert_eq!(s.theme_of(false).id, "folio");
        s.dark_theme = "from-the-future".to_owned();
        assert_eq!(s.theme().id, "hubba-dark");
        s.dark_theme = "hubba-light".to_owned();
        assert_eq!(s.theme().id, "hubba-dark");
        // A settings file from before there were themes.
        let old: Settings = serde_json::from_str(r#"{"dark": false}"#).unwrap();
        assert_eq!(old.theme().id, "hubba-light");
    }

    #[test]
    fn details_are_toned_down_per_mode() {
        // Saved before the two were separate: it was for both.
        let mut s: Settings = serde_json::from_str(r#"{"strength": "strong"}"#).unwrap();
        assert_eq!(s.strength_of(true), Strength::Strong);
        assert_eq!(s.strength_of(false), Strength::Strong);
        s.set_strength(true, Strength::Light);
        assert_eq!(s.strength_of(true), Strength::Light);
        assert_eq!(s.strength_of(false), Strength::Strong, "not touched");
        s.set_strength(false, Strength::Medium);
        let saved = serde_json::to_string(&s).unwrap();
        let s: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(s.strength_of(true), Strength::Light);
        assert_eq!(s.strength_of(false), Strength::Medium);
    }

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
