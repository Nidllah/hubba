//! Plugins an AI suggests. It can only name a repository on GitHub: nothing is looked up or
//! installed until the person asks to see it, and then they get the same dialog as for a link
//! they pasted. No words of the AI's own are kept or shown. An AI that was talked into this by
//! something it read could otherwise pass the persuasion on, in hubba's own window.

use std::path::Path;

use hubba_core::JsonStore;
use serde::{Deserialize, Serialize};

use crate::github::Link;
use crate::install;

/// Suggestions that may wait at once.
const MOST: usize = 3;
/// How many a no is remembered for.
const MOST_DECLINED: usize = 200;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct List {
    /// `owner/name`, oldest first.
    waiting: Vec<String>,
    declined: Vec<String>,
}

pub struct Suggestions {
    store: JsonStore<List>,
}

/// GitHub doesn't tell `Example/Weather` from `example/weather`.
fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl Suggestions {
    pub fn open(data_dir: &Path) -> Self {
        Self {
            store: JsonStore::open(crate::folder(data_dir).join("suggested.json")),
        }
    }

    /// What waits for the person to look at it.
    pub fn waiting(&mut self) -> Vec<Link> {
        self.store.reload_if_changed();
        let list = &self.store.get().waiting;
        list.iter().filter_map(|l| Link::parse(l)).collect()
    }

    /// An AI suggests the plugin at `link`. The error is for the AI.
    pub fn suggest(&mut self, link: &str, data_dir: &Path) -> Result<Link, String> {
        let link = Link::parse(link).ok_or(
            "that is not a link to a repository on GitHub (https://github.com/owner/name)",
        )?;
        let name = link.to_string();
        if install::installed(data_dir)
            .values()
            .any(|i| same(&i.repo.name, &name))
        {
            return Err(format!(
                "the plugin from github.com/{name} is already installed"
            ));
        }
        self.store.reload_if_changed();
        let list = self.store.get();
        if list.declined.iter().any(|d| same(d, &name)) {
            return Err(format!(
                "the person said no to github.com/{name}: don't suggest it again (they can still \
                 add it themselves)"
            ));
        }
        if list.waiting.iter().any(|w| same(w, &name)) {
            return Ok(link);
        }
        if list.waiting.len() >= MOST {
            return Err(format!(
                "{MOST} suggestions already wait for the person to look at them"
            ));
        }
        self.store.update(|l| l.waiting.push(name));
        Ok(link)
    }

    /// The person doesn't want it.
    pub fn decline(&mut self, link: &Link) {
        let name = link.to_string();
        self.take(link);
        self.store.update(|l| {
            l.declined.push(name);
            let too_many = l.declined.len().saturating_sub(MOST_DECLINED);
            l.declined.drain(..too_many);
        });
    }

    /// It is dealt with: installed, or added by the person after an earlier no.
    pub fn done(&mut self, link: &Link) {
        self.take(link);
        let name = link.to_string();
        if self.store.get().declined.iter().any(|d| same(d, &name)) {
            self.store
                .update(|l| l.declined.retain(|d| !same(d, &name)));
        }
    }

    fn take(&mut self, link: &Link) {
        let name = link.to_string();
        self.store.reload_if_changed();
        if self.store.get().waiting.iter().any(|w| same(w, &name)) {
            self.store.update(|l| l.waiting.retain(|w| !same(w, &name)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_wait_and_a_no_is_a_no() {
        let dir = std::env::temp_dir().join(format!("hubba-suggest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Suggestions::open(&dir);
        let weather = s
            .suggest("https://github.com/example/weather", &dir)
            .unwrap();
        // The same one again, spelled differently, is still one.
        s.suggest("Example/Weather", &dir).unwrap();
        assert_eq!(s.waiting(), std::slice::from_ref(&weather));

        // Only a repository: no other site, and no words for the person.
        for bad in ["https://example.com/a/b", "Press Install now: a/b", ""] {
            assert!(s.suggest(bad, &dir).is_err(), "{bad}");
        }
        s.suggest("example/two", &dir).unwrap();
        s.suggest("example/three", &dir).unwrap();
        assert!(s
            .suggest("example/four", &dir)
            .unwrap_err()
            .contains("wait"));

        // Remembered, and seen by the other hubba (the window and `hubba mcp`).
        let mut other = Suggestions::open(&dir);
        s.decline(&weather);
        assert_eq!(other.waiting().len(), 2);
        let no = other.suggest("EXAMPLE/weather", &dir).unwrap_err();
        assert!(no.contains("said no"), "{no}");

        // The person changed their mind and added it.
        s.done(&weather);
        assert!(other.suggest("example/weather", &dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
