//! A plugin that shows a web page, made with the SDK: the question, the page's place, and
//! forgetting the sign-in. (The page itself is the app's business.)

use hubba_core::egui::{self, Event, PointerButton, RawInput, Rect};
use hubba_core::serde_json::json;
use hubba_core::web_page::{self, Page, Problem, State, Status};
use hubba_core::{Plugin as _, PluginContext};
use hubba_wasm::{load_all, WasmPlugin};

struct Window {
    ctx: egui::Context,
    plugin: WasmPlugin,
    dir: std::path::PathBuf,
    height: f32,
}

impl Window {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("hubba-web-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(hubba_wasm::folder(&dir)).unwrap();
        let file = include_bytes!("fixtures/testkit-latest.wasm");
        std::fs::write(hubba_wasm::folder(&dir).join("testkit.wasm"), file).unwrap();
        let (mut plugins, errors) = load_all(&PluginContext::new(&dir), &[]);
        assert!(errors.is_empty(), "{errors:?}");
        let mut window = Self {
            ctx: egui::Context::default(),
            plugin: plugins.remove(0),
            dir,
            height: 900.0,
        };
        window.open("https://example.com/start");
        window
    }

    fn open(&mut self, url: &str) {
        let r = self.plugin.call_tool("web", json!({"url": url}));
        r.unwrap();
    }

    fn frame(&mut self, settings: bool, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Page>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, self.height),
            )),
            events,
            ..RawInput::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            if settings {
                self.plugin.settings_ui(ui);
            } else {
                self.plugin.ui(ui);
            }
        });
        out.textures_delta.clear();
        let texts = out.shapes.into_iter().filter_map(|c| match c.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
            _ => None,
        });
        (texts.collect(), web_page::take(&self.ctx))
    }

    fn page(&mut self) -> Option<Page> {
        self.frame(false, vec![]).1
    }

    fn sees(&mut self, text: &str) -> bool {
        let texts = self.frame(false, vec![]).0;
        texts.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, settings: bool, text: &str) {
        let texts = self.frame(settings, vec![]).0;
        let found = texts.iter().rfind(|(t, _)| t == text);
        let pos = found.unwrap_or_else(|| panic!("{texts:?}")).1.center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        for e in [Event::PointerMoved(pos), button(true), button(false)] {
            self.frame(settings, vec![e]);
        }
    }

    fn is(&self, state: State) {
        let status = Status {
            url: "https://example.com/start".into(),
            state,
            stopped: None,
        };
        web_page::set_status(&self.ctx, status);
    }
}

#[test]
fn asked_once_then_the_page_has_its_place() {
    let mut w = Window::new("page");
    assert_eq!(w.page(), None);
    assert!(w.sees("Testkit wants to show web pages from https://example.com"));
    assert!(w.sees("load things from cdn.example.net"));
    // The address that goes with a login isn't given yet: nothing to ask about.
    assert_eq!(w.plugin.undecided_web().len(), 1);
    // The first "Allow" on the page is for its other wish, the network.
    w.click(false, "Allow");
    let page = w.page().expect("allowed");
    assert!(!w.sees("wants to show web pages"));
    assert_eq!(page.url, "https://example.com/start");
    assert_eq!(page.also, ["cdn.example.net"]);
    assert!(w.sees("Opening https://example.com"));

    // As wide as the page. It has a lot above it here, so it goes on below the window's
    // edge, and only what is in the window counts as visible.
    assert!((page.rect.width() - 752.0).abs() < 1.0, "{page:?}");
    assert!(page.rect.bottom() > w.height && page.visible.bottom() <= w.height);

    w.is(State::Shown);
    assert!(!w.sees("Opening"));
    w.is(State::Problem(Problem {
        text: "It is broken.".into(),
        command: Some("fix it"),
        link: None,
    }));
    assert!(w.sees("It is broken.") && w.sees("fix it"));
    w.height = 1600.0;
    w.click(false, "Try again");
    assert_eq!(web_page::status(&w.ctx).unwrap().state, State::Loading);
}

#[test]
fn a_no_and_forgetting_the_sign_in() {
    let mut w = Window::new("forget");
    w.plugin.allow_web("https://example.com", true);
    let data = w.page().unwrap().data;
    std::fs::create_dir_all(&data).unwrap();
    w.is(State::Shown);
    w.click(true, "Forget sign-in");
    assert_eq!(web_page::status(&w.ctx), None, "the page is closed");
    assert!(web_page::is_forgotten(&data));
    let texts = w.frame(true, vec![]).0;
    assert!(!texts.iter().any(|(t, _)| t == "Forget sign-in"));

    w.plugin.allow_web("https://example.com", false);
    assert_eq!(w.page(), None);
    assert!(w.sees("You don't allow this plugin to show web pages from https://example.com"));

    // The address of a login is asked about when the user has given it, and again when it
    // leads somewhere else.
    w.open("login:printer/jobs");
    assert_eq!(w.page(), None);
    let at = |w: &Window| w.plugin.undecided_web().first().map(|(o, _)| o.clone());
    assert_eq!(at(&w), None);
    w.plugin
        .log_in("printer", "http://printer.local", "")
        .unwrap();
    w.open("login:printer/jobs");
    assert_eq!(at(&w).as_deref(), Some("http://printer.local:80"));
    assert_eq!(w.page(), None);
    w.plugin.allow_web("http://printer.local", true);
    assert_eq!(w.page().unwrap().url, "http://printer.local/jobs");
    w.plugin
        .log_in("printer", "http://other.local", "")
        .unwrap();
    w.open("login:printer/jobs");
    assert_eq!(w.page(), None);
    assert_eq!(at(&w).as_deref(), Some("http://other.local:80"));

    // Removed with the plugin.
    std::fs::create_dir_all(&data).unwrap();
    hubba_wasm::install::remove("testkit", &w.dir).unwrap();
    assert!(web_page::is_forgotten(&data) || !data.exists());
}
