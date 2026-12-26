//! The phone's side of hubba on a Linux computer, to test it against a real hubba or
//! against the app in an emulator:
//!
//! ```text
//! cargo run --example other_end -- DATA_DIR NAME ADAPTER ROUTER [--trust] [--yes] [--again]
//! ```
//!
//! Takes requests as JSON lines (`hubba_devices::phone::Ask`; in `device`, `*` is the
//! first device there is) and prints what changes. `--trust`: this network is ours.
//! `--again`: another connection to it than without. `--yes`: say yes to every pairing code. That is the person's to do anywhere else.

use std::io::BufRead;
use std::time::Duration;

use hubba_devices::phone::{take_happened, wait, Phone};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [data, name, adapter, router, flags @ ..] = &args[..] else {
        panic!("DATA_DIR NAME ADAPTER ROUTER [--trust] [--yes] [--again]");
    };
    let has = |f: &str| flags.iter().any(|x| x == f);
    let (trust, yes) = (has("--trust"), has("--yes"));
    let connection = if has("--again") { "second" } else { "first" };
    let arrivals = std::path::Path::new(data).join("arrivals");
    let phone: &Phone = Box::leak(Box::new(
        Phone::start(data.into(), arrivals, name).expect("start"),
    ));
    phone
        .set_networks(&format!(
            r#"[{{"adapter":"{adapter}","router":"{router}","connection":"{connection}","kind":"wifi"}}]"#
        ))
        .expect("networks");
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let id = part(&phone.state(), r#""devices":[{"id":""#).unwrap_or_default();
            if let Err(e) = phone.command(&line.replace('*', &id)) {
                println!("REFUSED {e}");
            }
        }
    });
    let (mut seen, mut last) = (0, String::new());
    loop {
        seen = wait(seen, Duration::from_secs(60));
        let happened = take_happened();
        if happened != "[]" {
            println!("HAPPENED {happened}");
        }
        let state = phone.state();
        if state != last {
            println!("STATE {state}");
        }
        if trust && state.contains(r#""state":"new""#) {
            if let Some(n) = part(&state, r#""network":{"id":""#) {
                let _ = phone.command(&format!(
                    r#"{{"t":"trust_network","network":"{n}","yes":true}}"#
                ));
            }
        }
        if yes {
            for d in state.split(r#"{"id":""#).skip(1) {
                let id = d.split('"').next().unwrap_or_default();
                let asked = d.contains(r#""pairing":""#)
                    && !d.contains(r#""code":"""#)
                    && d.contains(r#""confirmed":false"#);
                if asked && id.len() == 64 {
                    let _ = phone.command(&format!(r#"{{"t":"accept_pair","device":"{id}"}}"#));
                }
            }
        }
        last = state;
    }
}

/// The text between `after` and the next quote.
fn part(json: &str, after: &str) -> Option<String> {
    let rest = &json[json.find(after)? + after.len()..];
    Some(rest.split('"').next()?.to_owned())
}
