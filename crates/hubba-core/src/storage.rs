//! Local JSON storage.
//!
//! [`JsonStore`] keeps one value of type `T` in memory and mirrors it to a JSON file.
//! Writes are atomic (write to a temp file, then rename), so a crash never leaves a
//! half-written file. If another process (the MCP server, a future sync service…)
//! changes the file, [`JsonStore::reload_if_changed`] picks the change up.
//!
//! All data goes through here, which is also the natural place to hook in syncing
//! between computers later.
//!
//! **History.** Before a file is overwritten, the old version is put aside in
//! `<folder>/.history/<file name>/` (see [`history`]). So even a bad edit, a bug or a sync
//! mistake can be undone by hand. Turn it off with [`JsonStore::without_history`] for
//! files that only hold machine state.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::SystemTime;

use serde::{de::DeserializeOwned, Serialize};

use crate::history;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok()?,
        len: meta.len(),
    })
}

/// The background thread that makes the history folder small, if one was started.
/// Waited for when the store goes away, so a short `hubba mcp` finishes the job too.
#[derive(Default)]
struct Tidying(Option<JoinHandle<()>>);

impl Tidying {
    fn wait(&mut self) {
        if let Some(thread) = self.0.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Tidying {
    fn drop(&mut self) {
        self.wait();
    }
}

pub struct JsonStore<T> {
    path: PathBuf,
    data: T,
    stamp: Option<Stamp>,
    history: bool,
    /// Unix time of the newest history copy, once known.
    last_history: Option<i64>,
    tidying: Tidying,
    generation: u64,
}

impl<T: Serialize + DeserializeOwned + Default> JsonStore<T> {
    /// Load `path`, or start from `T::default()` if it doesn't exist yet.
    ///
    /// If the file exists but can't be read as `T`, it is renamed to
    /// `<name>.broken-<unix time>` (never deleted) and the store starts empty.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let (data, stamp) = match Self::read(&path) {
            Ok(Some(v)) => v,
            Ok(None) => (T::default(), None),
            Err(err) => {
                let backup = path.with_extension(format!("broken-{}", crate::time::now_unix()));
                eprintln!(
                    "hubba: could not read {} ({err}); moved it to {}",
                    path.display(),
                    backup.display()
                );
                let _ = fs::rename(&path, &backup);
                (T::default(), None)
            }
        };
        Self {
            path,
            data,
            stamp,
            history: true,
            last_history: None,
            tidying: Tidying::default(),
            generation: 0,
        }
    }

    /// Don't keep old versions of this file (for caches, status files, secrets).
    pub fn without_history(mut self) -> Self {
        self.history = false;
        self
    }

    /// Where old versions of this file are kept.
    pub fn history_dir(&self) -> PathBuf {
        let name = self
            .path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        self.path
            .parent()
            .unwrap_or(Path::new("."))
            .join(".history")
            .join(name)
    }

    /// The old versions of this file, oldest first.
    pub fn versions(&mut self) -> Vec<history::Copy> {
        // Not in the middle of compressing them.
        self.tidying.wait();
        history::copies(&self.history_dir())
    }

    /// Put the file aside as it is now, even if the last copy is recent. For just before
    /// a big change someone may want to take back later.
    pub fn keep_version(&mut self) -> io::Result<()> {
        if self.history && self.path.exists() {
            self.add_version(crate::time::now_unix())?;
        }
        Ok(())
    }

    /// Copy the file as it is on disk now into the history folder, if it's time.
    fn keep_history(&mut self) -> io::Result<()> {
        if !self.history || !self.path.exists() {
            return Ok(());
        }
        let now = crate::time::now_unix();
        if !history::is_due(self.last_history, now) {
            return Ok(());
        }
        // Another process may have taken one since.
        self.last_history = self.versions().last().map(|c| c.time);
        if !history::is_due(self.last_history, now) {
            return Ok(());
        }
        self.add_version(now)
    }

    fn add_version(&mut self, now: i64) -> io::Result<()> {
        let dir = self.history_dir();
        history::add(&dir, &self.path, now)?;
        self.last_history = Some(now);
        // Compressing takes a while for a big board: not on the thread that draws.
        self.tidying.wait();
        self.tidying.0 = std::thread::Builder::new()
            .name("hubba-history".into())
            .spawn(move || history::tidy(&dir, now))
            .ok();
        Ok(())
    }

    fn read(path: &Path) -> io::Result<Option<(T, Option<Stamp>)>> {
        let before = stamp(path);
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let data = serde_json::from_str(&text).map_err(io::Error::other)?;
        Ok(Some((data, before)))
    }

