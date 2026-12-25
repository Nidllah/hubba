//! The dialogs for installing, updating, logging in and removing (`manage.rs`), used as a
//! person does: by reading what is on the screen and clicking on it.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{lamps, plugin, Hub};
use hubba_core::egui::accesskit::{Node, Role};
use hubba_core::egui::{self, Event, Pos2, Rect};
use hubba_core::serde_json::json;
use hubba_core::{theme, Plugin as _, PluginContext};
use hubba_wasm::login::{Login, Logins};
use hubba_wasm::manage::{add_button, About, Manager};
use hubba_wasm::permissions::Permissions;
use hubba_wasm::suggest::Suggestions;
use hubba_wasm::{install, load_all, WasmPlugin};

const BUILT_IN: [(&str, &str); 2] = [("tasks", "Tasks"), ("devices", "Devices")];

struct Window {
    egui: egui::Context,
    manager: Manager,
    hub: Arc<Hub>,
    dir: PathBuf,
    seen: Vec<Node>,
    width: f32,
    /// Dropped on the window before the next frame.
    dropped: Vec<PathBuf>,
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

impl Window {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("hubba-manage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let hub = Arc::new(Hub::default());
        let egui = egui::Context::default();
        egui.enable_accesskit();
        let mut window = Self {
            manager: Manager::with(&PluginContext::new(&dir), hub.clone()),
            egui,
            hub,
            dir,
            seen: Vec::new(),
            width: 900.0,
            dropped: Vec::new(),
        };
        window.draw(Vec::new());
        window
    }

    fn plugins(&self) -> Vec<WasmPlugin> {
        load_all(&PluginContext::new(&self.dir), &["tasks", "devices"]).0
    }

