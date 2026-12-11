//! Wakes the window when a data file changes on disk (T-56).
//!
//! The window only redraws when something happens. Agents (`hubba mcp` runs in its own
//! process) and other tools change hubba's JSON files behind its back, so a small thread
//! looks at the files' sizes and change times once a second and asks for a redraw when
//! they differ. Redrawing runs every plugin's `refresh`, which reloads what changed.
//! Only `*.json` files (and plugin files, `my-plugins/*.wasm`, so a new or rebuilt plugin
//! shows up at once) are looked at, and `.history` folders are skipped, so this stays a
//! handful of `stat` calls.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui;

const EVERY: Duration = Duration::from_secs(1);
/// Data lives in `<data dir>/<plugin>/*.json`; one more level for safety.
const MAX_DEPTH: usize = 3;

pub fn start(data_dir: PathBuf, ctx: egui::Context) {
    let _ = std::thread::Builder::new()
        .name("hubba-watch".into())
        .spawn(move || {
            let mut last = fingerprint(&data_dir);
            loop {
                std::thread::sleep(EVERY);
                let now = fingerprint(&data_dir);
                if now != last {
                    last = now;
                    ctx.request_repaint();
                }
            }
        });
}

/// A hash of every data file's path, size and change time.
pub fn fingerprint(dir: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    walk(dir, 0, &mut h);
    h.finish()
}

fn walk(dir: &Path, depth: usize, h: &mut DefaultHasher) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let name = e.file_name();
        let Ok(ty) = e.file_type() else { continue };
        if ty.is_dir() {
            if depth < MAX_DEPTH && !name.to_string_lossy().starts_with('.') {
                walk(&e.path(), depth + 1, h);
            }
        } else if [".json", ".wasm"]
            .iter()
            .any(|ext| name.to_string_lossy().ends_with(ext))
        {
            if let Ok(meta) = e.metadata() {
                name.hash(h);
                meta.len().hash(h);
                meta.modified().ok().hash(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_json_changes_but_not_history_or_pictures() {
        let d = std::env::temp_dir().join(format!("hubba-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tasks/.history")).unwrap();
        std::fs::write(d.join("tasks/tasks.json"), "{}").unwrap();
        let a = fingerprint(&d);
        assert_eq!(a, fingerprint(&d), "stable when nothing changed");

        std::fs::write(d.join("tasks/.history/old.json"), "{}").unwrap();
        std::fs::write(d.join("tasks/picture.png"), "png").unwrap();
        assert_eq!(a, fingerprint(&d), "history and pictures are ignored");

        std::fs::write(d.join("tasks/tasks.json"), "{\"x\":1}").unwrap();
        assert_ne!(a, fingerprint(&d), "an edit is noticed");
        let _ = std::fs::remove_dir_all(&d);
    }
}
