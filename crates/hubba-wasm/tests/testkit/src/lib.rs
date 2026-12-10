use hubba_plugin::{
    args, json, register, Info, JsonStore, NavStatus, Plugin, SearchItem, Tool, ToolResult, Value,
};

pub struct Testkit {
    data: JsonStore<Value>,
    open: String,
}

impl Plugin for Testkit {
    fn info() -> Info {
        Info {
            id: "testkit",
            name: "Testkit",
            icon: "T",
            description: "Misbehaves on purpose.",
            guide: "Only for tests.",
        }
    }

    fn new() -> Self {
        Self {
            data: JsonStore::open("data.json"),
            open: String::new(),
        }
    }

    fn refresh(&mut self) {
        self.data.reload_if_changed();
    }

    fn tools(&self) -> Vec<Tool> {
        [
            "echo", "fail", "panic", "spin", "grow", "save", "load", "now",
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
            "load" => Ok(self.data.get().clone()),
            "now" => Ok(json!(hubba_plugin::now_ms())),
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

    fn go_home(&mut self) {
        self.open.clear();
    }

    fn location(&self) -> String {
        self.open.clone()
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
