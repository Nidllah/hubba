//! Browsing this computer's shared folders from a paired device. Read-only: another
//! device can list folders and ask for a file (which then comes over as an ordinary
//! file transfer), nothing else.
//!
//! What is shared: the home folder and every drive ([`shared_roots`]), and only with
//! devices the person allowed one by one (off by default). Paths on the wire are
//! relative and `/`-separated: `""` lists the shared roots themselves ("Home",
//! "Drive C"…), `"Home/Documents/plan.pdf"` is a file in the home folder. This module turns such a path into a real path, and
//! refuses anything that would get out of a shared folder: `..`, absolute paths, drive
//! letters, links that point elsewhere, hidden files and folders, and hubba's own data
//! folder (it holds this computer's private key).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Most entries one listing holds. Keeps a listing well inside one network frame
/// (names are at most 255 bytes).
pub const MAX_ENTRIES: usize = 5000;
/// Longest path we accept from another device.
pub const MAX_PATH: usize = 4096;

/// One file or folder in a listing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// A folder (it can be listed), not a file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dir: bool,
    /// Bytes (0 for folders).
    #[serde(default)]
    pub size: u64,
    /// Last changed, unix seconds (0: unknown).
    #[serde(default)]
    pub modified: i64,
}

/// A shared folder: the name other devices see, and where it is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    pub root: PathBuf,
}

/// What a device that may browse sees: the home folder ("Home") and every drive ("Drive
/// C", "Drive D"… on Windows; "Computer", the whole file system, elsewhere).
pub fn shared_roots() -> Vec<Share> {
    #[cfg(test)]
    if let Some(roots) = TEST_ROOTS.lock().ok().and_then(|r| r.clone()) {
        return shares(&roots);
    }
    // An app sees next to nothing of a phone's files, and hubba shares none of them.
    if cfg!(feature = "phone") {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(home) = directories::UserDirs::new() {
        out.push(Share {
            name: "Home".into(),
            root: home.home_dir().to_path_buf(),
        });
    }
    #[cfg(windows)]
    let drives: Vec<String> = (b'A'..=b'Z')
        .map(|l| format!("{}:\\", char::from(l)))
        .filter(|d| Path::new(d).exists())
        .collect();
    #[cfg(not(windows))]
    let drives = vec!["/".to_owned()];
    out.extend(
        shares(&drives)
            .into_iter()
            .filter(|s| !s.name.eq_ignore_ascii_case("Home")),
    );
    out
}

/// Tests share these folders instead of the real home folder and drives.
#[cfg(test)]
pub static TEST_ROOTS: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Never shown or sent, even inside a shared root: the system's live views of running
/// programs and devices (e.g. `/proc/<pid>/environ` would give out a program's
/// passwords and keys), on top of hubba's own data folder.
pub fn system_blocked() -> Vec<PathBuf> {
    if cfg!(unix) {
        ["/proc", "/sys", "/dev", "/run"]
            .iter()
            .map(PathBuf::from)
            .collect()
    } else {
        Vec::new()
    }
}

/// Folders as shares, each with a name other devices can use: the folder's own name
/// ("Documents"), or e.g. "Documents (2)" when two have the same name. A drive root
/// ("C:\", "/") has no name of its own and is called by what it is.
pub fn shares(folders: &[String]) -> Vec<Share> {
    let mut out: Vec<Share> = Vec::new();
    for f in folders {
        let f = f.trim();
        if f.is_empty() {
            continue;
        }
        let root = PathBuf::from(f);
        if out.iter().any(|s| s.root == root) {
            continue;
        }
        let base = root.file_name().map_or_else(
            || {
                let s = f.trim_end_matches(['/', '\\']);
                if s.is_empty() {
                    "Computer".to_owned()
                } else {
                    format!("Drive {}", s.trim_end_matches(':'))
                }
            },
            |n| n.to_string_lossy().into_owned(),
        );
        let base = clean_entry_name(&base).unwrap_or_else(|| "Folder".into());
        let mut name = base.clone();
        let mut n = 2;
        while out.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
            name = format!("{base} ({n})");
            n += 1;
        }
        out.push(Share { name, root });
    }
    out
}