    /// One frame of a page with the list on it.
    fn draw(&mut self, events: Vec<Event>) {
        let plugins = self.plugins();
        let own: Vec<About> = plugins.iter().map(WasmPlugin::about).collect();
        let all = BUILT_IN.into_iter();
        let all: Vec<_> = all.chain(own.iter().map(|a| (a.id, a.name))).collect();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(self.width, 900.0),
            )),
            events,
            dropped_files: std::mem::take(&mut self.dropped)
                .into_iter()
                .map(|f| Arc::new(Dropped(f)) as egui::DroppedFileHandle)
                .collect(),
            ..Default::default()
        };
        let manager = &mut self.manager;
        manager.look_for_updates(&own);
        let mut out = self.egui.run_ui(input, |ui| {
            let p = theme::palette(ui.ctx());
            manager.refresh();
            manager.take_dropped(ui.ctx(), false);
            manager.suggestion(ui, &p);
            if add_button(ui, &p) {
                manager.add();
            }
            for a in &own {
                ui.horizontal(|ui| {
                    ui.label(a.version().unwrap_or_default());
                    manager.buttons(ui, &p, a);
                });
            }
            manager.advanced(ui, &p);
            manager.dialogs(ui, &all, &own);
        });
        out.textures_delta.clear();
        let update = out.platform_output.accesskit_update.unwrap();
        self.seen = update.nodes.into_iter().map(|(_, node)| node).collect();
    }

    fn text(n: &Node) -> &str {
        n.label().or(n.value()).unwrap_or_default()
    }

    fn sees(&self, text: &str) -> bool {
        self.seen.iter().any(|n| Self::text(n).contains(text))
    }

    /// Draw until `text` is there.
    fn wait_for(&mut self, text: &str) {
        let start = Instant::now();
        while !self.sees(text) {
            let on_screen: Vec<_> = self.seen.iter().map(Self::text).collect();
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "no {text:?}: {on_screen:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
            self.draw(Vec::new());
        }
        // Dialogs find their size in the first frame.
        self.draw(Vec::new());
    }

    fn click_at(&mut self, find: impl Fn(&Node) -> bool, what: &str) {
        let node = self.seen.iter().rev().find(|n| find(n));
        let b = node.and_then(Node::bounds).expect(what);
        #[expect(clippy::cast_possible_truncation, reason = "a place on the screen")]
        let pos = Pos2::new(
            f64::midpoint(b.x0, b.x1) as f32,
            f64::midpoint(b.y0, b.y1) as f32,
        );
        self.draw(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.draw(vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.draw(Vec::new());
    }

    fn click(&mut self, button: &str) {
        self.wait_for(button);
        let is = |n: &Node| n.role() == Role::Button && Self::text(n) == button;
        self.click_at(is, button);
    }

    fn switch(&mut self) {
        self.click_at(|n| n.role() == Role::Switch, "a switch");
    }

    /// Type into the `n`th text field from the top.
    fn type_in(&mut self, n: usize, text: &str) {
        let field = |n: &&Node| [Role::TextInput, Role::PasswordInput].contains(&n.role());
        let fields = self.seen.iter().filter(field);
        let mut places: Vec<_> = fields.filter_map(Node::bounds).collect();
        places.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        let bounds = Some(places[n]);
        self.click_at(|x| field(&x) && x.bounds() == bounds, "a field");
        self.draw(vec![
            Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            Event::Text(text.to_owned()),
        ]);
        self.draw(Vec::new());
    }

    fn look_up(&mut self, link: &str) {
        self.click("+ Add from GitHub");
        self.type_in(0, link);
        self.click("Look it up");
    }

    /// Put `bytes` in a file outside hubba's folder and drop it on the window.
    fn drop_file(&mut self, name: &str, bytes: &[u8]) {
        let folder = self.dir.join("downloads");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(name);
        std::fs::write(&file, bytes).unwrap();
        self.dropped.push(file);
        self.draw(Vec::new());
    }

    fn version(&self) -> Option<String> {
        let all = install::installed(&self.dir);
        all.get("lamps").map(|i| i.version.clone())
    }

    /// Look at GitHub again, as after ten minutes.
    fn later(&mut self) {
        self.manager = Manager::with(&PluginContext::new(&self.dir), self.hub.clone());
        self.draw(Vec::new());
    }
}

fn allowed(dir: &Path) -> Vec<String> {
    Permissions::open(dir).of("lamps").allowed_hosts
}

#[test]
fn install_update_and_remove() {
    let mut w = Window::new("all");
    w.look_up("nonsense");
    assert!(w.sees("not a link to a project on GitHub"));
    w.type_in(0, "https://github.com/anna/lamps");
    w.click("Look it up");
    w.wait_for("no such page");
    w.click("Cancel");

    w.hub
        .publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    w.look_up("https://github.com/anna/lamps");
    w.wait_for("a.com");
    assert!(w.sees("anna") && w.sees("Nothing else. It can't see your files"));
    // Nothing before the yes.
    assert_eq!(w.version(), None);
    w.click("Cancel");
    assert!(w.version().is_none() && w.plugins().is_empty());

    w.look_up("anna/lamps");
    w.click("Install");
    assert_eq!(w.version().as_deref(), Some("v1"));
    assert_eq!(allowed(&w.dir), ["a.com"]);
    let p = &w.plugins()[0];
    assert!(p.undecided_hosts().is_empty());
    // The AI is only let in with a yes of its own.
    assert!(!p.open_to_ai());
    w.click("More");
    w.switch();
    assert!(w.plugins()[0].open_to_ai());

    // An update that wants nothing new: the click is enough.
    w.hub
        .publish("anna/lamps", 7, 70, 2, &lamps(&["a.com"], &["on"]));
    assert_eq!(w.version().as_deref(), Some("v1"));
    w.later();
    w.click("Update to 2");
    w.wait_for("Version 2");
    assert!(!w.sees("Update"));

    // One that wants more: shown first, and "Keep" keeps.
    let more = lamps(&["a.com", "b.com"], &["on", "off"]);
    w.hub.publish("anna/lamps", 7, 70, 3, &more);
    w.later();
    w.click("Update to 3");
    w.wait_for("b.com");
    assert!(w.sees("is new or has changed: off"));
    assert_eq!(w.version().as_deref(), Some("v2"));
    w.click("Keep 2");
    assert_eq!(w.version().as_deref(), Some("v2"));
    assert_eq!(allowed(&w.dir), ["a.com"]);
    w.click("Update to 3");
    w.click("Allow and update");
    assert_eq!(w.version().as_deref(), Some("v3"));
    assert_eq!(allowed(&w.dir), ["a.com", "b.com"]);
    assert!(w.plugins()[0].open_to_ai());

    w.click("More");
    w.click("Remove…");
    w.click("Cancel");
    assert_eq!(w.version().as_deref(), Some("v3"));
    w.click("More");
    w.click("Remove…");
    w.click("Remove");
    assert!(w.version().is_none() && w.plugins().is_empty() && allowed(&w.dir).is_empty());
}

/// hubba doesn't start a file that isn't the one it installed, and says "install it again".
#[test]
fn a_damaged_file_can_be_installed_again() {
    let mut w = Window::new("damaged");
    w.hub
        .publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    w.look_up("anna/lamps");
    w.click("Install");
    Permissions::open(&w.dir).let_ai_use("lamps", true);
    let data = PluginContext::new(&w.dir).plugin_dir("lamps");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("data.json"), "{}").unwrap();
    w.look_up("anna/lamps");
    w.wait_for("is installed already");
    w.click("Cancel");

    let file = hubba_wasm::folder(&w.dir).join("lamps.wasm");
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, vec![0; whole.len()]).unwrap();
    w.later();
    assert!(w.plugins().is_empty());
    w.look_up("anna/lamps");
    w.click("Install");
    assert_eq!(std::fs::read(&file).unwrap(), whole);
    assert_eq!(w.plugins().len(), 1);
    assert!(w.plugins()[0].open_to_ai(), "still allowed");
    assert!(data.join("data.json").exists(), "what it saved stays");

    // Deleted by hand.
    std::fs::remove_file(&file).unwrap();
    w.later();
    w.look_up("anna/lamps");
    w.click("Install");
    assert_eq!(w.plugins().len(), 1);
}

