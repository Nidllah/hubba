//! Shows what's new the first time a newer hubba opens its window. Once for each version,
//! never on a new install. Which version that was for is in `<data>/whats-new.json`, a file of
//! its own: an older `hubba mcp` that still runs would drop it from `settings.json`.

use std::path::Path;

use hubba_core::JsonStore;

use crate::updater::{CurrentNotes, Note};

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default)]
#[serde(default)]
struct Saved {
    /// The newest build whose news are seen, or passed by while the person didn't want them.
    seen: Option<u64>,
}

pub struct News {
    store: JsonStore<Saved>,
    /// The running build, while its news are still to be shown.
    due: Option<u64>,
    /// The build used before. `None`: not known.
    before: Option<u64>,
}

impl News {
    /// Call it before anything is saved in `data_dir`: that is how a new install is told from
    /// an update. `build`: the running one, `None` if it has no releases (a local build).
    pub fn open(data_dir: &Path, build: Option<u64>) -> Self {
        let used_before = ["settings.json", "window.json"]
            .iter()
            .any(|f| data_dir.join(f).exists());
        let store: JsonStore<Saved> = JsonStore::open(data_dir.join("whats-new.json"));
        // From before hubba kept count: every build is newer.
        let seen = store.get().seen.or(used_before.then_some(0));
        let before = seen.filter(|s| *s > 0);
        let mut news = Self {
            store,
            due: build,
            before,
        };
        // An older hubba than last time has nothing new either.
        if seen.is_none_or(|s| build <= Some(s)) {
            news.seen();
        }
        news
    }

    /// What to show now, if anything. Ask on every frame the window is on screen: the notes
    /// are only fetched when there is something to show. `wanted`: the person's setting.
    /// `notes` gets [`News::skipped_from`].
    pub fn fetch(
        &mut self,
        wanted: bool,
        notes: impl FnOnce(Option<u64>) -> CurrentNotes,
    ) -> Option<Vec<Note>> {
        self.due?;
        if !wanted {
            // Turned on again later, it starts with the next version.
            self.seen();
            return None;
        }
        match notes(self.skipped_from()) {
            CurrentNotes::Loading => None,
            CurrentNotes::Here(n) if !n.is_empty() => Some(n),
            CurrentNotes::Here(_) => {
                self.seen();
                None
            }
            CurrentNotes::Failed => {
                // No internet: not in the middle of something later, but at the next start.
                self.due = None;
                None
            }
        }
    }

    /// The build used before, if there were others between it and the running one: then
    /// their news are shown too.
    pub fn skipped_from(&self) -> Option<u64> {
        self.before.filter(|b| self.due > Some(b + 1))
    }

    /// The person closed it: not again for this version.
    pub fn seen(&mut self) {
        let Some(build) = self.due.take() else {
            return;
        };
        self.store.update_if(|s| {
            let newer = s.seen < Some(build);
            if newer {
                s.seen = Some(build);
            }
            (newer, ())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hubba-news-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn here(_: Option<u64>) -> CurrentNotes {
        CurrentNotes::Here(vec![Note::Group("Features".to_owned())])
    }

    fn shows(dir: &Path, build: u64) -> bool {
        News::open(dir, Some(build)).fetch(true, here).is_some()
    }

    #[test]
    fn once_for_each_version_and_not_on_a_new_install() {
        let dir = temp("once");
        assert!(!shows(&dir, 45), "a new install");
        assert!(!shows(&dir, 45));
        assert!(shows(&dir, 46), "an update");
        assert!(shows(&dir, 46), "it was never closed");
        let mut news = News::open(&dir, Some(46));
        assert!(news.fetch(true, here).is_some());
        news.seen();
        assert!(news.fetch(true, here).is_none());
        assert!(!shows(&dir, 46));
        assert!(!shows(&dir, 45), "an older one again");
        assert!(!shows(&dir, 46), "and back");
        assert!(shows(&dir, 47));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skipped_versions_are_told_too() {
        let dir = temp("skipped");
        let from = |build| News::open(&dir, Some(build)).skipped_from();
        assert_eq!(from(45), None, "a new install");
        assert_eq!(from(46), None, "the next one");
        assert_eq!(from(48), Some(45));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_from_before_hubba_kept_count() {
        let dir = temp("before");
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert!(shows(&dir, 45));
        let from = News::open(&dir, Some(45)).skipped_from();
        assert_eq!(from, None, "not every version there has been");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_build_has_no_news() {
        let dir = temp("local");
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert!(News::open(&dir, None).fetch(true, here).is_none());
        assert!(!dir.join("whats-new.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_internet_it_waits_for_the_next_start() {
        let dir = temp("offline");
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        let mut news = News::open(&dir, Some(45));
        assert!(news.fetch(true, |_| CurrentNotes::Loading).is_none());
        assert!(news.fetch(true, |_| CurrentNotes::Failed).is_none());
        assert!(news.fetch(true, here).is_none(), "not in the middle");
        assert!(shows(&dir, 45));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn turned_off_it_skips_versions_without_fetching() {
        let dir = temp("off");
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        let mut news = News::open(&dir, Some(45));
        assert!(news.fetch(false, |_| unreachable!()).is_none());
        assert!(!shows(&dir, 45), "on again: from the next version");
        assert!(shows(&dir, 46));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
