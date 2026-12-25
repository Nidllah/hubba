use hubba_plugin::{
    args, json, register, ws, Action, Info, JsonStore, Login, NavStatus, Plugin, SearchItem, Text,
    Tool, ToolResult, Ui, Value, WebAddress,
};

pub struct Testkit {
    data: JsonStore<Value>,
    open: String,
    frames: u64,
    crash_in_frame: bool,
    text: String,
    on: bool,
    level: f64,
    live: Option<ws::Connection>,
    heard: Vec<String>,
    /// The web page on its page, if any.
    web: String,
}

impl Testkit {
    fn listen(&mut self) {
        while let Some(event) = self.live.as_ref().and_then(ws::Connection::next) {
            self.hear(event);
        }
    }

    fn hear(&mut self, event: ws::Event) {
        match event {
            ws::Event::Message(text) => self.heard.push(text),
            ws::Event::Closed(why) => {
                self.live = None;
                let of = why.permission.unwrap_or_default();
                self.heard.push(format!("closed {of}: {}", why.message));
            }
        }
    }
}

impl Plugin for Testkit {
    fn info() -> Info {
        Info {
            id: "testkit",
            name: "Testkit",
            icon: "T",
            description: "Misbehaves on purpose.",
            guide: "Only for tests.",
            has_settings: true,
            net: &["127.0.0.1"],
            logins: &[
                Login {
                    key: "home",
                    name: "Home",
                    address: "http://homeassistant.local:8123",
                    secret: "Token",
                    help: "On the back of the box.",
                    header: "Authorization: Bearer {secret}",
                    first_message: r#"{"type": "auth", "access_token": "{secret}"}"#,
                },
                Login {
                    key: "printer",
                    name: "Printer",
                    address: "",
                    secret: "",
                    help: "",
                    header: "",
                    first_message: "",
                },
            ],
            web: &[
                WebAddress {
                    address: "https://example.com",
                    also: &["cdn.example.net"],
                },
                WebAddress {
                    address: "login:printer",
                    also: &[],
                },
            ],
        }
    }

    fn new() -> Self {
        Self {
            data: JsonStore::open("data.json"),
            open: String::new(),
            frames: 0,
            crash_in_frame: false,
            text: "hello".into(),
            on: true,
            level: 0.5,
            live: None,
            heard: Vec::new(),
            web: String::new(),
        }
    }

    fn refresh(&mut self) {
        self.data.reload_if_changed();
        self.listen();
    }

