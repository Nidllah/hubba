//! What each plugin file may reach outside its sandbox, as the user decided.
//!
//! A plugin names the hosts it wants to reach in `info` (`net`). It can only ever reach
//! those, and only once the user allowed each one. The decisions live in
//! `<data>/my-plugins/permissions.json`, outside every plugin's own folder, so a plugin
//! can't change them.

use std::collections::BTreeMap;
use std::path::Path;

use hubba_core::JsonStore;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PluginDecisions {
    pub allowed_hosts: Vec<String>,
    pub refused_hosts: Vec<String>,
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

    /// May plugin `id` reach `host`?
    pub fn net(&mut self, id: &str, host: &str) -> Verdict {
        self.store.reload_if_changed();
        let Some(d) = self.store.get().plugins.get(id) else {
            return Verdict::Ask;
        };
        if d.refused_hosts.iter().any(|h| h == host) {
            Verdict::Refused
        } else if d.allowed_hosts.iter().any(|h| h == host) {
            Verdict::Allowed
        } else {
            Verdict::Ask
        }
    }

    /// Remember the user's answer for `host` (replaces an earlier one).
    pub fn decide_net(&mut self, id: &str, host: &str, allow: bool) {
        self.store.update(|s| {
            let d = s.plugins.entry(id.to_owned()).or_default();
            d.allowed_hosts.retain(|h| h != host);
            d.refused_hosts.retain(|h| h != host);
            if allow {
                d.allowed_hosts.push(host.to_owned());
            } else {
                d.refused_hosts.push(host.to_owned());
            }
        });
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

    #[test]
    fn decisions_are_per_plugin_and_per_host() {
        let dir = std::env::temp_dir().join(format!("hubba-perm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = Permissions::open(&dir);
        assert_eq!(p.net("ha", "homeassistant.local"), Verdict::Ask);
        p.decide_net("ha", "homeassistant.local", true);
        p.decide_net("ha", "evil.com", false);
        assert_eq!(p.net("ha", "homeassistant.local"), Verdict::Allowed);
        assert_eq!(p.net("ha", "evil.com"), Verdict::Refused);
        assert_eq!(p.net("other", "homeassistant.local"), Verdict::Ask);
        // Another process (the window) sees it too.
        let mut again = Permissions::open(&dir);
        assert_eq!(again.net("ha", "homeassistant.local"), Verdict::Allowed);
        p.decide_net("ha", "homeassistant.local", false);
        assert_eq!(p.net("ha", "homeassistant.local"), Verdict::Refused);
        assert_eq!(p.of("ha").allowed_hosts, Vec::<String>::new());
    }
}
