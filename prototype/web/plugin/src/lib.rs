//! Only for trying web pages in hubba, on this branch.
use hubba_plugin::{json, register, Action, Info, Login, Plugin, Tool, ToolResult, Ui, Value, WebAddress};

#[derive(Default)]
struct Demo {
    path: String,
    text: String,
}

impl Plugin for Demo {
    fn info() -> Info {
        Info {
            id: "webdemo",
            name: "My home",
            icon: "⌂",
            logins: &[Login { key: "home", name: "Home", ..Login::EMPTY }],
            web: &[
                WebAddress { address: "http://localhost:8124", also: &["127.0.0.2"] },
                WebAddress { address: "login:home", also: &[] },
            ],
            ..Info::default()
        }
    }
    fn new() -> Self {
        Self { path: option_env!("WEB_PATH").unwrap_or("http://localhost:8124/home").into(), ..Self::default() }
    }
    fn tools(&self) -> Vec<Tool> {
        vec![Tool::new("go", "x", json!({"type": "object"}))]
    }
    fn call_tool(&mut self, _: &str, _: Value) -> ToolResult {
        Ok(Value::Null)
    }
    fn actions(&self, _: bool) -> Vec<Action> {
        ["home", "escape", "second", "gone"]
            .iter()
            .map(|p| Action { id: (*p).into(), title: format!("Show {p}"), ..Action::default() })
            .collect()
    }
    fn run_action(&mut self, id: &str) {
        self.path = if id == "gone" { "login:home/x".into() } else { format!("http://localhost:8124/{id}") };
    }
    fn ui(&mut self, ui: &mut Ui) {
        ui.row(|ui| {
            for p in ["home", "escape", "second", "gone"] {
                if ui.button(p) {
                    self.run_action(p);
                }
                ui.tooltip("A tooltip of hubba's own,\nwhich hangs down over the page\nand has three lines");
            }
            ui.text_input("Type here", &mut self.text);
        });
        if self.path.ends_with("second") {
            for i in 0..12 { ui.label(&format!("Line {i}")); }
            ui.web_page_of_height(&self.path, 500.0);
            for i in 0..12 { ui.label(&format!("Line {i} below")); }
        } else {
            ui.web_page(&self.path);
        }
    }
}
register!(Demo);
