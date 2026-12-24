//! What each plugin file may reach outside its sandbox, as the user decided.
//!
//! A plugin names the hosts it wants to reach in `info` (`net`). It can only ever reach
//! those, and only once the user allowed each one. Reaching a host without encryption
//! (`http://`) is a decision of its own, written "http://<host>" (T-153). The decisions live in
//! `<data>/my-plugins/permissions.json`, outside every plugin's own folder, so a plugin
//! can't change them.

use std::collections::BTreeMap;
use std::path::Path;

use hubba_core::JsonStore;
use serde::{Deserialize, Serialize};

use crate::http::Target;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PluginDecisions {
    pub allowed_hosts: Vec<String>,
    pub refused_hosts: Vec<String>,
    /// Hosts it tried to reach over plain `http://`: the question says so.
    pub wants_http: Vec<String>,
    /// Web pages it may show, by address (`https://example.com:443`).
    pub web: BTreeMap<String, WebDecision>,
    /// The user lets their AI use it. Only asked about plugins from others: a file of the
    /// user's own is open to it.
    pub ai: bool,
}

/// The user's answer about showing web pages from one address.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct WebDecision {
    pub allowed: bool,
    /// The other hosts that were part of the question.
    pub also: Vec<String>,
}

/// The entry for reaching `host` without encryption.
pub fn plain(host: &str) -> String {
    format!("http://{host}")
}

impl PluginDecisions {
    fn verdict(&self, entry: &str) -> Verdict {
        let has = |list: &[String]| list.iter().any(|h| h == entry);
        if has(&self.refused_hosts) {
            Verdict::Refused
        } else if has(&self.allowed_hosts) {
            Verdict::Allowed
        } else {
            Verdict::Ask
        }
    }

    /// May the plugin reach this?
    pub fn reach(&self, target: &Target) -> Verdict {
        match self.verdict(&target.host) {
            Verdict::Allowed if target.plain => self.verdict(&plain(&target.host)),
            v => v,
        }
    }

    /// May the plugin show web pages from `origin`, which load things from `also` too? A
    /// yes only counts for the hosts that were in the question.
    pub fn web(&self, origin: &str, also: &[String]) -> Verdict {
        match self.web.get(origin) {
            Some(d) if !d.allowed => Verdict::Refused,
            Some(d) if also.iter().all(|h| d.also.contains(h)) => Verdict::Allowed,
            _ => Verdict::Ask,
        }
    }

    /// What to ask the user about a declared `host`, if anything: the host, or
    /// "http://<host>" when the plugin wants it unencrypted.
    pub fn question(&self, host: &str) -> Option<String> {
        let http = plain(host);
        let wants_http = self.wants_http.iter().any(|h| h == host);
        match self.verdict(host) {
            Verdict::Ask if wants_http => Some(http),
            Verdict::Ask => Some(host.to_owned()),
            Verdict::Allowed if wants_http && self.verdict(&http) == Verdict::Ask => Some(http),
            _ => None,
        }
    }

