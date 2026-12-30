//! Keyboard shortcuts the user can change (Settings > Shortcuts, T-101).
//!
//! A command is a [`Shortcut`] constant with its default keys. A plugin lists its own in
//! [`crate::Plugin::shortcuts`] and asks [`pressed`] while drawing; it never looks at
//! which keys the user picked. The app keeps the user's changes as plain text
//! ("Ctrl+Shift+K") and hands the result to the window with [`Bindings::install`].

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::Arc;

use egui::{Context, Event, Id, Key, Modifiers};

const MAC: bool = cfg!(target_os = "macos");

/// The user's changes: shortcut id to keys as text. An empty text means "no keys".
/// Commands that aren't here have their default keys.
pub type Saved = BTreeMap<String, String>;

/// A command with keys. Its id is `<plugin id>.<command>`, or `hubba.<command>` for
/// commands that work on every page. Never change an id: the user's keys are saved by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub id: &'static str,
    /// What it does, as shown in Settings.
    pub name: &'static str,
    /// Default keys. Several mean any of them works.
    pub defaults: &'static [&'static str],
    /// Works while a text field is being edited too. Such a command can't have keys that
    /// type or edit text.
    pub while_typing: bool,
}

impl Shortcut {
    fn scope(&self) -> &'static str {
        self.id.split('.').next().unwrap_or_default()
    }

    /// Can both be asked for at the same time? Two pages may use the same keys.
    fn meets(&self, other: &Self) -> bool {
        self.id != other.id
            && (self.scope() == other.scope()
                || self.scope() == "hubba"
                || other.scope() == "hubba")
    }

    pub fn default_keys(&self) -> Vec<Keys> {
        self.defaults
            .iter()
            .filter_map(|k| Keys::parse(k))
            .collect()
    }
}

/// One key with the modifier keys held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Keys {
    /// Ctrl, or ⌘ on a Mac running macOS.
    pub command: bool,
    /// The Ctrl key on macOS, where it is not the main one. Always false elsewhere.
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

impl Keys {
    fn new(m: Modifiers, key: Key) -> Self {
        Self {
            command: m.command,
            control: MAC && m.ctrl,
            alt: m.alt,
            shift: m.shift,
            key,
        }
    }

    /// Read "Ctrl+Shift+K" (also "cmd+k"). `None` if it isn't exactly one key plus modifiers.
    pub fn parse(text: &str) -> Option<Self> {
        let mut keys = Self {
            command: false,
            control: false,
            alt: false,
            shift: false,
            key: Key::Escape,
        };
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let last = parts.pop()?;
        for part in parts {
            match part.to_lowercase().as_str() {
                "control" if MAC => keys.control = true,
                "ctrl" | "control" | "cmd" | "command" | "⌘" => keys.command = true,
                "alt" | "option" => keys.alt = true,
                "shift" => keys.shift = true,
                _ => return None,
            }
        }
        keys.key = match last {
            "←" => Key::ArrowLeft,
            "→" => Key::ArrowRight,
            "↑" => Key::ArrowUp,
            "↓" => Key::ArrowDown,
            _ => Key::from_name(last).or_else(|| {
                let lower = last.to_lowercase();
                Key::ALL
                    .iter()
                    .copied()
                    .find(|k| k.name().to_lowercase() == lower)
            })?,
        };
        (!is_modifier(keys.key)).then_some(keys)
    }

    /// As shown to the user on this computer: "Ctrl+K", "⌘+K", "Alt+←".
    pub fn label(&self) -> String {
        let key = match self.key {
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            Key::Minus => "-",
            k => k.symbol_or_name(),
        };
        self.write(if MAC { "⌘" } else { "Ctrl" }, key)
    }

    fn write(self, command: &str, key: &str) -> String {
        let mut s = String::new();
        for (on, name) in [
            (self.command, command),
            (self.control, "Control"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ] {
            if on {
                s.push_str(name);
                s.push('+');
            }
        }
        s.push_str(key);
        s
    }

    /// These keys pressed, as the window hears it.
    pub fn press(&self) -> Event {
        Event::Key {
            key: self.key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                alt: self.alt,
                ctrl: self.control || (self.command && !MAC),
                shift: self.shift,
                mac_cmd: self.command && MAC,
                command: self.command,
            },
        }
    }

