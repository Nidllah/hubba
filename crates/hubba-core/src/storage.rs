//! Local JSON storage.
//!
//! [`JsonStore`] keeps one value of type `T` in memory and mirrors it to a JSON file.
//! Writes are atomic (write to a temp file, then rename), so a crash never leaves a
//! half-written file. If another process (the MCP server, a future sync service…)
//! changes the file, [`JsonStore::reload_if_changed`] picks the change up.
//!
//! All data goes through here, which is also the natural place to hook in syncing
//! between computers later.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{de::DeserializeOwned, Serialize};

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

pub struct JsonStore<T> {
    path: PathBuf,
    data: T,
    stamp: Option<Stamp>,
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
        Self { path, data, stamp }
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
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)?;
        self.stamp = stamp(&self.path);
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
