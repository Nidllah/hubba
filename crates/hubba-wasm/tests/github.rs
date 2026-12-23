//! Installing, updating and removing plugins from GitHub, with a GitHub that is a list of
//! answers, and what someone could try along the way.

mod common;

use std::path::{Path, PathBuf};

use common::{lamps, Hub};
use hubba_core::serde_json::{json, Value};
use hubba_core::{Plugin, PluginContext};
use hubba_wasm::github::{self, sha256};
use hubba_wasm::install::{self, install, installed, remove, Now};
use hubba_wasm::{load_all, LoadError, WasmPlugin};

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