    /// Why `shortcut` can't have these keys, in words for the user.
    pub fn allowed_for(&self, shortcut: &Shortcut) -> Result<(), &'static str> {
        let main = self.command || self.control || self.alt;
        let arrow = matches!(
            self.key,
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
        );
        match self.key {
            Key::Escape => return Err("Esc always closes things"),
            Key::Enter if !main => return Err("Enter is needed for buttons and text"),
            Key::Tab | Key::Space => return Err("Tab and Space are needed to move around"),
            Key::Copy | Key::Cut | Key::Paste | Key::Insert => return Err(CLIPBOARD),
            Key::C | Key::X | Key::V if self.command => return Err(CLIPBOARD),
            Key::Delete if self.shift || (self.command && self.alt) => {
                return Err("The computer uses those keys itself")
            }
            Key::F4 if self.alt => return Err("Alt+F4 closes the window"),
            Key::Plus | Key::Equals | Key::Minus | Key::Num0 if self.command => {
                return Err("Those keys zoom hubba in and out")
            }
            _ if arrow && !main => return Err("The arrow keys are needed to move around"),
            _ => {}
        }
        if !shortcut.while_typing {
            return Ok(());
        }
        // From here on: it must not type or edit anything in a text field.
        let function = is_function(self.key);
        let alt_types = self.alt && (MAC || self.command) && !function;
        let edits = arrow
            || matches!(
                self.key,
                Key::A | Key::Y | Key::Z | Key::Backspace | Key::Delete | Key::Home | Key::End
            );
        if !main && !function {
            Err("This works while you type, so it needs Ctrl or Alt")
        } else if alt_types || (edits && !function) {
            Err("Those keys are needed when you write text")
        } else {
            Ok(())
        }
    }
}

const CLIPBOARD: &str = "Those keys copy and paste";

/// The saved form, the same on every computer: "Ctrl+K" is ⌘K on macOS.
impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.write("Ctrl", self.key.name()))
    }
}

/// F1, F2 …
fn is_function(key: Key) -> bool {
    key.name().starts_with('F') && key.name().len() > 1
}

fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
            | Key::CapsLock
            | Key::NumLock
    )
}

/// Which keys every command has right now: the user's own, else the defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bindings {
    keys: HashMap<&'static str, Vec<Keys>>,
}

impl Bindings {
    /// Keys the user picked win over another command's default. Saved text that can't be
    /// read, or isn't allowed, counts as unchanged.
    pub fn new(all: &[Shortcut], saved: &Saved) -> Self {
        let own: Vec<(&Shortcut, Option<Keys>)> = all
            .iter()
            .filter_map(|s| match saved.get(s.id)?.as_str() {
                "" => Some((s, None)),
                text => Keys::parse(text)
                    .filter(|k| k.allowed_for(s).is_ok())
                    .map(|k| (s, Some(k))),
            })
            .collect();
        let keys = all
            .iter()
            .map(|s| {
                let keys = match own.iter().find(|(o, _)| o.id == s.id) {
                    Some((_, k)) => k.iter().copied().collect(),
                    None => {
                        let mut keys = s.default_keys();
                        keys.retain(|k| !own.iter().any(|(o, own)| *own == Some(*k) && o.meets(s)));
                        keys
                    }
                };
                (s.id, keys)
            })
            .collect();
        Self { keys }
    }

    pub fn get(&self, s: &Shortcut) -> &[Keys] {
        self.keys.get(s.id).map_or(&[], Vec::as_slice)
    }

    /// The command that already has `keys` where `s` works too, if any.
    pub fn clash<'a>(&self, all: &'a [Shortcut], s: &Shortcut, keys: Keys) -> Option<&'a Shortcut> {
        all.iter()
            .find(|o| o.meets(s) && self.get(o).contains(&keys))
    }

    /// Make these the keys [`pressed`] listens to in this window.
    pub fn install(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(bindings_id(), Arc::new(self)));
    }
}

/// Give `s` these keys (`None`: no keys). A command that had them is left without.
pub fn set(all: &[Shortcut], saved: &mut Saved, s: &Shortcut, keys: Option<Keys>) {
    if let Some(keys) = keys {
        release(all, saved, s, &[keys]);
        if s.default_keys() == [keys] {
            saved.remove(s.id);
            return;
        }
    }
    let text = keys.as_ref().map_or_default(Keys::to_string);
    saved.insert(s.id.to_owned(), text);
}

/// Give `s` its default keys back. A command that was given them is left without.
pub fn reset(all: &[Shortcut], saved: &mut Saved, s: &Shortcut) {
    release(all, saved, s, &s.default_keys());
    saved.remove(s.id);
}