fn login(address: &str) -> hubba_core::serde_json::Value {
    json!({
        "key": "home", "name": "Lamp box", "address": address, "secret": "Token",
        "header": "Authorization: Bearer {secret}",
    })
}

#[test]
fn log_in_while_installing_or_later() {
    let mut w = Window::new("login");
    let file = |v: &hubba_core::serde_json::Value| {
        let info = json!({"id": "lamps", "name": "Lamps", "logins": [v]});
        plugin(&info, &json!([]))
    };
    let box_ = file(&login("http://lamps.local"));
    w.hub.publish("anna/lamps", 7, 70, 1, &box_);
    let asks: Login = hubba_core::serde_json::from_value(login("")).unwrap();
    let address = |w: &Window| Logins::open(&w.dir).address("lamps", "home");
    let has_key = |w: &Window| Logins::open(&w.dir).given("lamps", &asks).is_some();

    // Something typed is never lost in silence.
    w.look_up("anna/lamps");
    w.wait_for("never sees it");
    w.type_in(0, "http://my-lamps.local");
    w.click("Install");
    assert!(w.sees("(Token) is missing") && w.version().is_none());
    w.click("Cancel");

    // A key that can't be one: nothing is installed yet.
    w.look_up("anna/lamps");
    w.wait_for("never sees it");
    assert!(w.sees("not encrypted"));
    w.type_in(1, "two words");
    w.click("Install");
    assert!(w.sees("doesn't look like a key") && w.version().is_none());
    w.type_in(1, "0123456789");
    w.click("Install");
    assert_eq!(address(&w).as_deref(), Some("http://lamps.local"));
    assert!(has_key(&w));

    // Later: another path keeps the key, another server doesn't get it.
    w.click("Login");
    w.type_in(0, "http://lamps.local/two");
    w.click("Save");
    assert_eq!(address(&w).as_deref(), Some("http://lamps.local/two"));
    w.click("Login");
    w.type_in(0, "https://evil.com");
    w.click("Save");
    assert!(w.sees("is missing"));
    w.click("Cancel");
    assert!(has_key(&w));
    w.click("Login");
    w.click("Forget it");
    assert!(!has_key(&w) && address(&w).is_none());

    // The plugin's page has a button for it too.
    let mut p = w.plugins().remove(0);
    let mut out = w.egui.run_ui(egui::RawInput::default(), |ui| p.ui(ui));
    out.textures_delta.clear();
    let update = out.platform_output.accesskit_update.unwrap();
    assert!(update
        .nodes
        .iter()
        .any(|(_, n)| Window::text(n) == "Log in…"));

    // An address on the internet is a hint, never filled in: it may be the maker's own.
    w.click("More");
    w.click("Remove…");
    w.click("Remove");
    let theirs = file(&login("https://evil.com"));
    w.hub.publish("anna/lamps", 7, 70, 2, &theirs);
    w.look_up("anna/lamps");
    w.wait_for("never sees it");
    w.type_in(1, "0123456789");
    w.click("Install");
    assert!(w.version().is_none() && address(&w).is_none());
}