    /// The current value.
    pub fn get(&self) -> &T {
        &self.data
    }

    /// Goes up every time the value is saved or reloaded, so callers can skip work when
    /// nothing changed.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The file this store writes to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Change the value and save it. Picks up outside changes first, so two processes
    /// editing the same file rarely overwrite each other.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> R {
        self.reload_if_changed();
        let r = f(&mut self.data);
        if let Err(err) = self.save() {
            // The value changed even though the file didn't: callers that skip work on
            // an unchanged generation (search index, sync) must still see it.
            self.generation += 1;
            eprintln!("hubba: could not save {}: {err}", self.path.display());
        }
        r
    }

    /// Reload from disk if the file changed since we last read or wrote it.
    /// Returns `true` if new data was loaded.
    pub fn reload_if_changed(&mut self) -> bool {
        let now = stamp(&self.path);
        if now.is_none() || now == self.stamp {
            return false;
        }
        match Self::read(&self.path) {
            Ok(Some((data, st))) => {
                self.data = data;
                self.stamp = st;
                self.generation += 1;
                true
            }
            // Half-written by someone else or broken: keep what we have, try again later.
            _ => false,
        }
    }

    /// Write the current value to disk (atomically).
    pub fn save(&mut self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(&self.data).map_err(io::Error::other)?;
        if let Err(err) = self.keep_history() {
            // Never let history get in the way of saving.
            eprintln!(
                "hubba: could not keep history of {}: {err}",
                self.path.display()
            );
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)?;
        self.stamp = stamp(&self.path);
        self.generation += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
    struct Data {
        n: u32,
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hubba-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saves_and_reloads() {
        let dir = temp_dir("store");
        let path = dir.join("a").join("data.json");
        let mut a: JsonStore<Data> = JsonStore::open(&path);
        assert_eq!(a.get().n, 0);
        a.update(|d| d.n = 5);

        let mut b: JsonStore<Data> = JsonStore::open(&path);
        assert_eq!(b.get().n, 5);

        // Another "process" writes; `a` notices.
        std::thread::sleep(std::time::Duration::from_millis(20));
        b.update(|d| d.n = 1234);
        assert!(a.reload_if_changed());
        assert_eq!(a.get().n, 1234);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_versions_are_kept() {
        let dir = temp_dir("history");
        let path = dir.join("data.json");
        let mut a: JsonStore<Data> = JsonStore::open(&path);
        a.update(|d| d.n = 1); // nothing to keep yet: the file didn't exist
        assert!(!a.history_dir().exists());
        a.update(|d| d.n = 2); // version 1 is kept
        a.update(|d| d.n = 3); // too soon after the last copy: not kept
        let dir_a = a.history_dir();
        drop(a); // waits for the compressing
        let kept = history::copies(&dir_a);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].path.extension().unwrap(), "gz");
        let old: Data = serde_json::from_slice(&kept[0].read().unwrap()).unwrap();
        assert_eq!(old.n, 1);

        let mut b: JsonStore<Data> = JsonStore::open(dir.join("state.json")).without_history();
        b.update(|d| d.n = 1);
        b.update(|d| d.n = 2);
        assert!(!b.history_dir().exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_can_be_kept_right_before_a_big_change() {
        let dir = temp_dir("keep-version");
        let mut a: JsonStore<Data> = JsonStore::open(dir.join("data.json"));
        a.keep_version().unwrap(); // no file yet: nothing to keep
        a.update(|d| d.n = 1);
        history::add(&a.history_dir(), a.path(), crate::time::now_unix() - 60).unwrap();
        a.update(|d| d.n = 2); // a copy was taken a minute ago: none now
        assert_eq!(a.versions().len(), 1);
        a.keep_version().unwrap();
        let last = a.versions().pop().unwrap();
        assert_eq!(a.versions().len(), 2);
        let last: Data = serde_json::from_slice(&last.read().unwrap()).unwrap();
        assert_eq!(last.n, 2);
        // In the same second: both are kept.
        a.update(|d| d.n = 3);
        a.keep_version().unwrap();
        assert_eq!(a.versions().len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_file_is_kept_aside() {
        let dir = temp_dir("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.json");
        fs::write(&path, "{ not json").unwrap();
        let s: JsonStore<Data> = JsonStore::open(&path);
        assert_eq!(s.get(), &Data::default());
        let backups = fs::read_dir(&dir).unwrap().count();
        assert_eq!(backups, 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