/// What another device may reach on this computer.
pub struct Access {
    shares: Vec<Share>,
    /// Never shown or sent, wherever they are (hubba's data folder). Real paths.
    blocked: Vec<PathBuf>,
}

/// A path from another device, split into its parts. Each part is one plain name.
fn parts(rel: &str) -> Result<Vec<&str>, String> {
    if rel.len() > MAX_PATH {
        return Err("that path is too long".into());
    }
    let rel = rel.trim_matches('/');
    if rel.is_empty() {
        return Ok(Vec::new());
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() > 64 {
        return Err("that path is too deep".into());
    }
    for p in &parts {
        if !valid_part(p) {
            return Err(format!("\"{p}\" is not a name in a shared folder"));
        }
    }
    Ok(parts)
}

/// A path [`Access::list`] takes ("Home/Videos"), not one typed on a device.
pub fn is_relative(path: &str) -> bool {
    parts(path).is_ok()
}

/// One name in a path: not empty, not `.`/`..`, not hidden, nothing that could mean
/// another folder or drive on this system.
fn valid_part(p: &str) -> bool {
    let bad_char =
        |c: char| c.is_control() || c == '/' || (cfg!(windows) && "\\:<>\"|?*".contains(c));
    !p.is_empty() && !p.starts_with('.') && p.len() <= 255 && !p.chars().any(bad_char)
}

/// A name from another device's listing, made safe to show and to send back: `None`
/// if it can't be a plain name.
pub fn clean_entry_name(name: &str) -> Option<String> {
    let name = name.trim_matches(|c: char| c.is_control());
    (!name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}

/// Hidden here: a dot name everywhere, and on Windows the hidden or system flag
/// (AppData, for one, is hidden).
fn hidden(name: &str, meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        if meta.file_attributes() & (HIDDEN | SYSTEM) != 0 {
            return true;
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    name.starts_with('.')
}

fn unix_secs(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

impl Access {
    /// `shares`: what is shared ([`shared_roots`]). `blocked`: folders never to give
    /// out, even inside a shared one.
    pub fn new(shares: Vec<Share>, blocked: &[PathBuf]) -> Self {
        Self {
            shares,
            blocked: blocked
                .iter()
                .map(|b| fs::canonicalize(b).unwrap_or_else(|_| b.clone()))
                .collect(),
        }
    }

    fn is_blocked(&self, actual: &Path) -> bool {
        self.blocked.iter().any(|b| actual.starts_with(b))
    }

    /// The actual path of `rel` (a file or folder inside a shared folder), or why not.
    /// `rel` must not be empty (that is the list of shared folders, not a path).
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let parts = parts(rel)?;
        let Some((first, rest)) = parts.split_first() else {
            return Err("choose a shared folder first".into());
        };
        let share = self
            .shares
            .iter()
            .find(|s| s.name == *first)
            .ok_or_else(|| format!("there is no shared folder named \"{first}\""))?;
        let root = fs::canonicalize(&share.root)
            .map_err(|_| format!("the shared folder \"{first}\" is not there anymore"))?;
        if self.is_blocked(&root) {
            return Err("that folder is not shared".into());
        }
        let mut path = root.clone();
        for p in rest {
            path.push(p);
            // Every step must exist and be visible (a hidden folder hides what's in it).
            let meta = fs::symlink_metadata(&path).map_err(|_| "not found".to_owned())?;
            if hidden(p, &meta) {
                return Err("not found".into());
            }
        }
        let actual = fs::canonicalize(&path).map_err(|_| "not found".to_owned())?;
        // A link inside the shared folder may point anywhere: only its target counts.
        if !actual.starts_with(&root) || self.is_blocked(&actual) {
            return Err("that is outside the shared folder".into());
        }
        Ok(actual)
    }

    /// What's in a folder: the shared folders for `""`, else the folder at `rel`.
    /// Folders first, then by name. The second value is true when there was more than
    /// [`MAX_ENTRIES`].
    pub fn list(&self, rel: &str) -> Result<(Vec<Entry>, bool), String> {
        if parts(rel)?.is_empty() {
            let entries = self
                .shares
                .iter()
                .filter_map(|s| {
                    let actual = fs::canonicalize(&s.root).ok()?;
                    let meta = fs::metadata(&actual).ok()?;
                    (meta.is_dir() && !self.is_blocked(&actual)).then(|| Entry {
                        name: s.name.clone(),
                        dir: true,
                        size: 0,
                        modified: unix_secs(&meta),
                    })
                })
                .collect();
            return Ok((entries, false));
        }
        let dir = self.resolve(rel)?;
        let root = {
            let first = parts(rel)?[0];
            let share = self.shares.iter().find(|s| s.name == first);
            share
                .and_then(|s| fs::canonicalize(&s.root).ok())
                .ok_or("not found")?
        };
        if !dir.is_dir() {
            return Err("that is a file, not a folder".into());
        }
        let read = fs::read_dir(&dir).map_err(|e| format!("can't open that folder: {e}"))?;
        let mut entries = Vec::new();
        let mut truncated = false;
        for item in read.flatten() {
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue; // not valid text: can't be named over the network
            };
            if !valid_part(&name) {
                continue;
            }
            let Ok(ft) = item.file_type() else { continue };
            let Ok(own) = fs::symlink_metadata(item.path()) else {
                continue;
            };
            if hidden(&name, &own) {
                continue;
            }
            let path = item.path();
            let actual = if ft.is_symlink() {
                match fs::canonicalize(&path) {
                    Ok(r) if r.starts_with(&root) => r,
                    _ => continue,
                }
            } else {
                path
            };
            if self.is_blocked(&actual) {
                continue;
            }
            let Ok(meta) = fs::metadata(&actual) else {
                continue;
            };
            if entries.len() == MAX_ENTRIES {
                truncated = true;
                break;
            }
            entries.push(Entry {
                name,
                dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified: unix_secs(&meta),
            });
        }
        sort(&mut entries);
        Ok((entries, truncated))
    }

    /// The actual path of the file at `rel`, to send it.
    pub fn file(&self, rel: &str) -> Result<PathBuf, String> {
        let path = self.resolve(rel)?;
        if fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            Ok(path)
        } else {
            Err("that is a folder; choose the files in it".into())
        }
    }

    /// Where a typed or pasted path is, as a path for [`Access::list`]: a path on this
    /// computer ("/home/deck/Videos", "C:\Users\me", "~/Videos") or one that already is
    /// one ("Home/Videos"). Only what another device could list is found: the same
    /// checks as [`Access::resolve`].
    pub fn locate(&self, typed: &str) -> Result<String, String> {
        let typed = typed.trim();
        if typed.len() > MAX_PATH {
            return Err("that path is too long".into());
        }
        let not_found = || "not found".to_owned();
        let path = if let Some(rest) = typed.strip_prefix('~') {
            if !(rest.is_empty() || rest.starts_with(['/', '\\'])) {
                return Err(not_found());
            }
            let home = self
                .shares
                .iter()
                .find(|s| s.name == "Home")
                .ok_or_else(not_found)?;
            home.root.join(rest.trim_start_matches(['/', '\\']))
        } else if is_system_path(typed) {
            // "C:" alone is the drive, not the folder last used on it.
            PathBuf::from(if typed.len() == 2 {
                format!("{typed}\\")
            } else {
                typed.to_owned()
            })
        } else {
            parts(typed)?;
            return Ok(typed.trim_matches('/').to_owned());
        };
        let actual = fs::canonicalize(&path).map_err(|_| not_found())?;
        // The innermost shared folder it is in: "Home/Videos", not "Computer/home/...".
        let (share, root) = self
            .shares
            .iter()
            .filter_map(|s| Some((s, fs::canonicalize(&s.root).ok()?)))
            .filter(|(_, root)| actual.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())
            .ok_or_else(not_found)?;
        let mut rel = share.name.clone();
        for part in actual.strip_prefix(&root).map_err(|_| not_found())? {
            rel = join(&rel, part.to_str().ok_or_else(not_found)?);
        }
        self.resolve(&rel).map_err(|_| not_found())?;
        Ok(rel)
    }

    /// `rel` as a path on this computer, to show ("" for the list of shared folders, or
    /// when it isn't there).
    pub fn shown(&self, rel: &str) -> String {
        if parts(rel).is_ok_and(|p| p.is_empty()) {
            return String::new();
        }
        self.resolve(rel).map_or_default(|p| plain(&p))
    }
}

/// A path written the way this system writes a full path: "/home/me" (Unix), "C:\Users"
/// or "C:" (Windows).
fn is_system_path(t: &str) -> bool {
    if cfg!(windows) {
        let b = t.as_bytes();
        b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' || t.starts_with("\\\\")
    } else {
        t.starts_with('/')
    }
}

/// A path as people write it: without Windows' `\\?\` prefix that
/// [`fs::canonicalize`] adds.
fn plain(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
    }
}