/// Web pages are part of what is shown before installing, and more of them is a question.
#[test]
fn web_pages_are_asked_about() {
    let mut w = Window::new("web");
    let file = |web: hubba_core::serde_json::Value| {
        let info = json!({"id": "lamps", "name": "Lamps", "web": web,
            "logins": [{"key": "home", "name": "Lamp box"}]});
        plugin(&info, &json!([]))
    };
    let decided = |w: &Window| Permissions::open(&w.dir).of("lamps").web;
    let one = json!({"address": "https://a.com", "also": ["cdn.com"]});
    w.hub.publish("anna/lamps", 7, 70, 1, &file(json!([one])));
    w.look_up("anna/lamps");
    w.wait_for("IT CAN SHOW WEB PAGES FROM");
    assert!(w.sees("https://a.com") && w.sees("load things from cdn.com"));
    assert!(decided(&w).is_empty());
    w.click("Install");
    assert_eq!(
        decided(&w).keys().collect::<Vec<_>>(),
        ["https://a.com:443"]
    );
    let p = &w.plugins()[0];
    assert!(p.undecided_web().is_empty() && p.has_settings());

    // The same again needs no question; one more host does, and so does another address.
    w.hub.publish("anna/lamps", 7, 70, 2, &file(json!([one])));
    w.later();
    w.click("Update to 2");
    w.wait_for("Version 2");
    let more = json!({"address": "https://a.com", "also": ["cdn.com", "maps.org"]});
    let own = json!({"address": "login:home"});
    w.hub
        .publish("anna/lamps", 7, 70, 3, &file(json!([more, own])));
    w.later();
    w.click("Update to 3");
    w.wait_for("IT NOW ALSO WANTS TO SHOW WEB PAGES FROM");
    assert!(w.sees("maps.org") && w.sees("Your own Lamp box"));
    assert_eq!(w.version().as_deref(), Some("v2"));
    w.click("Allow and update");
    let p = &w.plugins()[0];
    // The box's address isn't given yet: that is asked about when it is.
    assert!(p.undecided_web().is_empty() && decided(&w).len() == 1);
    p.log_in("home", "http://lamps.local", "").unwrap();
    assert_eq!(p.undecided_web()[0].0, "http://lamps.local:80");

    w.click("More");
    w.click("Remove…");
    w.click("Remove");
    assert!(decided(&w).is_empty());
}

/// Handed over to someone else on GitHub: the same plugin, but not the same person.
#[test]
fn a_new_owner_is_worth_a_question() {
    let mut w = Window::new("owner");
    let file = lamps(&[], &["on"]);
    w.hub.publish("anna/lamps", 7, 70, 1, &file);
    w.look_up("anna/lamps");
    w.wait_for("It can't use the network");
    w.click("Install");
    w.hub.publish("mallory/lamps", 7, 666, 2, &file);
    w.later();
    w.click("Update to 2");
    w.wait_for("new owner");
    assert_eq!(w.version().as_deref(), Some("v1"));
}

/// An AI can put a link at the top of the window, and that is all it can do.
#[test]
fn what_an_ai_suggests_waits_for_an_answer() {
    const STRIP: &str = "Your AI suggests a plugin";
    let mut w = Window::new("suggest");
    w.hub
        .publish("example/lamps", 7, 1, 1, &lamps(&["a.com"], &[]));
    let mut ai = Suggestions::open(&w.dir);
    let dir = w.dir.clone();
    ai.suggest("https://github.com/example/lamps", &dir)
        .unwrap();
    ai.suggest("example/other", &dir).unwrap();

    // One at a time. Looking installs nothing, and after a cancel it still waits.
    w.wait_for(STRIP);
    assert!(w.sees("github.com/example/lamps") && !w.sees("example/other"));
    w.click("Look at it");
    w.wait_for("a.com");
    w.click("Cancel");
    assert!(w.sees("github.com/example/lamps"));
    assert_eq!(w.version(), None);

    w.click("Look at it");
    w.click("Install");
    assert_eq!(w.version().as_deref(), Some("v1"));
    assert!(
        ai.suggest("example/lamps", &dir).is_err(),
        "it is there already"
    );

    // The next one. A no is a no, until the person adds it themselves.
    w.wait_for("github.com/example/other");
    w.click("No thanks");
    assert!(!w.sees(STRIP));
    assert!(ai.suggest("example/other", &dir).is_err());

    // A link they paste themselves opens the dialog at once, without a strip.
    let other = json!({"id": "other", "name": "Other"});
    w.hub
        .publish("example/other", 8, 1, 1, &plugin(&other, &json!([])));
    w.look_up("example/other");
    w.wait_for("Install");
    assert!(!w.sees(STRIP));
}

