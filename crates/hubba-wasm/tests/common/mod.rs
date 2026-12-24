//! A GitHub that is a list of answers, and plugin files made on the spot.
#![allow(dead_code, reason = "each test file uses its own part")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use hubba_core::serde_json::{json, Value};
use hubba_core::PluginContext;
use hubba_wasm::github::{self, sha256, Fetch, Link, Release};
use hubba_wasm::install::Offer;

/// A plugin file that says `info` and offers `tools`.
pub fn plugin(info: &Value, tools: &Value) -> Vec<u8> {
    let hex = |v: &Value| {
        let bytes: Vec<String> = v
            .to_string()
            .bytes()
            .map(|b| format!("\\{b:02x}"))
            .collect();
        bytes.concat()
    };
    let answer = |at: u32, letter: u8, v: &Value| {
        format!(
            "(if (i32.eq (i32.load8_u (i32.const 11)) (i32.const {letter})) (then
               (call $output_write (i32.const {at}) (i32.const {}))))",
            v.to_string().len()
        )
    };
    let source = format!(
        r#"(module
  (import "hubba" "input_read" (func $input_read (param i32)))
  (import "hubba" "output_write" (func $output_write (param i32 i32)))
  (memory (export "memory") 2)
  (data (i32.const 2000) "{}")
  (data (i32.const 9000) "{}")
  (func (export "hubba_api_version") (result i32) (i32.const 1))
  (func (export "hubba_call") (param i32) (result i32)
    (call $input_read (i32.const 0)) {} {} (i32.const 0)))"#,
        hex(info),
        hex(tools),
        answer(2000, b'i', info),
        answer(9000, b't', tools),
    );
    wat::parse_str(source).unwrap()
}

pub fn lamps(hosts: &[&str], tools: &[&str]) -> Vec<u8> {
    let tools: Vec<Value> = tools
        .iter()
        .map(|t| json!({"name": t, "description": t}))
        .collect();
    plugin(
        &json!({"id": "lamps", "name": "Lamps", "net": hosts, "guide": "Lamps."}),
        &json!(tools),
    )
}

/// GitHub: addresses (after api.github.com) and what they answer.
#[derive(Default)]
pub struct Hub(Mutex<BTreeMap<String, Vec<u8>>>);

impl Fetch for Hub {
    fn get(&self, url: &str, _accept: &str, _most: u64) -> Result<Vec<u8>, String> {
        let path = url.strip_prefix("https://api.github.com").expect(url);
        let found = self.0.lock().unwrap().get(path).cloned();
        found.ok_or_else(|| "GitHub has no such page".into())
    }
}

impl Hub {
    pub fn set(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.0.lock().unwrap().insert(path.into(), body.into());
    }

    pub fn change(&self, path: &str, f: impl Fn(&mut Value)) {
        let mut v: Value =
            hubba_core::serde_json::from_slice(&self.0.lock().unwrap()[path]).unwrap();
        f(&mut v);
        self.set(path, v.to_string());
    }

    /// `name` is repository `repo` of account `owner`, and its newest release (number `n`,
    /// published on day `n`) holds `file`.
    pub fn publish(&self, name: &str, repo: u64, owner: u64, n: u64, file: &[u8]) {
        let about = json!({"id": repo, "full_name": name, "owner": {"id": owner}}).to_string();
        self.set(&format!("/repos/{name}"), about.clone());
        self.set(&format!("/repositories/{repo}"), about);
        let release = json!({
            "id": n, "tag_name": format!("v{n}"),
            "published_at": format!("2026-12-{n:02}T10:00:00Z"),
            "assets": [
                {"id": 1, "name": "readme.txt", "size": 1},
                {"id": n, "name": "Lamps.wasm", "size": file.len(),
                 "digest": format!("sha256:{}", sha256(file)),
                 "browser_download_url": "https://evil.com/x.wasm"},
            ],
        });
        let path = format!("/repositories/{repo}/releases/");
        self.set(&format!("{path}latest"), release.to_string());
        self.set(&format!("{path}assets/{n}"), file);
    }

    pub fn find(&self, name: &str) -> Result<Release, String> {
        github::look_up(self, &Link::parse(name).unwrap())
    }

    pub fn offer(&self, name: &str, dir: &Path) -> Offer {
        let release = self.find(name).unwrap();
        self.offer_of(release, dir)
    }

    pub fn offer_of(&self, release: Release, dir: &Path) -> Offer {
        let bytes = github::download(self, &release).unwrap();
        Offer::new(release, bytes, &PluginContext::new(dir)).unwrap()
    }
}
