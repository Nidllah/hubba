//! Saved data: JSON files in the plugin's own data folder.

use serde::{de::DeserializeOwned, Serialize};

use crate::sys;

/// One JSON file in the plugin's data folder, kept in memory as a `T`.
///
/// Works like `hubba_core::JsonStore` in the built-in plugins: [`Self::get`] reads,
/// [`Self::update`] changes and saves (atomically, and hubba keeps old versions in a
/// `.history` folder). hubba's MCP server and window both run the plugin, so call
/// [`Self::reload_if_changed`] in [`crate::Plugin::refresh`] to see the other's changes.
///
/// The two can save at the same moment. They never undo each other's work as long as every
/// change is decided inside [`Self::update`], from the data it hands you:
///
/// ```ignore
/// self.data.update(|d| d.count += 1);            // right
///
/// let count = self.data.get().count + 1;         // wrong: someone else may save
/// self.data.update(|d| d.count = count);         // between these two lines
/// ```
///
/// Tip: put `#[serde(default)]` on `T` so files saved by an older version of the plugin
/// still load after you add a field. A file that can't be read as a `T` (a field changed its
/// type) is never written over: the store starts from `T::default()`, and the first save
/// moves the old file to `<name>.broken-<time>` beside the new one.
pub struct JsonStore<T> {
    name: String,
    data: T,
    generation: i64,
    /// What is in the file isn't a `T`: it must be put aside before anything is saved.
    unreadable: bool,
}

impl<T: Serialize + DeserializeOwned + Default> JsonStore<T> {
    /// Open `name` (e.g. `"settings.json"`: letters, digits, `_`, `-`, ending in `.json`),
    /// or start from `T::default()` if it doesn't exist yet.
    pub fn open(name: &str) -> Self {
        let mut store = Self {
            name: name.to_owned(),
            data: T::default(),
            generation: -1,
            unreadable: false,
        };
        store.load();
        store
    }

    fn load(&mut self) {
        self.generation = sys::store_generation(&self.name);
        self.unreadable = false;
        if let Some(bytes) = sys::store_read(&self.name) {
            match serde_json::from_slice(&bytes) {
                Ok(data) => self.data = data,
                Err(e) => {
                    self.unreadable = true;
                    sys::log(
                        0,
                        &format!("{} doesn't match the plugin's data type: {e}", self.name),
                    );
                }
            }
        }
    }

    /// The current value.
    pub fn get(&self) -> &T {
        &self.data
    }

    /// Change the value and save it. `f` gets the newest data, and nobody else can save
    /// until it is written: decide what to change from what `f` is given, not from
    /// something you read before.
    ///
    /// Keep `f` quick, because hubba's window may be waiting for it. It can't wait for the
    /// network: hubba stops a plugin that does. Get the answer first, then save it.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> R {
        sys::store_hold(&self.name);
        self.reload_if_changed();
        let r = f(&mut self.data);
        self.write();
        sys::store_release(&self.name);
        r
    }

    /// Save the current value, for a file that should exist before anything changed.
    /// ([`Self::update`] saves by itself.)
    pub fn save(&mut self) {
        self.update(|_| ());
    }

    fn write(&mut self) {
        let save = if self.unreadable {
            sys::store_replace
        } else {
            sys::store_write
        };
        match serde_json::to_vec(&self.data) {
            Ok(bytes) if save(&self.name, &bytes) => {
                self.unreadable = false;
                self.generation = sys::store_generation(&self.name);
            }
            Ok(_) => sys::log(0, &format!("could not save {}", self.name)),
            Err(e) => sys::log(0, &format!("could not save {}: {e}", self.name)),
        }
    }

    /// Read the file again if it changed since we last read or wrote it (e.g. hubba's MCP
    /// server changed it). Returns `true` if new data was loaded.
    pub fn reload_if_changed(&mut self) -> bool {
        if sys::store_generation(&self.name) == self.generation {
            return false;
        }
        self.load();
        true
    }

    /// Changes whenever the data changes: handy for [`crate::Plugin::search_revision`].
    pub fn generation(&self) -> u64 {
        self.generation.cast_unsigned()
    }
}

#[cfg(test)]
mod tests {
    use super::JsonStore;

    #[derive(serde::Serialize, serde::Deserialize, Default)]
    #[serde(default)]
    struct Data {
        count: u32,
    }

    #[test]
    fn saves_and_reloads() {
        let mut a: JsonStore<Data> = JsonStore::open("a.json");
        assert_eq!(a.get().count, 0);
        a.update(|d| d.count = 3);
        let mut b: JsonStore<Data> = JsonStore::open("a.json");
        assert_eq!(b.get().count, 3);
        assert!(!b.reload_if_changed());
        a.update(|d| d.count = 4);
        assert!(b.reload_if_changed());
        assert_eq!(b.get().count, 4);
    }

    #[test]
    fn what_cant_be_read_is_put_aside_and_not_written_over() {
        let mut old: JsonStore<Vec<String>> = JsonStore::open("b.json");
        old.update(|d| d.push("seven".into()));
        let mut new: JsonStore<Data> = JsonStore::open("b.json");
        assert_eq!(new.get().count, 0);
        assert_eq!(JsonStore::<Vec<String>>::open("b.json").get(), &["seven"]);
        new.update(|d| d.count = 1);
        new.update(|d| d.count += 1);
        assert_eq!(JsonStore::<Data>::open("b.json").get().count, 2);
        assert_eq!(
            JsonStore::<Vec<String>>::open("b.json.broken").get(),
            &["seven"]
        );
        // The old version, still running somewhere, does the same.
        old.update(|d| d.push("eight".into()));
        assert_eq!(JsonStore::<Data>::open("b.json.broken").get().count, 2);
    }
}