/// Folders first, then names A to Z ignoring case, with numbers in them by size: photo 2
/// before photo 10, as in Windows' own Explorer.
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|e| (!e.dir, name_parts(&e.name), e.name.clone()));
}

/// A part of a file name, see [`sort`].
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Part {
    /// How many digits and which, without zeros in front: the longer number is the bigger.
    Number(usize, String),
    Text(String),
}

fn name_parts(name: &str) -> Vec<Part> {
    let name = name.to_lowercase();
    let digit = |c: char| c.is_ascii_digit();
    let mut parts = Vec::new();
    let mut rest = name.as_str();
    while let Some(first) = rest.chars().next() {
        let end = rest.find(|c| digit(c) != digit(first));
        let (part, after) = rest.split_at(end.unwrap_or(rest.len()));
        parts.push(if digit(first) {
            let number = part.trim_start_matches('0');
            Part::Number(number.len(), number.to_owned())
        } else {
            Part::Text(part.to_owned())
        });
        rest = after;
    }
    parts
}

/// `"Documents/Work"` + `"plan.pdf"` = `"Documents/Work/plan.pdf"`.
pub fn join(dir: &str, name: &str) -> String {
    let dir = dir.trim_matches('/');
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// A listing that came from another device, made safe: plain names only, no
/// duplicates, at most [`MAX_ENTRIES`]. A folder's contents are sorted; the shared roots
/// (`path` "") keep the device's order ("Home" first, then its drives).
pub fn clean_listing(path: &str, entries: Vec<Entry>) -> Vec<Entry> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Entry> = entries
        .into_iter()
        .filter_map(|e| {
            let name = clean_entry_name(&e.name)?;
            seen.insert(name.clone()).then_some(Entry {
                name,
                size: if e.dir { 0 } else { e.size },
                ..e
            })
        })
        .take(MAX_ENTRIES)
        .collect();
    if !path.trim_matches('/').is_empty() {
        sort(&mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_are_sorted_by_size() {
        let entry = |name: &str| Entry {
            name: name.into(),
            dir: name.starts_with("Folder"),
            size: 0,
            modified: 0,
        };
        let order = [
            "Folder 2",
            "Folder 10",
            "2026-01-09.txt",
            "2026-01-10.txt",
            "Photo 1.jpg",
            "photo 02.jpg",
            "photo 2.jpg",
            "photo 10.jpg",
            "photo 10b.jpg",
            "photo 99999999999999999999999.jpg",
            "photo 100000000000000000000000.jpg",
            "photo.jpg",
            "Årsbok.pdf",
        ];
        let mut entries: Vec<Entry> = order.iter().rev().map(|n| entry(n)).collect();
        sort(&mut entries);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, order);
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hubba-browse-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// home/{Docs/{a.txt, Sub/b.txt, .secret}, hubba-data/identity.json, outside.txt}
    fn tree(name: &str) -> (PathBuf, Access) {
        let home = temp(name);
        let docs = home.join("Docs");
        fs::create_dir_all(docs.join("Sub")).unwrap();
        fs::create_dir_all(docs.join(".hidden-dir")).unwrap();
        fs::write(docs.join("a.txt"), "hello").unwrap();
        fs::write(docs.join("Sub").join("b.txt"), "b").unwrap();
        fs::write(docs.join(".secret"), "s").unwrap();
        fs::write(docs.join(".hidden-dir").join("c.txt"), "c").unwrap();
        fs::create_dir_all(docs.join("hubba-data")).unwrap();
        fs::write(docs.join("hubba-data").join("identity.json"), "key").unwrap();
        fs::write(home.join("outside.txt"), "nope").unwrap();
        let access = Access::new(
            shares(&[docs.to_string_lossy().into_owned()]),
            &[docs.join("hubba-data")],
        );
        (home, access)
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn lists_shared_folders_and_their_contents() {
        let (home, access) = tree("list");
        let (root, more) = access.list("").unwrap();
        assert_eq!(names(&root), ["Docs"]);
        assert!(root[0].dir && !more);
        let (docs, _) = access.list("Docs").unwrap();
        // Folders first; hidden things and hubba's data folder never show.
        assert_eq!(names(&docs), ["Sub", "a.txt"]);
        assert_eq!(docs[1].size, 5);
        assert!(docs[1].modified > 0);
        assert_eq!(names(&access.list("/Docs/Sub/").unwrap().0), ["b.txt"]);
        assert_eq!(
            access.file("Docs/Sub/b.txt").unwrap(),
            fs::canonicalize(home.join("Docs/Sub/b.txt")).unwrap()
        );
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn nothing_outside_the_shared_folders() {
        let (home, access) = tree("escape");
        for bad in [
            "Docs/../outside.txt",
            "../outside.txt",
            "Docs/./a.txt",
            "Docs//a.txt",
            "Docs/.secret",
            "Docs/.hidden-dir/c.txt",
            "Docs/hubba-data/identity.json",
            "Docs/hubba-data",
            "Other/a.txt",
            "outside.txt",
            "Docs/missing.txt",
            "Docs/a.txt\0",
        ] {
            assert!(access.resolve(bad).is_err(), "{bad} must be refused");
        }
        let abs = home.join("outside.txt").to_string_lossy().into_owned();
        assert!(access.resolve(&abs).is_err());
        assert!(access.resolve(&"a/".repeat(3000)).is_err());
        assert!(access.list("Docs/hubba-data").is_err());
        assert!(access.list("Docs/a.txt").is_err(), "a file is not a folder");
        assert!(access.file("Docs/Sub").is_err(), "a folder is not a file");
        assert!(access.resolve("").is_err());
        let _ = fs::remove_dir_all(home);
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_are_refused() {
        let (home, access) = tree("win");
        for bad in [
            "Docs\\..\\..\\outside.txt",
            "C:\\Windows",
            "Docs/a.txt:stream",
            "Docs/C:",
        ] {
            assert!(access.resolve(bad).is_err(), "{bad} must be refused");
        }
        let _ = fs::remove_dir_all(home);
    }

    #[cfg(unix)]
    #[test]
    fn links_must_stay_inside() {
        let (home, access) = tree("links");
        let docs = home.join("Docs");
        std::os::unix::fs::symlink(home.join("outside.txt"), docs.join("out-link")).unwrap();
        std::os::unix::fs::symlink(&home, docs.join("home-link")).unwrap();
        std::os::unix::fs::symlink(docs.join("Sub"), docs.join("in-link")).unwrap();
        std::os::unix::fs::symlink(docs.join("hubba-data"), docs.join("data-link")).unwrap();
        let (list, _) = access.list("Docs").unwrap();
        assert_eq!(names(&list), ["in-link", "Sub", "a.txt"]);
        assert!(access.resolve("Docs/out-link").is_err());
        assert!(access.resolve("Docs/home-link/outside.txt").is_err());
        assert!(access.resolve("Docs/data-link/identity.json").is_err());
        assert_eq!(names(&access.list("Docs/in-link").unwrap().0), ["b.txt"]);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn share_names_are_unique() {
        let s = shares(&[
            "/a/Docs".into(),
            "/b/Docs".into(),
            "/a/Docs".into(),
            " ".into(),
            "/".into(),
        ]);
        let n: Vec<&str> = s.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(n, ["Docs", "Docs (2)", "Computer"]);
    }

    #[test]
    fn nothing_is_shared_by_default() {
        let access = Access::new(Vec::new(), &[]);
        assert_eq!(access.list("").unwrap(), (Vec::new(), false));
        assert!(access.resolve("anything").is_err());
    }

    #[test]
    fn listings_from_the_network_are_cleaned() {
        let e = |name: &str, dir: bool| Entry {
            name: name.into(),
            dir,
            size: 7,
            modified: 1,
        };
        let got = clean_listing(
            "Docs",
            vec![
                e("b.txt", false),
                e("../x", false),
                e("..", true),
                e("", false),
                e("A", true),
                e("b.txt", false),
                e("ok\u{7}", false),
            ],
        );
        assert_eq!(names(&got), ["A", "b.txt", "ok"]);
        let roots = clean_listing("", vec![e("Home", true), e("Drive C", true)]);
        assert_eq!(names(&roots), ["Home", "Drive C"], "roots keep their order");
        assert_eq!(got[0].size, 0);
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("Docs/Sub/", "a"), "Docs/Sub/a");
    }

    #[test]
    fn home_and_drives_are_shared() {
        let roots = shared_roots();
        assert_eq!(roots[0].name, "Home");
        assert!(roots.len() >= 2, "{roots:?}");
        if cfg!(windows) {
            assert!(roots.iter().any(|s| s.name == "Drive C"));
        } else {
            assert_eq!(roots[1].name, "Computer");
        }
        // The whole file system is shared, but not the views of running programs.
        if cfg!(target_os = "linux") {
            let access = Access::new(
                vec![Share {
                    name: "Computer".into(),
                    root: "/".into(),
                }],
                &system_blocked(),
            );
            assert!(access.file("Computer/proc/self/environ").is_err());
            assert!(!names(&access.list("Computer").unwrap().0).contains(&"proc"));
            assert!(access.list("Computer/etc").is_ok());
        }
    }
    #[test]
    fn typed_paths_are_found() {
        let (home, _) = tree("locate");
        let docs = home.join("Docs");
        // Two shares, one inside the other: the innermost one names the path.
        let access = Access::new(
            vec![
                Share {
                    name: "Home".into(),
                    root: docs.clone(),
                },
                Share {
                    name: "Computer".into(),
                    root: home.clone(),
                },
            ],
            &[docs.join("hubba-data")],
        );
        let typed = docs.join("Sub").to_string_lossy().into_owned();
        assert_eq!(access.locate(&typed).unwrap(), "Home/Sub");
        assert_eq!(access.locate(&format!("{typed}/")).unwrap(), "Home/Sub");
        assert_eq!(access.locate("~").unwrap(), "Home");
        assert_eq!(access.locate("~/Sub").unwrap(), "Home/Sub");
        assert_eq!(access.locate(" Home/Sub/ ").unwrap(), "Home/Sub");
        let outside = home.join("outside.txt").to_string_lossy().into_owned();
        assert_eq!(access.locate(&outside).unwrap(), "Computer/outside.txt");
        // Hidden, private, made up or outside everything: not found.
        for bad in [
            docs.join(".hidden-dir"),
            docs.join(".hidden-dir").join("c.txt"),
            docs.join("hubba-data"),
            docs.join("nope"),
            docs.join("Sub").join("..").join(".secret"),
        ] {
            assert!(access.locate(&bad.to_string_lossy()).is_err(), "{bad:?}");
        }
        assert!(access.locate("~root").is_err());
        assert!(access.locate("Home/../x").is_err());
        if cfg!(unix) {
            assert!(access.locate("/").is_err());
        }
        // As the system writes it (Windows: the long names, without "\\?\").
        let real = plain(&fs::canonicalize(docs.join("Sub")).unwrap());
        assert_eq!(access.shown("Home/Sub"), real);
        assert_eq!(access.shown(""), "");
        assert_eq!(access.shown("Home/nope"), "");
        assert_eq!(plain(Path::new(r"\\?\C:\Users")), r"C:\Users");
        assert_eq!(plain(Path::new(r"\\?\UNC\nas\share")), r"\\nas\share");
    }
}