    fn set(&mut self, entry: &str, allow: bool) {
        self.allowed_hosts.retain(|h| h != entry);
        self.refused_hosts.retain(|h| h != entry);
        if allow {
            self.allowed_hosts.push(entry.to_owned());
        } else {
            self.refused_hosts.push(entry.to_owned());
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Decisions {
    plugins: BTreeMap<String, PluginDecisions>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Refused,
    /// Not decided yet: the user has to be asked.
    Ask,
}

pub struct Permissions {
    store: JsonStore<Decisions>,
}

impl Permissions {
    pub fn open(data_dir: &Path) -> Self {
        Self {
            store: JsonStore::open(crate::folder(data_dir).join("permissions.json")),
        }
    }

    /// May plugin `id` reach this? Remembers that it wants `http://`, so the window can
    /// ask about it even when the try was made by an agent's tool call.
    pub fn check(&mut self, id: &str, target: &Target) -> Verdict {
        self.store.reload_if_changed();
        let d = self.store.get().plugins.get(id);
        let verdict = d.map_or(Verdict::Ask, |d| d.reach(target));
        if target.plain && d.is_none_or(|d| !d.wants_http.contains(&target.host)) {
            self.store.update(|s| {
                let d = s.plugins.entry(id.to_owned()).or_default();
                d.wants_http.push(target.host.clone());
            });
        }
        verdict
    }

    /// Remember the user's answer for `entry` (replaces an earlier one): a host, or
    /// "http://<host>". Yes to that includes the host itself; no to it is a no to the
    /// host too, unless that was already allowed.
    pub fn decide(&mut self, id: &str, entry: &str, allow: bool) {
        self.store.update(|s| {
            let d = s.plugins.entry(id.to_owned()).or_default();
            if let Some(host) = entry.strip_prefix("http://") {
                if allow || d.verdict(host) == Verdict::Ask {
                    d.set(host, allow);
                }
            }
            d.set(entry, allow);
        });
    }

    /// Remember the user's answer about web pages from `origin` that load from `also`.
    pub fn decide_web(&mut self, id: &str, origin: &str, also: &[String], allowed: bool) {
        self.store.update(|s| {
            let d = s.plugins.entry(id.to_owned()).or_default();
            let also = also.to_vec();
            d.web
                .insert(origin.to_owned(), WebDecision { allowed, also });
        });
    }

    /// Did the user let their AI use plugin `id`?
    pub fn ai_may_use(&mut self, id: &str) -> bool {
        self.store.reload_if_changed();
        self.store.get().plugins.get(id).is_some_and(|d| d.ai)
    }

    pub fn let_ai_use(&mut self, id: &str, yes: bool) {
        if self.ai_may_use(id) != yes {
            self.store
                .update(|s| s.plugins.entry(id.to_owned()).or_default().ai = yes);
        }
    }

    /// The plugin is gone: whoever gets its id next is asked about from the start.
    pub fn forget(&mut self, id: &str) {
        self.store.reload_if_changed();
        if self.store.get().plugins.contains_key(id) {
            self.store.update(|s| s.plugins.remove(id));
        }
    }

    /// Everything decided for `id`.
    pub fn of(&mut self, id: &str) -> PluginDecisions {
        self.store.reload_if_changed();
        self.store
            .get()
            .plugins
            .get(id)
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Permissions, Verdict};
    use crate::http::Target;

    fn open(name: &str) -> (std::path::PathBuf, Permissions) {
        let dir = std::env::temp_dir().join(format!("hubba-perm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Permissions::open(&dir);
        (dir, p)
    }

    #[test]
    fn decisions_are_per_plugin_and_per_host() {
        let (dir, mut p) = open("hosts");
        let ha = Target::of("https://homeassistant.local").unwrap();
        let evil = Target::of("https://evil.com").unwrap();
        assert_eq!(p.check("ha", &ha), Verdict::Ask);
        p.decide("ha", &ha.host, true);
        p.decide("ha", &evil.host, false);
        assert_eq!(p.check("ha", &ha), Verdict::Allowed);
        assert_eq!(p.check("ha", &evil), Verdict::Refused);
        assert_eq!(p.check("other", &ha), Verdict::Ask);
        // Another process (the window) sees it too.
        let mut again = Permissions::open(&dir);
        assert_eq!(again.check("ha", &ha), Verdict::Allowed);
        p.decide("ha", &ha.host, false);
        assert_eq!(p.check("ha", &ha), Verdict::Refused);
        assert_eq!(p.of("ha").allowed_hosts, Vec::<String>::new());
    }

    #[test]
    fn unencrypted_is_a_question_of_its_own() {
        let (_, mut p) = open("http");
        let http = Target::of("http://ha.local:8123").unwrap();
        let https = Target::of("https://ha.local").unwrap();
        let ask = |p: &mut Permissions| p.of("ha").question("ha.local");
        assert_eq!(ask(&mut p).as_deref(), Some("ha.local"));

        // Allowed before (also by an older hubba): encrypted only. Trying http asks.
        p.decide("ha", "ha.local", true);
        assert_eq!(ask(&mut p), None);
        assert_eq!(p.check("ha", &http), Verdict::Ask);
        assert_eq!(ask(&mut p).as_deref(), Some("http://ha.local"));
        p.decide("ha", "http://ha.local", false);
        assert_eq!(p.check("ha", &http), Verdict::Refused);
        assert_eq!(p.check("ha", &https), Verdict::Allowed, "still fine");
        assert_eq!(ask(&mut p), None);
        p.decide("ha", "http://ha.local", true);
        assert_eq!(p.check("ha", &http), Verdict::Allowed);
        // Switching the host off covers both.
        p.decide("ha", "ha.local", false);
        assert_eq!(p.check("ha", &http), Verdict::Refused);

        // Wanting http from the start is one question, and one answer covers both.
        assert_eq!(p.check("b", &http), Verdict::Ask);
        assert_eq!(
            p.of("b").question("ha.local").as_deref(),
            Some("http://ha.local")
        );
        p.decide("b", "http://ha.local", true);
        assert_eq!(p.check("b", &https), Verdict::Allowed);
        assert_eq!(p.check("c", &http), Verdict::Ask);
        p.decide("c", "http://ha.local", false);
        assert_eq!(p.check("c", &https), Verdict::Refused);
    }

    #[test]
    fn a_yes_to_a_web_page_is_for_what_was_asked() {
        let (dir, mut p) = open("web");
        let at = "https://a.b:443";
        let (one, two) = (["c.d".to_owned()], ["c.d".to_owned(), "e.f".to_owned()]);
        assert_eq!(p.of("x").web(at, &[]), Verdict::Ask);
        p.decide_web("x", at, &one, true);
        let mut again = Permissions::open(&dir);
        assert_eq!(again.of("x").web(at, &one), Verdict::Allowed);
        assert_eq!(
            again.of("x").web(at, &[]),
            Verdict::Allowed,
            "it wants less"
        );
        assert_eq!(again.of("x").web(at, &two), Verdict::Ask, "it wants more");
        for other in ["http://a.b:80", "https://a.b:8443", "https://c.d:443"] {
            assert_eq!(p.of("x").web(other, &[]), Verdict::Ask);
        }
        assert_eq!(p.of("y").web(at, &one), Verdict::Ask);
        p.decide_web("x", at, &one, false);
        assert_eq!(p.of("x").web(at, &two), Verdict::Refused, "no is no");
    }
}