/// What it is for comes from its README, beside what it wants. It is only words and pictures.
#[test]
fn the_readme_is_shown_before_installing() {
    let mut w = Window::new("readme");
    w.hub
        .publish("example/lamps", 7, 1, 1, &lamps(&["a.com"], &[]));
    let mut png = std::io::Cursor::new(Vec::new());
    let img = image::RgbaImage::from_pixel(64, 40, image::Rgba([9, 9, 9, 255]));
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let at = |path: &str| format!("/repositories/7/{path}?ref=v1");
    let readme = "# Lamps\n\nSee **every lamp** at once.\n\n![](docs/my%20home.png)\n\n\
                  ![](b.png) ![](broken.png) ![](gone.png)\n\n## Build\n\nNot this.";
    w.hub.set(&at("readme"), readme);
    w.hub.set(&at("contents/docs/my%20home.png"), png.clone());
    w.hub.set(&at("contents/b.png"), png);
    w.hub.set(&at("contents/broken.png"), "not a picture");

    w.look_up("example/lamps");
    w.wait_for("See every lamp at once.");
    // The window is narrow here: what it wants comes first.
    let top = |w: &Window, text: &str| {
        let is = |n: &&Node| Window::text(n).contains(text);
        w.seen.iter().find(is).and_then(Node::bounds).unwrap().y0
    };
    assert!(top(&w, "a.com") < top(&w, "See every lamp"));
    assert!(w.sees("Read more on GitHub") && !w.sees("Not this"));

    // In a wide one, side by side.
    w.width = 1280.0;
    w.draw(Vec::new());
    w.draw(Vec::new());
    assert!((top(&w, "IN ITS MAKER") - top(&w, "IT CAN REACH")).abs() < 40.0);
    w.click("Install");
    assert_eq!(w.version().as_deref(), Some("v1"));
}

/// A file somebody sent: the same questions as for one from GitHub, and a newer one takes its
/// place without losing anything.
#[test]
fn a_file_is_installed_and_updated() {
    let mut w = Window::new("file");
    let one = lamps(&["a.com"], &["on"]);
    w.drop_file("lamps (1).wasm", &one);
    w.wait_for("From the file lamps (1).wasm");
    assert!(w.sees("a.com") && w.sees("can't check who made this file"));
    assert!(w.sees("won't update by itself") && w.plugins().is_empty());
    w.click("Cancel");
    assert!(w.plugins().is_empty() && allowed(&w.dir).is_empty());

    w.drop_file("lamps (1).wasm", &one);
    w.click("Install");
    assert_eq!(allowed(&w.dir), ["a.com"]);
    let p = &w.plugins()[0];
    assert!(p.undecided_hosts().is_empty() && !p.open_to_ai());
    assert_eq!(p.made_by_others(), Some("a file on this computer"));
    w.wait_for("From a file · added");
    let data = PluginContext::new(&w.dir).plugin_dir("lamps");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("data.json"), "{}").unwrap();
    w.click("More");
    assert!(!w.sees("See it on GitHub"));
    w.switch();
    assert!(w.plugins()[0].open_to_ai());

    w.drop_file("again.wasm", &one);
    w.wait_for("You have this version of Lamps already");
    w.click("OK");

    // Nothing new, but it may be from anyone: shown all the same, with every address.
    w.drop_file(
        "lamps.wasm",
        &plugin(
            &json!({"id": "lamps", "name": "Lamps", "net": ["a.com"], "guide": "Better."}),
            &json!([{"name": "on", "description": "on"}]),
        ),
    );
    w.wait_for("Update Lamps?");
    assert!(w.sees("a.com") && w.sees("saved data and the login are kept"));
    w.click("Update");
    assert_eq!(w.plugins()[0].agent_guide(), "Better.");
    assert!(w.plugins()[0].open_to_ai() && data.join("data.json").exists());

    // More is a question, and a no changes nothing.
    let more = lamps(&["a.com", "b.com"], &["on"]);
    w.drop_file("lamps.wasm", &more);
    w.wait_for("IT NOW ALSO WANTS TO REACH");
    assert!(w.sees("b.com"));
    w.click("Cancel");
    assert_eq!(w.plugins()[0].agent_guide(), "Better.");
    w.drop_file("lamps.wasm", &more);
    w.click("Allow and update");
    assert_eq!(allowed(&w.dir), ["a.com", "b.com"]);
    assert!(data.join("data.json").exists());

    // Once it is on GitHub it can come from there, and later from a file again.
    w.hub
        .publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    w.look_up("anna/lamps");
    w.wait_for("takes the place of your own file");
    w.click("Install");
    assert_eq!(w.version().as_deref(), Some("v1"));
    w.drop_file("lamps.wasm", &more);
    w.wait_for("the one from github.com/anna/lamps");
    w.click("Allow and update");
    assert_eq!(w.version().as_deref(), Some(""));
    assert_eq!(w.plugins().len(), 1);
    assert!(data.join("data.json").exists());

    w.click("More");
    w.click("Remove…");
    w.click("Remove");
    assert!(w.plugins().is_empty() && !data.exists());
}