    fn tools(&self) -> Vec<Tool> {
        [
            "echo", "fail", "panic", "spin", "grow", "save", "load", "now", "push",
        ]
        .iter()
        .map(|n| Tool::new(n, "test", json!({"type": "object"})))
        .collect()
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        match name {
            "echo" => Ok(args),
            "fail" => Err("refused".into()),
            "panic" => panic!("on purpose"),
            "spin" => {
                let mut n: u64 = 0;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            "grow" => {
                let mut v: Vec<Vec<u8>> = Vec::new();
                loop {
                    v.push(vec![1; 16 << 20]);
                }
            }
            "save" => {
                let value = args.get("value").cloned().unwrap_or(Value::Null);
                self.data.update(|d| *d = value);
                Ok(json!("saved"))
            }
            // Add `value` to the list that is saved.
            "push" => {
                let value = args.get("value").cloned().unwrap_or(Value::Null);
                Ok(json!(self.data.update(|d| {
                    if !d.is_array() {
                        *d = json!([]);
                    }
                    let all = d.as_array_mut().expect("made a list above");
                    all.push(value);
                    all.len()
                })))
            }
            // As a version of the plugin would that keeps something else in the file.
            "save_as_list" => {
                let mut list: JsonStore<Vec<i64>> = JsonStore::open("data.json");
                list.update(|l| l.push(args["value"].as_i64().unwrap_or(0)));
                Ok(json!(list.get()))
            }
            "wait_while_saving" => {
                let r = self
                    .data
                    .update(|_| hubba_plugin::http::get("https://127.0.0.1/").wait());
                Ok(json!(r.is_ok()))
            }
            "load" => Ok(self.data.get().clone()),
            "now" => Ok(json!(hubba_plugin::now_ms())),
            "frames" => Ok(json!(self.frames)),
            "fetch" => {
                let url = args::required_str(&args, "url")?;
                let headers = args.get("headers").and_then(Value::as_object);
                let headers: Vec<(&str, &str)> = headers
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)))
                    .collect();
                match hubba_plugin::http::get_with(url, &headers).wait() {
                    Ok(r) => Ok(json!({"status": r.status, "headers": r.headers, "body": r.body})),
                    Err(e) => Ok(json!({"error": e.message, "permission": e.permission})),
                }
            }
            // Connect to `url`, or `say` something on the connection there is.
            "live" => {
                if let Some(url) = args::str(&args, "url") {
                    self.heard.clear();
                    self.live = Some(ws::connect(url));
                }
                match (args::str(&args, "say"), &self.live) {
                    (Some(text), Some(live)) => Ok(json!(live.send(text))),
                    _ => Ok(Value::Null),
                }
            }
            // What came, after waiting for something if there is nothing yet.
            "heard" => {
                if self.heard.is_empty() {
                    if let Some(event) = self.live.as_ref().and_then(|l| l.wait(10_000)) {
                        self.hear(event);
                    }
                }
                Ok(json!(std::mem::take(&mut self.heard)))
            }
            "hang_up" => {
                self.live = None;
                Ok(Value::Null)
            }
            "level" => {
                if let Some(to) = args["to"].as_f64() {
                    self.level = to;
                }
                Ok(json!(self.level))
            }
            "web" => {
                args::required_str(&args, "url")?.clone_into(&mut self.web);
                Ok(Value::Null)
            }
            "crash_ui" => {
                self.crash_in_frame = true;
                Ok(json!("armed"))
            }
            _ => Err(format!("unknown tool: {name} {:?}", args::str(&args, "x"))),
        }
    }

    fn search_items(&self) -> Vec<SearchItem> {
        vec![SearchItem {
            id: "one".into(),
            title: "First item".into(),
            ..SearchItem::default()
        }]
    }

    fn search_revision(&self) -> Option<u64> {
        Some(self.data.generation())
    }

    fn open_item(&mut self, item_id: &str) {
        self.open = item_id.to_owned();
    }

    fn actions(&self, on_page: bool) -> Vec<Action> {
        let mut all = vec![Action {
            id: "open".into(),
            title: "Open the first".into(),
            ..Action::default()
        }];
        if on_page {
            all.push(Action {
                id: "off".into(),
                title: "Switch it off".into(),
                keywords: "lamp".into(),
            });
        }
        all
    }

    fn run_action(&mut self, action_id: &str) {
        match action_id {
            "open" => self.open = "one".into(),
            "push 3" => {
                let _ = self.call_tool("push", json!({"value": 3}));
            }
            _ => self.on = false,
        }
    }

    fn go_home(&mut self) {
        self.open.clear();
    }

    fn location(&self) -> String {
        self.open.clone()
    }

    /// Every widget once, nested containers, and a crash halfway through a card.
    fn ui(&mut self, ui: &mut Ui) {
        self.frames += 1;
        self.listen();
        ui.heading("Testkit");
        ui.label("label");
        ui.muted("muted");
        ui.strong("strong");
        ui.text("styled", Text::SMALL | Text::MONO | Text::WARNING);
        ui.section("section");
        ui.row(|ui| {
            let _ = ui.button("button");
            let _ = ui.primary_button("primary");
            let _ = ui.quiet_button("quiet");
            let _ = ui.link_button("link");
            let _ = ui.danger_button("danger");
            let _ = ui.remove_button();
            ui.tooltip("remove");
        });
        ui.card(|ui| {
            ui.toggle("toggle", &mut self.on);
            ui.checkbox("checkbox", &mut self.on);
            ui.text_input("hint", &mut self.text);
            let _ = ui.enter_pressed();
            ui.multiline_input("hint", &mut self.text);
            ui.password_input("hint", &mut self.text);
            ui.slider("slider", &mut self.level, 0.0, 1.0);
            ui.slider_step("steps", &mut self.level, 0.0, 10.0, 1.0);
            if self.crash_in_frame {
                panic!("crash while drawing");
            }
        });
        ui.row(|ui| {
            for i in 0..3 {
                ui.tile(120.0, |ui| ui.label(&format!("tile {i}")));
            }
            ui.column(|ui| {
                ui.chip("chip");
                ui.chip_colored("green", 0x22a06b);
                let _ = ui.chip_button("click");
            });
        });
        ui.card_selected(|ui| ui.progress(0.3, "30 %"));
        ui.enabled(false, |ui| {
            let _ = ui.button("disabled");
        });
        ui.hyperlink("hubba", "https://github.com/Nidllah/hubba");
        ui.separator();
        ui.space(4.0);
        let _ = (ui.hovered(), ui.available_width());
        if !self.web.is_empty() {
            ui.web_page(&self.web);
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui) {
        ui.toggle("setting", &mut self.on);
    }

    fn nav_status(&self) -> NavStatus {
        if self.open.is_empty() {
            NavStatus::Idle
        } else {
            NavStatus::Active(1)
        }
    }
}

register!(Testkit);