/// Take `keys` from commands the user gave them to. (A default gives way by itself.)
fn release(all: &[Shortcut], saved: &mut Saved, s: &Shortcut, keys: &[Keys]) {
    for other in all.iter().filter(|o| o.meets(s)) {
        if let Some(text) = saved.get_mut(other.id) {
            if Keys::parse(text).is_some_and(|k| keys.contains(&k)) {
                text.clear();
            }
        }
    }
}

fn bindings_id() -> Id {
    Id::unique("hubba-shortcuts")
}

fn capture_id() -> Id {
    Id::unique("hubba-shortcuts-capture")
}

/// The keys of `s` in this window (the defaults before the app installed any).
fn keys_of(ctx: &Context, s: &Shortcut) -> Vec<Keys> {
    match ctx.data(|d| d.get_temp::<Arc<Bindings>>(bindings_id())) {
        Some(b) => b.get(s).to_vec(),
        None => s.default_keys(),
    }
}

/// Did the user press this command's keys? The key press is used up, so nothing else
/// reacts to it. Ask once per frame, and before drawing a text field that has the focus.
pub fn pressed(ctx: &Context, s: &Shortcut) -> bool {
    let any = |i: &egui::InputState| {
        i.events
            .iter()
            .any(|e| matches!(e, Event::Key { pressed: true, .. }))
    };
    if !ctx.input(any) || (!s.while_typing && ctx.egui_wants_keyboard_input()) || capturing(ctx) {
        return false;
    }
    take(ctx, &keys_of(ctx, s))
}

/// Like [`pressed`], for a command that may have any keys ("N") but starts something new:
/// keys that can't type or edit text ("Ctrl+N") work in a text field too. Not in a window
/// on top, which has to be answered first.
pub fn pressed_anywhere(ctx: &Context, s: &Shortcut) -> bool {
    if !ctx.egui_wants_keyboard_input() {
        return pressed(ctx, s);
    }
    if capturing(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
        return false;
    }
    let typing = Shortcut {
        while_typing: true,
        ..*s
    };
    let mut keys = keys_of(ctx, s);
    keys.retain(|k| k.allowed_for(&typing).is_ok());
    take(ctx, &keys)
}

/// Were any of `keys` pressed? Uses the key press up.
fn take(ctx: &Context, keys: &[Keys]) -> bool {
    ctx.input_mut(|i| {
        let before = i.events.len();
        i.events.retain(|e| {
            !matches!(e, Event::Key { key, pressed: true, modifiers, .. }
                if keys.contains(&Keys::new(*modifiers, *key)))
        });
        let hit = i.events.len() < before;
        if hit {
            // "N" also arrives as text: it must not land in a field that gets the focus now.
            i.events.retain(|e| !matches!(e, Event::Text(_)));
        }
        hit
    })
}

/// The keys that work on every page and don't type anything. They work in a web page on a
/// plugin's page too, which has the keyboard to itself otherwise.
pub fn everywhere(ctx: &Context) -> Vec<Keys> {
    let Some(b) = ctx.data(|d| d.get_temp::<Arc<Bindings>>(bindings_id())) else {
        return Vec::new();
    };
    let global = b.keys.iter().filter(|(id, _)| id.starts_with("hubba."));
    let mut keys: Vec<Keys> = global
        .flat_map(|(_, keys)| keys.iter().copied())
        .filter(|k| k.command || k.control || k.alt || is_function(k.key))
        .collect();
    keys.sort_by_key(ToString::to_string);
    keys.dedup();
    keys
}

/// The keys of `s` for a hint or tooltip: "Ctrl+K". `None` if it has none.
pub fn hint(ctx: &Context, s: &Shortcut) -> Option<String> {
    keys_of(ctx, s).first().map(Keys::label)
}

/// `text` with the keys of `s` after it, for a tooltip: "Up one folder (Backspace)".
pub fn tip(ctx: &Context, text: &str, s: &Shortcut) -> String {
    match hint(ctx, s) {
        Some(keys) => format!("{text} ({keys})"),
        None => text.to_owned(),
    }
}

/// What the user pressed while Settings waits for new keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Captured {
    Keys(Keys),
    /// Esc: keep the keys as they were.
    Cancel,
    /// Keys no command can have, and why.
    Refused(&'static str),
}

/// Wait for the user to press new keys: call every frame until it returns something.
/// Meanwhile every shortcut is off, so pressing one doesn't run it.
pub fn capture(ctx: &Context) -> Option<Captured> {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(capture_id(), now));
    ctx.input_mut(|i| {
        let mut got = None;
        i.events.retain(|e| {
            let one = match e {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !is_modifier(*key) => match Keys::new(*modifiers, *key) {
                    Keys {
                        key: Key::Escape, ..
                    } => Captured::Cancel,
                    keys => Captured::Keys(keys),
                },
                // The system turns Ctrl+C and friends into these.
                Event::Copy | Event::Cut | Event::Paste(_) => Captured::Refused(CLIPBOARD),
                _ => return true,
            };
            got.get_or_insert(one);
            false
        });
        got
    })
}