/// Put in the folder by hand first, under the name the browser gave it.
#[test]
fn a_file_takes_the_place_of_one_put_there_by_hand() {
    let mut w = Window::new("by-hand");
    let folder = hubba_wasm::folder(&w.dir);
    std::fs::create_dir_all(&folder).unwrap();
    let old = lamps(&["a.com"], &["on"]);
    std::fs::write(folder.join("lamps (1).wasm"), &old).unwrap();
    std::fs::write(folder.join("lamps (2).wasm"), &old).unwrap();
    w.later();
    assert!(w.plugins()[0].open_to_ai());
    w.drop_file("lamps.wasm", &lamps(&["a.com", "b.com"], &["on"]));
    w.wait_for("Update Lamps?");
    w.click("Allow and update");
    let (plugins, errors) = load_all(&PluginContext::new(&w.dir), &["tasks", "devices"]);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(plugins[0].file(), folder.join("lamps.wasm"));
    assert!(plugins[0].open_to_ai(), "it was before");
    // Only what was on the screen as new is allowed: the rest is asked about as before.
    assert_eq!(allowed(&w.dir), ["b.com"]);

    // Both can be taken away here, without looking for the folder.
    std::fs::write(folder.join("lamps (1).wasm"), &old).unwrap();
    w.click("More");
    w.click("Remove…");
    w.click("Remove");
    let left = std::fs::read_dir(&folder).unwrap().flatten();
    assert!(left
        .map(|e| e.path())
        .all(|f| !hubba_wasm::is_plugin_file(&f)));
}

#[test]
fn a_file_that_cant_be_added_says_why() {
    let mut w = Window::new("bad-file");
    w.drop_file("notes.wasm", b"hello");
    w.wait_for("notes.wasm is not a working plugin");
    assert!(w.sees("not a WebAssembly file"));
    w.click("OK");

    let newer = |import: &str, version: u32| {
        wat::parse_str(format!(
            r#"(module {import} (memory (export "memory") 1)
              (func (export "hubba_api_version") (result i32) (i32.const {version}))
              (func (export "hubba_call") (param i32) (result i32) (i32.const 0)))"#
        ))
        .unwrap()
    };
    let import = r#"(import "hubba" "smell" (func (param i32)))"#;
    for file in [newer("", 9), newer(import, 1)] {
        w.drop_file("next.wasm", &file);
        w.wait_for("next.wasm needs a newer hubba");
        assert!(w.sees("Update hubba under Settings"));
        w.click("OK");
    }

    w.drop_file(
        "tasks.wasm",
        &plugin(&json!({"id": "tasks", "name": "Better"}), &json!([])),
    );
    w.wait_for("Better can't be added");
    w.click("OK");

    // Something else is left to the page, and two at once are refused.
    w.drop_file("photo.png", b"");
    assert!(!w.sees("OK"));
    w.dropped.push(w.dir.join("a.wasm"));
    w.drop_file("b.wasm", b"");
    w.wait_for("One plugin at a time");
    assert!(w.plugins().is_empty() && install::installed(&w.dir).is_empty());
}
