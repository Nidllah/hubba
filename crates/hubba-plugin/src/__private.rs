//! What [`crate::register!`] expands to: answering hubba's requests (see `ABI.md`).
//! Not part of the API plugins use.

use std::cell::RefCell;

use serde_json::{json, Value};

use crate::{sys, NavStatus, Plugin, Ui};

/// What the plugin last reported, so it is only sent again when it changes.
struct Reported {
    location: String,
    nav: NavStatus,
    /// As sent (`-1` = unknown); `None` before the first report.
    search_revision: Option<i64>,
}

thread_local! {
    static REPORTED: RefCell<Reported> = const {
        RefCell::new(Reported {
            location: String::new(),
            nav: NavStatus::Idle,
            search_revision: None,
        })
    };
}

fn install_panic_hook() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let text = info.to_string();
            sys::log(0, &text);
            sys::panic(&text);
        }));
    });
}

/// Answer one request. Returns 0 (ok) or 1 (error, output is the message).
pub fn call<P: Plugin>(slot: &RefCell<Option<P>>, input_len: i32) -> i32 {
    install_panic_hook();
    let input = sys::input(usize::try_from(input_len).unwrap_or(0));
    let request: Value = match serde_json::from_slice(&input) {
        Ok(v) => v,
        Err(e) => return answer(Err(format!("bad request: {e}"))),
    };
    let method = request["method"].as_str().unwrap_or_default();
    if method == "info" {
        return answer(Ok(json!(P::info())));
    }
    let mut slot = slot.borrow_mut();
    let plugin = slot.get_or_insert_with(P::new);
    let result = dispatch(plugin, method, &request);
    report(plugin);
    answer(result)
}

fn dispatch<P: Plugin>(plugin: &mut P, method: &str, request: &Value) -> Result<Value, String> {
    let text = |key: &str| request[key].as_str().unwrap_or_default().to_owned();
    match method {
        "refresh" => plugin.refresh(),
        "tools" => return Ok(json!(plugin.tools())),
        "call_tool" => {
            let args = match &request["args"] {
                Value::Null => json!({}),
                a => a.clone(),
            };
            return plugin.call_tool(&text("name"), args);
        }
        "search_items" => return Ok(json!(plugin.search_items())),
        "open_item" => plugin.open_item(&text("id")),
        "actions" => {
            let on_page = request["on_page"].as_bool().unwrap_or_default();
            return Ok(json!(plugin.actions(on_page)));
        }
        "run_action" => plugin.run_action(&text("id")),
        "go_home" => plugin.go_home(),
        "go_to_location" => plugin.go_to_location(&text("location")),
        "switched_off" => plugin.switched_off(),
        "ui" => plugin.ui(&mut Ui::new()),
        "settings_ui" => plugin.settings_ui(&mut Ui::new()),
        // Newer hubba, newer request: the default answer.
        _ => {}
    }
    Ok(Value::Null)
}

/// Tell hubba what changed in the plugin's location, sidebar look and search data.
fn report<P: Plugin>(plugin: &P) {
    REPORTED.with(|r| {
        let mut r = r.borrow_mut();
        let location = plugin.location();
        if location != r.location {
            sys::set_location(&location);
            r.location = location;
        }
        let nav = plugin.nav_status();
        if nav != r.nav {
            let (kind, count) = match nav {
                NavStatus::Idle => (0, 0),
                NavStatus::Active(n) => (1, i32::try_from(n).unwrap_or(i32::MAX)),
                NavStatus::Attention => (2, 0),
            };
            sys::set_nav_status(kind, count);
            r.nav = nav;
        }
        let rev = plugin.search_revision().map_or(-1, u64::cast_signed);
        if r.search_revision != Some(rev) {
            sys::set_search_revision(rev);
            r.search_revision = Some(rev);
        }
    });
}

fn answer(result: Result<Value, String>) -> i32 {
    match result {
        Ok(Value::Null) => 0,
        Ok(v) => {
            sys::output(&serde_json::to_vec(&v).unwrap_or_default());
            0
        }
        Err(e) => {
            sys::output(e.as_bytes());
            1
        }
    }
}