/// [`capture`] ran in this frame or the one before (the page draws after the top bar).
fn capturing(ctx: &Context) -> bool {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(capture_id()))
        .is_some_and(|at| at + 1 >= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn cmd(
        id: &'static str,
        defaults: &'static [&'static str],
        while_typing: bool,
    ) -> Shortcut {
        Shortcut {
            id,
            name: id,
            defaults,
            while_typing,
        }
    }
    const SEARCH: Shortcut = cmd("hubba.search", &["Ctrl+K"], true);
    const UNDO: Shortcut = cmd("tasks.undo", &["Ctrl+Z"], false);
    const NOTE: Shortcut = cmd("tasks.add_note", &["Ctrl+Enter"], true);
    const UP: Shortcut = cmd("devices.up", &["Backspace", "Alt+Up"], false);
    const ALL: &[Shortcut] = &[SEARCH, UNDO, NOTE, UP];

    fn k(text: &str) -> Keys {
        Keys::parse(text).unwrap()
    }

    fn now(saved: &Saved, s: &Shortcut) -> Vec<String> {
        let b = Bindings::new(ALL, saved);
        b.get(s).iter().map(Keys::to_string).collect()
    }

    #[test]
    fn text_and_back() {
        for t in ["Ctrl+K", "Ctrl+Alt+Shift+F5", "Alt+Left", "N", "Ctrl+Comma"] {
            assert_eq!(k(t).to_string(), t);
        }
        assert_eq!(k("shift + ctrl + pageup").to_string(), "Ctrl+Shift+PageUp");
        assert_eq!(k("Alt+←"), k("Alt+Left"));
        for bad in ["", "Ctrl", "Ctrl+", "K+Ctrl", "Ctrl+Banana", "ShiftLeft"] {
            assert_eq!(Keys::parse(bad), None, "{bad}");
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_command_from_anywhere_works_while_typing_unless_its_keys_type() {
        const NEW: Shortcut = cmd("hubba.new", &["Ctrl+N", "N"], false);
        let ctx = Context::default();
        let mut text = String::new();
        let mut frame = |events, focus: bool, ask: &dyn Fn(&Context) -> bool| {
            let mut hit = false;
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                hit = ask(ui.ctx());
                let field = ui.text_edit_singleline(&mut text);
                if focus {
                    field.request_focus();
                }
            });
            out.textures_delta.clear();
            hit
        };
        let anywhere = |c: &Context| pressed_anywhere(c, &NEW);
        let ctrl_n = || vec![k("Ctrl+N").press()];
        let n = || vec![k("N").press()];
        assert!(frame(ctrl_n(), false, &anywhere));
        assert!(frame(n(), true, &anywhere));
        // Now the field has the cursor.
        assert!(!frame(ctrl_n(), true, &|c| pressed(c, &NEW)));
        assert!(!frame(n(), true, &anywhere));
        assert!(frame(ctrl_n(), true, &anywhere));
    }

    #[test]
    fn taking_over_keys_and_getting_them_back() {
        let mut saved = Saved::new();
        assert_eq!(now(&saved, &SEARCH), ["Ctrl+K"]);
        let b = Bindings::new(ALL, &saved);
        assert_eq!(b.clash(ALL, &NOTE, k("Ctrl+K")), Some(&SEARCH));

        // A default gives way, and comes back when the keys are free again.
        set(ALL, &mut saved, &NOTE, Some(k("Ctrl+K")));
        assert_eq!(now(&saved, &NOTE), ["Ctrl+K"]);
        assert!(now(&saved, &SEARCH).is_empty());
        reset(ALL, &mut saved, &NOTE);
        assert_eq!(now(&saved, &SEARCH), ["Ctrl+K"]);
        assert!(saved.is_empty());

        // Keys the user picked are taken too, and a reset takes the default back.
        set(ALL, &mut saved, &NOTE, Some(k("Ctrl+K")));
        reset(ALL, &mut saved, &SEARCH);
        assert_eq!(now(&saved, &SEARCH), ["Ctrl+K"]);
        assert!(now(&saved, &NOTE).is_empty());

        // Picking the default by hand is the same as no change.
        set(ALL, &mut saved, &NOTE, Some(k("Ctrl+Enter")));
        assert!(saved.is_empty());
        set(ALL, &mut saved, &UNDO, None);
        assert!(now(&saved, &UNDO).is_empty());
    }

    #[test]
    fn two_pages_may_share_keys() {
        let mut saved = Saved::new();
        set(ALL, &mut saved, &UNDO, Some(k("Backspace")));
        assert_eq!(now(&saved, &UP), ["Backspace", "Alt+Up"]);
        // On every page: only the key that was taken goes.
        set(ALL, &mut saved, &SEARCH, Some(k("Alt+Up")));
        assert_eq!(now(&saved, &SEARCH), ["Ctrl+K"], "arrows move in text");
        set(ALL, &mut saved, &SEARCH, Some(k("Alt+Q")));
        saved.insert("hubba.search".into(), "nonsense".into());
        assert_eq!(now(&saved, &SEARCH), ["Ctrl+K"]);
    }

    #[test]
    fn keys_that_text_and_the_computer_need() {
        for t in [
            "Esc", "Enter", "Ctrl+C", "Ctrl+V", "Tab", "Alt+F4", "Up", "Ctrl+0",
        ] {
            assert!(k(t).allowed_for(&UNDO).is_err(), "{t}");
        }
        for t in ["N", "Ctrl+Z", "Ctrl+A", "Backspace", "F2", "Alt+Up"] {
            assert!(k(t).allowed_for(&UNDO).is_ok(), "{t}");
        }
        // Ctrl+Alt is AltGr on Windows: Ctrl+Alt+2 types @ on a Swedish keyboard.
        for t in [
            "N",
            "Shift+N",
            "Ctrl+Z",
            "Ctrl+Left",
            "Ctrl+Alt+2",
            "Backspace",
        ] {
            assert!(k(t).allowed_for(&NOTE).is_err(), "{t}");
        }
        for t in ["Ctrl+Enter", "F2", "Ctrl+Shift+N", "Ctrl+F"] {
            assert!(k(t).allowed_for(&NOTE).is_ok(), "{t}");
        }
        for s in ALL {
            for d in s.default_keys() {
                assert_eq!(d.allowed_for(s), Ok(()), "{}", s.id);
            }
        }
    }

    fn press(ctx: &Context, text: &str, mut f: impl FnMut(&Context)) {
        let keys = k(text);
        let modifiers = Modifiers {
            alt: keys.alt,
            ctrl: keys.command,
            shift: keys.shift,
            mac_cmd: MAC && keys.command,
            command: keys.command,
        };
        // On macOS ⌘ isn't Ctrl.
        let modifiers = Modifiers {
            ctrl: modifiers.ctrl && !MAC,
            ..modifiers
        };
        let input = egui::RawInput {
            events: vec![Event::Key {
                key: keys.key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| f(ui.ctx()));
        out.textures_delta.clear();
    }

    #[test]
    fn pressing_and_capturing() {
        let ctx = Context::default();
        press(&ctx, "Ctrl+K", |c| {
            assert!(!pressed(c, &UNDO));
            assert!(pressed(c, &SEARCH));
            assert!(!pressed(c, &SEARCH), "used up");
        });
        // Exact: an extra Shift is another shortcut.
        press(&ctx, "Ctrl+Shift+K", |c| assert!(!pressed(c, &SEARCH)));

        let mut saved = Saved::new();
        set(ALL, &mut saved, &SEARCH, Some(k("Ctrl+Shift+K")));
        Bindings::new(ALL, &saved).install(&ctx);
        press(&ctx, "Ctrl+K", |c| assert!(!pressed(c, &SEARCH)));
        press(&ctx, "Ctrl+Shift+K", |c| assert!(pressed(c, &SEARCH)));

        // A plain letter also comes as text, which is used up with it.
        set(ALL, &mut saved, &UNDO, Some(k("N")));
        Bindings::new(ALL, &saved).install(&ctx);
        press(&ctx, "N", |c| {
            c.input_mut(|i| i.events.push(Event::Text("n".into())));
            assert!(pressed(c, &UNDO));
            assert!(c.input(|i| i.events.is_empty()));
        });

        press(&ctx, "F9", |c| {
            assert_eq!(capture(c), Some(Captured::Keys(k("F9"))));
        });
        press(&ctx, "Ctrl+Shift+K", |c| {
            assert!(!pressed(c, &SEARCH), "off while capturing");
        });
        press(&ctx, "Esc", |c| {
            assert_eq!(capture(c), Some(Captured::Cancel));
        });
    }
}
