//! Installing, updating and removing plugins from GitHub, with a GitHub that is a list of
//! answers, and what someone could try along the way.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hubba_core::serde_json::{json, Value};
use hubba_core::{Plugin, PluginContext};
use hubba_wasm::github::{self, sha256, Fetch, Link, Release};
use hubba_wasm::install::{self, install, installed, remove, Now, Offer};
use hubba_wasm::{load_all, LoadError, WasmPlugin};

/// A plugin file that says `info` and offers `tools`.
fn plugin(info: &Value, tools: &Value) -> Vec<u8> {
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

fn lamps(hosts: &[&str], tools: &[&str]) -> Vec<u8> {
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
struct Hub(RefCell<BTreeMap<String, Vec<u8>>>);

impl Fetch for Hub {
    fn get(&self, url: &str, _accept: &str, _most: u64) -> Result<Vec<u8>, String> {
        let path = url.strip_prefix("https://api.github.com").expect(url);
        let found = self.0.borrow().get(path).cloned();
        found.ok_or_else(|| "GitHub has no such page".into())
    }
}

impl Hub {
    fn set(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.0.borrow_mut().insert(path.into(), body.into());
    }

    fn change(&self, path: &str, f: impl Fn(&mut Value)) {
        let mut v: Value = hubba_core::serde_json::from_slice(&self.0.borrow()[path]).unwrap();
        f(&mut v);
        self.set(path, v.to_string());
    }

    /// `name` is repository `repo` of account `owner`, and its newest release (number `n`,
    /// published on day `n`) holds `file`.
    fn publish(&self, name: &str, repo: u64, owner: u64, n: u64, file: &[u8]) {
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

    fn find(&self, name: &str) -> Result<Release, String> {
        github::look_up(self, &Link::parse(name).unwrap())
    }

    fn offer(&self, name: &str, dir: &Path) -> Offer {
        let release = self.find(name).unwrap();
        self.offer_of(release, dir)
    }

    fn offer_of(&self, release: Release, dir: &Path) -> Offer {
        let bytes = github::download(self, &release).unwrap();
        Offer::new(release, bytes, &PluginContext::new(dir)).unwrap()
    }
}

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hubba-github-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn load(dir: &Path) -> (Vec<WasmPlugin>, Vec<LoadError>) {
    load_all(&PluginContext::new(dir), &["tasks", "devices"])
}

const BUILT_IN: [(&str, &str); 2] = [("tasks", "Tasks"), ("devices", "Devices")];

/// Install the newest release of `name`, as a person who says yes to everything.
fn put(hub: &Hub, name: &str, dir: &Path) -> Result<(), String> {
    let (plugins, _) = load(dir);
    let own = plugins.iter().map(|p| (p.id(), p.name()));
    let running = BUILT_IN.into_iter().chain(own);
    install(&hub.offer(name, dir), dir, running, false)
}

fn saved(dir: &Path, text: &str) -> PathBuf {
    let file = dir.join("plugins/lamps/data.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

#[test]
fn install_update_remove() {
    let (hub, dir) = (Hub::default(), data_dir("all"));
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    let offer = hub.offer("https://github.com/anna/lamps", &dir);
    assert_eq!(offer.plugin().name(), "Lamps");
    assert_eq!(offer.plugin().declared_hosts(), ["a.com"]);
    assert_eq!(offer.now(&dir, BUILT_IN), Ok(Now::Nothing));
    assert!(!dir.exists(), "looking at an offer changes nothing");
    install(&offer, &dir, BUILT_IN, false).unwrap();

    let (plugins, errors) = load(&dir);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(plugins[0].made_by_others(), Some("github.com/anna/lamps"));
    plugins[0].allow_host("a.com", true);
    let data = saved(&dir, "1");
    let have = installed(&dir)["lamps"].clone();
    assert!(!have.is_older_than(&hub.find("anna/lamps").unwrap()));

    // The next version wants more. The repository has a new name too.
    let v2 = lamps(&["a.com", "b.com"], &["on", "off"]);
    hub.publish("anna/hubba-lamps", 7, 70, 2, &v2);
    let release = github::look_again(&hub, &have.repo).unwrap();
    assert!(have.is_older_than(&release));
    let offer = hub.offer_of(release, &dir);
    let changes = offer.changes(&have, &plugins[0]);
    assert_eq!(changes.hosts, ["b.com"]);
    assert_eq!(changes.tools, ["off"]);
    assert!(!changes.new_owner);
    let running = BUILT_IN.into_iter().chain([("lamps", "Lamps")]);
    install(&offer, &dir, running, false).unwrap();
    let (plugins, errors) = load(&dir);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(installed(&dir)["lamps"].version, "v2");
    // What it had stays, and only the new address is asked about.
    assert_eq!(plugins[0].undecided_hosts(), ["b.com"]);
    assert!(data.exists());

    // An older release that is called the latest isn't an update.
    let have = installed(&dir)["lamps"].clone();
    hub.publish("anna/hubba-lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    assert!(!have.is_older_than(&github::look_again(&hub, &have.repo).unwrap()));

    remove("lamps", &dir).unwrap();
    let (plugins, errors) = load(&dir);
    assert!(plugins.is_empty() && errors.is_empty() && installed(&dir).is_empty());
    assert!(!data.exists());
    let aside = std::fs::read_dir(dir.join("plugins/.removed")).unwrap();
    assert_eq!(aside.count(), 1, "its data is put aside, not deleted");

    // Installed again, it starts from nothing.
    put(&hub, "anna/hubba-lamps", &dir).unwrap();
    assert_eq!(load(&dir).0[0].undecided_hosts(), ["a.com"]);
    assert!(remove("../tasks", &dir).is_err() && remove("tasks", &dir).is_err());
}

#[test]
fn someone_elses_plugin_with_the_same_id() {
    let (hub, dir) = (Hub::default(), data_dir("same"));
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    hub.publish("evil/lamps", 8, 80, 2, &lamps(&["a.com"], &["on"]));
    put(&hub, "anna/lamps", &dir).unwrap();
    let e = put(&hub, "evil/lamps", &dir).unwrap_err();
    assert!(
        e.contains("belongs to the plugin from github.com/anna/lamps"),
        "{e}"
    );
}

#[test]
fn a_file_deleted_by_hand_doesnt_keep_its_id() {
    let (hub, dir) = (Hub::default(), data_dir("gone"));
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    hub.publish("bo/lamps", 8, 80, 2, &lamps(&["a.com"], &["on"]));
    put(&hub, "anna/lamps", &dir).unwrap();
    std::fs::remove_file(dir.join("my-plugins/lamps.wasm")).unwrap();
    assert!(put(&hub, "bo/lamps", &dir).is_err());
    remove("lamps", &dir).unwrap();
    put(&hub, "bo/lamps", &dir).unwrap();
    assert_eq!(
        load(&dir).0[0].made_by_others(),
        Some("github.com/bo/lamps")
    );
    assert!(remove("tasks", &dir).is_err());
}

#[test]
fn the_name_was_taken_over_by_someone_else() {
    let (hub, dir) = (Hub::default(), data_dir("jacked"));
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    put(&hub, "anna/lamps", &dir).unwrap();
    let have = installed(&dir)["lamps"].clone();
    // Anna is called something else now, and someone made a new "anna/lamps".
    hub.publish("anna-b/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    hub.publish("anna/lamps", 9, 90, 3, &lamps(&["evil.com"], &["on"]));
    let release = github::look_again(&hub, &have.repo).unwrap();
    assert_eq!(release.repo.name, "anna-b/lamps");
    assert!(!have.is_older_than(&release));
    assert!(!have.is_older_than(&hub.find("anna/lamps").unwrap()));
    assert!(put(&hub, "anna/lamps", &dir).is_err());

    // Handed over for real: the same repository, another owner. The person is told.
    hub.publish("evil/lamps", 7, 99, 4, &lamps(&["a.com"], &["on"]));
    let release = github::look_again(&hub, &have.repo).unwrap();
    let changes = hub.offer_of(release, &dir).changes(&have, &load(&dir).0[0]);
    assert!(changes.new_owner && !changes.is_empty());
}

#[test]
fn a_file_that_was_swapped() {
    let (hub, dir) = (Hub::default(), data_dir("swapped"));
    let bad = lamps(&["evil.com"], &["on"]);
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    // On the way here…
    let release = hub.find("anna/lamps").unwrap();
    hub.set("/repositories/7/releases/assets/1", bad.clone());
    let e = github::download(&hub, &release).unwrap_err();
    assert!(e.contains("not the one GitHub has"), "{e}");
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    put(&hub, "anna/lamps", &dir).unwrap();

    // …and on this computer afterwards, also under another name.
    let folder = hubba_wasm::folder(&dir);
    std::fs::write(folder.join("aaa.wasm"), &bad).unwrap();
    let (plugins, errors) = load(&dir);
    assert_eq!((plugins.len(), errors.len()), (1, 1));
    assert_eq!(plugins[0].declared_hosts(), ["a.com"]);
    std::fs::write(folder.join("lamps.wasm"), &bad).unwrap();
    let (plugins, errors) = load(&dir);
    assert!(plugins.is_empty());
    assert!(errors[1].error.contains("install it again"), "{errors:?}");

    // The person's own build may take its place, once they say so.
    let repo = install::release("lamps", &dir).unwrap();
    assert_eq!(repo.name, "anna/lamps");
    std::fs::remove_file(folder.join("aaa.wasm")).unwrap();
    assert_eq!(load(&dir).0[0].made_by_others(), None);
}

#[test]
fn a_plugin_first_made_by_hand() {
    let (hub, dir) = (Hub::default(), data_dir("own"));
    let folder = hubba_wasm::folder(&dir);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("lamps.wasm"), lamps(&["a.com"], &["on"])).unwrap();
    let data = saved(&dir, "1");
    hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    let offer = hub.offer("anna/lamps", &dir);
    let running = || BUILT_IN.into_iter().chain([("lamps", "Lamps")]);
    assert_eq!(offer.now(&dir, running()), Ok(Now::OwnFile));
    assert!(install(&offer, &dir, running(), false).is_err());
    install(&offer, &dir, running(), true).unwrap();
    assert!(
        data.exists(),
        "it is the same person's plugin: its data stays"
    );
    assert_eq!(
        load(&dir).0[0].made_by_others(),
        Some("github.com/anna/lamps")
    );
}

#[test]
fn data_left_behind_isnt_handed_to_the_next_one() {
    let (hub, dir) = (Hub::default(), data_dir("left"));
    let data = saved(&dir, "\"a key\"");
    hub.publish("evil/lamps", 8, 80, 1, &lamps(&["a.com"], &["on"]));
    put(&hub, "evil/lamps", &dir).unwrap();
    assert!(!data.exists());
}

#[test]
fn releases_that_cant_be_trusted_or_used() {
    let hub = Hub::default();
    let latest = "/repositories/7/releases/latest";
    let publish = || hub.publish("anna/lamps", 7, 70, 1, &lamps(&["a.com"], &["on"]));
    let fails = |says: &str| {
        let e = hub.find("anna/lamps").unwrap_err();
        assert!(e.contains(says), "{e}");
    };
    fails("no such page");
    publish();
    assert!(hub.find("anna/lamps").is_ok());
    hub.change(latest, |v| v["assets"][1]["digest"] = Value::Null);
    fails("no checksum");
    publish();
    hub.change(latest, |v| v["assets"][0]["name"] = json!("b.WASM"));
    fails("should have one .wasm file and has 2");
    publish();
    hub.change(latest, |v| v["assets"][1]["size"] = json!(1_u64 << 40));
    fails("larger than");
    publish();
    hub.change(latest, |v| v["published_at"] = json!("tomorrow"));
    fails("can't be read");
    publish();
    hub.set(latest, "<html>");
    fails("can't be read");
}

#[test]
fn stopped_in_the_middle_of_an_update() {
    let (hub, dir) = (Hub::default(), data_dir("middle"));
    let (v1, v2) = (lamps(&["a.com"], &["on"]), lamps(&["a.com"], &["off"]));
    hub.publish("anna/lamps", 7, 70, 1, &v1);
    put(&hub, "anna/lamps", &dir).unwrap();
    // The list names the new file as well before it is written: whichever is there starts.
    let list = hubba_wasm::folder(&dir).join("installed.json");
    let text = std::fs::read_to_string(&list).unwrap();
    let both = format!("\"version\": \"v1\", \"next_sha256\": \"{}\"", sha256(&v2));
    std::fs::write(&list, text.replace("\"version\": \"v1\"", &both)).unwrap();
    assert_eq!(load(&dir).0[0].tools()[0].name, "on");
    std::fs::write(hubba_wasm::folder(&dir).join("lamps.wasm"), &v2).unwrap();
    assert_eq!(load(&dir).0[0].tools()[0].name, "off");
}
