//! Local JSON storage.
//!
//! [`JsonStore`] keeps one value of type `T` in memory and mirrors it to a JSON file.
//! Writes are atomic (write to a temp file, then rename), so a crash never leaves a
//! half-written file, and real data is on the disk before it takes the old file's place, so
//! neither does a power cut. If another process (the MCP server, a future sync service…)
//! changes the file, [`JsonStore::reload_if_changed`] picks the change up.
//!
//! **One at a time.** The window and every `hubba mcp` change the same files. A change is
//! "read the file, change it, write all of it back", so two at once would undo each other.
//! [`JsonStore::update`] therefore takes a [`Turn`] first: a lock on `<folder>/.locks/<file
//! name>` that the others wait for. The system lets go of it if a process dies.
//!
//! All data goes through here, which is also the natural place to hook in syncing
//! between computers later.
//!
//! **History.** Before a file is overwritten, the old version is put aside in
//! `<folder>/.history/<file name>/` (see [`history`]). So even a bad edit, a bug or a sync
//! mistake can be undone by hand. Turn it off with [`JsonStore::without_history`] for
//! files that only hold machine state. A file that can't be read when it is opened is
//! replaced with the newest old version that can.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use serde::{de::DeserializeOwned, Serialize};

use crate::history;

/// How long to wait for another process that is saving. It needs a few hundredths of a
/// second, so this only runs out if it hangs. In the interpreter Miri one save takes
/// seconds, so there a turn is worth waiting much longer for.
const TURN_WAIT: Duration = Duration::from_secs(if cfg!(miri) { 600 } else { 5 });
/// How long to keep trying when the file can't be read or replaced (on Windows a virus
/// scanner or a backup program may hold it for a moment).
const FILE_WAIT: Duration = Duration::from_secs(1);
/// How long to keep trying when it reads but makes no sense: something that isn't hubba
/// may be in the middle of writing it.
const HALF_WRITTEN_WAIT: Duration = Duration::from_millis(100);
const PAUSE: Duration = Duration::from_millis(5);
/// How often a change that couldn't be saved is tried again.
const RETRY_EVERY: Duration = Duration::from_secs(2);

/// Try until it works, or for as long as `wait` says for that error.
fn patiently<R>(
    wait: impl Fn(&io::Error) -> Duration,
    mut f: impl FnMut() -> io::Result<R>,
) -> io::Result<R> {
    let start = Instant::now();
    loop {
        match f() {
            Err(e) if start.elapsed() < wait(&e) => std::thread::sleep(PAUSE),
            r => return r,
        }
    }
}

/// Nobody else can save the file until this is dropped (see [`JsonStore::hold`]).
#[must_use]
pub struct Held(#[allow(dead_code)] Arc<Turn>);

/// The right to change a file, until dropped. Everyone else waits.
struct Turn {
    /// `None`: this disk has no locks (some network folders), so nobody waits.
    _lock: Option<File>,
}

impl Turn {
    /// The file to lock for the data file `path`. Never removed: a lock on a removed file
    /// would keep nobody out.
    fn lock_file(path: &Path) -> PathBuf {
        let name = path.file_name().unwrap_or_default();
        path.with_file_name(".locks").join(name)
    }

    fn take(lock: &Path, wait: Duration) -> io::Result<Self> {
        patiently(
            |_| wait,
            || {
                let open = || {
                    File::options()
                        .create(true)
                        .truncate(false)
                        .write(true)
                        .open(lock)
                };
                let file = match open() {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        fs::create_dir_all(lock.parent().unwrap_or(Path::new(".")))?;
                        open()?
                    }
                    r => r?,
                };
                match file.try_lock() {
                    Ok(()) => Ok(Turn { _lock: Some(file) }),
                    Err(TryLockError::WouldBlock) => Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "another hubba is busy saving it",
                    )),
                    Err(TryLockError::Error(_)) => Ok(Turn { _lock: None }),
                }
            },
        )
    }
}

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

/// The value while someone changes it. If that panics, what is half done must not stay: the
/// next save would write it to the file. (A plugin that panics is only turned off, and may
/// be turned on again.)
struct Changing<'a, T: Serialize + DeserializeOwned + Default>(&'a mut JsonStore<T>);

impl<T: Serialize + DeserializeOwned + Default> Drop for Changing<'_, T> {
    fn drop(&mut self) {
        self.0.go_back();
    }
}

pub struct JsonStore<T> {
    path: PathBuf,
    lock_file: PathBuf,
    data: T,
    stamp: Option<Stamp>,
    history: bool,
    /// See [`JsonStore::saved_often`].
    flush: bool,
    /// Only for this user of the computer ([`JsonStore::private`]).
    private: bool,
    /// Unix time of the newest history copy, once known.
    last_history: Option<i64>,
    tidying: Tidying,
    generation: u64,
    reads: u64,
    /// Kept through several updates while there is a [`Held`].
    turn: Weak<Turn>,
    /// Why the newest change isn't in the file, and when saving was last tried.
    unsaved: Option<(String, Instant)>,
    /// See [`JsonStore::before_save`].
    before_save: Option<BeforeSave<T>>,
}

type BeforeSave<T> = Box<dyn FnMut(&mut T) + Send>;

/// A damaged file was put aside. See [`JsonStore::rescue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rescue {
    /// Unix time of the old version that took its place. None if there was none to read,
    /// so everything started empty.
    pub back_to: Option<i64>,
}

impl<T: Serialize + DeserializeOwned + Default> JsonStore<T> {
    /// Load `path`, or start from `T::default()` if it doesn't exist yet.
    ///
    /// If the file exists but isn't a readable `T`, it is renamed to
    /// `<name>.broken-<unix time>` (never deleted), and the newest readable old version
    /// takes its place. Without one the store starts empty. If the disk won't let us read
    /// it, it is left alone: nothing is saved over it (see [`Self::unsaved`]) until it can
    /// be read.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let lock_file = Turn::lock_file(&path);
        let (data, stamp) = match Self::read_patiently(&path) {
            Ok(Some(v)) => v,
            Ok(None) => (T::default(), None),
            Err(err) => {
                eprintln!("hubba: could not read {}: {err}", path.display());
                let repaired = if err.kind() == io::ErrorKind::InvalidData {
                    Self::repair(&path, &lock_file)
                } else {
                    None
                };
                repaired.unwrap_or_default()
            }
        };
        Self {
            lock_file,
            path,
            data,
            stamp,
            history: true,
            flush: true,
            private: false,
            last_history: None,
            tidying: Tidying::default(),
            generation: 0,
            reads: 0,
            turn: Weak::new(),
            unsaved: None,
            before_save: None,
        }
    }

    /// A value that is only looked at: it was not read from a file. Don't change it
    /// ([`JsonStore::update`] would try to write a file without a name).
    pub fn fixed(data: T) -> Self {
        Self {
            path: PathBuf::new(),
            lock_file: PathBuf::new(),
            data,
            stamp: None,
            history: false,
            flush: false,
            private: false,
            last_history: None,
            tidying: Tidying::default(),
            generation: 0,
            reads: 0,
            turn: Weak::new(),
            unsaved: None,
            before_save: None,
        }
    }

    /// Don't keep old versions of this file (for caches, status files, secrets).
    pub fn without_history(mut self) -> Self {
        self.history = false;
        self.saved_often()
    }

    /// For a file saved at every key press or many times a minute: don't wait for the disk
    /// each time (some milliseconds). If the power is cut right after, the newest old
    /// version is used instead.
    pub fn saved_often(mut self) -> Self {
        self.flush = false;
        self
    }

    /// Always do this to the value just before it is written, so what follows from a change
    /// is saved together with it instead of with a second save.
    pub fn before_save(mut self, f: impl FnMut(&mut T) + Send + 'static) -> Self {
        self.before_save = Some(Box::new(f));
        self
    }

    /// For secrets: other users of the computer can't read the file, and no old versions
    /// of it are kept. (On Windows the user's own folder is closed to others already.)
    pub fn private(mut self) -> Self {
        self.private = true;
        self.history = false;
        // One made before it was private, or put there by the user.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let open = fs::metadata(&self.path).is_ok_and(|m| m.permissions().mode() & 0o77 != 0);
            if open {
                let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
            }
        }
        self
    }

    /// Where old versions of this file are kept.
    pub fn history_dir(&self) -> PathBuf {
        history_dir(&self.path)
    }

    /// Put a file that can't be understood aside, and the newest old version that can in
    /// its place.
    fn repair(path: &Path, lock_file: &Path) -> Option<(T, Option<Stamp>)> {
        let _turn = Turn::take(lock_file, TURN_WAIT).ok();
        // Another hubba may have been here first.
        match Self::read(path) {
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {}
            r => return r.ok()?,
        }
        put_aside(path).ok()?;
        let tmp = new_version(path);
        for copy in history::copies(&history_dir(path)).into_iter().rev() {
            let Ok(bytes) = copy.read() else { continue };
            let mut file = File::create(&tmp).ok()?;
            file.write_all(&bytes).and_then(|()| file.sync_all()).ok()?;
            drop(file);
            // Read from the file and not with `from_slice`: serde would build all the code
            // that reads `T` a second time.
            if matches!(Self::read(&tmp), Ok(Some(_))) {
                eprintln!("hubba: went back to {}", copy.path.display());
                note_rescue(path, Some(copy.time));
                fs::rename(&tmp, path).ok()?;
                return Self::read(path).ok()?;
            }
        }
        let _ = fs::remove_file(&tmp);
        note_rescue(path, None);
        None
    }

    /// What happened if the file was damaged and put aside (see [`Self::open`]), by this
    /// process or another one, until [`Self::rescue_seen`]. Looks on the disk.
    pub fn rescue(&self) -> Option<Rescue> {
        let note = fs::read_to_string(rescue_note(&self.path)).ok()?;
        Some(Rescue {
            back_to: note.trim().parse().ok(),
        })
    }

    /// The person has been told about the [`Self::rescue`].
    pub fn rescue_seen(&self) {
        let _ = fs::remove_file(rescue_note(&self.path));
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

    /// Move the file out of the way, for when what is in it can't be used: the next save
    /// starts a new file instead of writing over it. The value in memory stays.
    pub fn set_aside(&mut self) -> io::Result<()> {
        let _held = self.hold()?;
        if self.path.exists() {
            put_aside(&self.path)?;
            self.stamp = None;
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

    #[inline(never)] // all the code that reads `T`: once in the program is enough
    fn read(path: &Path) -> io::Result<Option<(T, Option<Stamp>)>> {
        let before = stamp(path);
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let data = serde_json::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Some((data, before)))
    }

    fn read_patiently(path: &Path) -> io::Result<Option<(T, Option<Stamp>)>> {
        let wait = |e: &io::Error| match e.kind() {
            io::ErrorKind::InvalidData => HALF_WRITTEN_WAIT,
            _ => FILE_WAIT,
        };
        patiently(wait, || Self::read(path))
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

    /// Goes up when newer data was read from the file, which any change may do first: not
    /// only [`JsonStore::reload_if_changed`].
    pub fn reads(&self) -> u64 {
        self.reads
    }

    /// The file this store writes to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Change the value and save it. Outside changes are picked up first, and nobody else
    /// can save in between, so two processes changing the same file never undo each other.
    ///
    /// If it can't be saved, the change is kept in memory and tried again later; see
    /// [`Self::unsaved`].
    pub fn update<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> R {
        self.update_within(TURN_WAIT, f)
    }

    /// The same, but wait at most this long for someone else who is saving.
    pub fn update_within<R>(&mut self, wait: Duration, f: impl FnOnce(&mut T) -> R) -> R {
        let turn = self.hold_within(wait);
        let changing = Changing(self);
        let r = f(&mut changing.0.data);
        std::mem::forget(changing);
        // `turn` lives until the file is written.
        let saved = turn.and_then(|_turn| self.write());
        self.note_result(saved);
        r
    }

    /// The same, but save only when `f` says that it changed the value (its first answer).
    /// For work that usually finds nothing to do.
    pub fn update_if<R>(&mut self, f: impl FnOnce(&mut T) -> (bool, R)) -> R {
        let turn = self.hold();
        let changing = Changing(self);
        let (changed, r) = f(&mut changing.0.data);
        std::mem::forget(changing);
        if changed {
            let saved = turn.and_then(|_turn| self.write());
            self.note_result(saved);
        }
        r
    }

    /// Change the value here, but not the file yet: for text while it is being typed, so
    /// not every letter writes the whole file. **Remember the change** and make it again
    /// inside [`Self::update`] within a second or so. Until then nobody else sees it, and
    /// newer data in the file takes its place.
    pub fn change_unsaved<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> R {
        self.generation += 1;
        f(&mut self.data)
    }

    /// Load the newest data and keep everyone else from saving until the answer is
    /// dropped, for a job of several steps (look something up, then change it). Keep it
    /// short: the window may be waiting.
    pub fn hold(&mut self) -> io::Result<Held> {
        self.hold_within(TURN_WAIT)
    }

    /// The same, but wait at most this long for someone else who is saving.
    pub fn hold_within(&mut self, wait: Duration) -> io::Result<Held> {
        if let Some(turn) = self.turn.upgrade() {
            return Ok(Held(turn));
        }
        let turn = Arc::new(Turn::take(&self.lock_file, wait)?);
        self.catch_up()?;
        self.turn = Arc::downgrade(&turn);
        Ok(Held(turn))
    }

    /// Why the newest change is only in memory, if it couldn't be saved.
    pub fn unsaved(&self) -> Option<&str> {
        self.unsaved.as_ref().map(|(why, _)| why.as_str())
    }

    /// Drop a change that couldn't be saved and go back to what the file says.
    pub fn forget_unsaved(&mut self) {
        if self.unsaved.is_some() {
            self.go_back();
        }
    }

    /// Forget what is in memory and use what the file says.
    #[cold]
    #[inline(never)] // every `update` has a call to it, for a panic
    fn go_back(&mut self) {
        self.unsaved = None;
        // If it can't be read now, the next reload does, or the next change.
        (self.data, self.stamp) = Self::read_patiently(&self.path)
            .unwrap_or_default()
            .unwrap_or_default();
        self.generation += 1;
        self.reads += 1;
    }

    fn note_result(&mut self, saved: io::Result<()>) {
        self.unsaved = saved.err().map(|err| {
            // The value changed even though the file didn't: callers that skip work on
            // an unchanged generation (search index, sync) must still see it.
            self.generation += 1;
            eprintln!("hubba: could not save {}: {err}", self.path.display());
            (err.to_string(), Instant::now())
        });
    }

    /// Before changing the file (it's our [`Turn`]): load what others wrote. An error
    /// means there is something we can't see, and must not write over.
    fn catch_up(&mut self) -> io::Result<()> {
        let now = stamp(&self.path);
        if now.is_none() || now == self.stamp {
            return Ok(());
        }
        match Self::read_patiently(&self.path) {
            Ok(Some(new)) => {
                self.take_in(new);
                Ok(())
            }
            Ok(None) => Ok(()),
            // Not hubba's data any more (edited by hand?): keep it, go on with ours.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => put_aside(&self.path),
            Err(e) => Err(e),
        }
    }

    /// Use newer data from the file.
    fn take_in(&mut self, (data, stamp): (T, Option<Stamp>)) {
        if self.unsaved.take().is_some() && self.history {
            // Ours never made it to the file. Keep it with the old versions, so it can
            // be found again.
            let kept = serde_json::to_vec_pretty(&self.data)
                .map_err(io::Error::other)
                .and_then(|v| history::add_bytes(&self.history_dir(), &v, crate::time::now_unix()));
            if let Err(err) = kept {
                eprintln!("hubba: could not keep an unsaved change: {err}");
            }
        }
        self.data = data;
        self.stamp = stamp;
        self.generation += 1;
        self.reads += 1;
    }

    /// Reload from disk if the file changed since we last read or wrote it.
    /// Returns `true` if new data was loaded.
    pub fn reload_if_changed(&mut self) -> bool {
        let now = stamp(&self.path);
        if now.is_none() || now == self.stamp {
            self.retry_save();
            return false;
        }
        match Self::read(&self.path) {
            Ok(Some(new)) => {
                self.take_in(new);
                true
            }
            // Half-written by someone else or broken: keep what we have, try again later.
            _ => false,
        }
    }

    /// Save a change that couldn't be saved before, without waiting for anyone.
    fn retry_save(&mut self) {
        let due = |(_, tried): &(String, Instant)| tried.elapsed() >= RETRY_EVERY;
        if !self.unsaved.as_ref().is_some_and(due) {
            return;
        }
        let Ok(_turn) = Turn::take(&self.lock_file, Duration::ZERO) else {
            return;
        };
        let now = stamp(&self.path);
        if now.is_none() || now == self.stamp {
            let saved = self.write();
            self.note_result(saved);
        }
    }

    /// Write the current value to disk (atomically). Only during our [`Turn`].
    fn write(&mut self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        if let Some(f) = &mut self.before_save {
            f(&mut self.data);
        }
        // About as long as last time: a big board that grows from nothing is moved in memory
        // a dozen times on every save.
        let last = self.stamp.as_ref().map_or(0, |s| s.len) as usize;
        let mut json = Vec::with_capacity(last + 4096);
        serde_json::to_writer_pretty(&mut json, &self.data).map_err(io::Error::other)?;
        if let Err(err) = self.keep_history() {
            // Never let history get in the way of saving.
            eprintln!(
                "hubba: could not keep history of {}: {err}",
                self.path.display()
            );
        }
        let tmp = new_version(&self.path);
        let mut file = if self.private {
            create_private(&tmp)?
        } else {
            File::create(&tmp)?
        };
        file.write_all(&json)?;
        // Others see that the file changed by its time and size, and the clock behind
        // file times is coarse: make sure every version has a later time than the last.
        if let Some(last) = stamp(&self.path).map(|s| s.modified) {
            if file.metadata()?.modified()? <= last {
                file.set_modified(last + Duration::from_millis(1))?;
            }
        }
        // Or a power cut may leave the new name on the disk and nothing in it.
        if self.flush {
            file.sync_all()?;
        }
        drop(file);
        // Ours for certain, whoever writes right after us.
        let written = stamp(&tmp);
        // Windows says "access denied" while someone has the old file open.
        let wait = if cfg!(windows) {
            FILE_WAIT
        } else {
            Duration::ZERO
        };
        patiently(|_| wait, || fs::rename(&tmp, &self.path))?;
        self.stamp = written;
        self.generation += 1;
        Ok(())
    }
}

fn history_dir(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default();
    path.with_file_name(".history").join(name)
}

/// Where the next version of a file is written before it gets the file's name. Not the name
/// an older hubba uses (it takes no turns), so the two never write into the same file.
fn new_version(path: &Path) -> PathBuf {
    path.with_extension("json.new")
}

/// Is this the name of a file that was put aside because it couldn't be understood?
pub fn is_set_aside(name: &str) -> bool {
    name.rsplit_once(".broken-")
        .is_some_and(|(_, time)| time.parse::<i64>().is_ok())
}

/// Rename a file that can't be understood, so it is never written over. Nor is one that
/// was put aside earlier, in the same second.
fn put_aside(path: &Path) -> io::Result<()> {
    let mut time = crate::time::now_unix();
    let backup = loop {
        let name = path.with_extension(format!("broken-{time}"));
        if !name.exists() {
            break name;
        }
        time += 1;
    };
    fs::rename(path, &backup)
        .inspect(|()| eprintln!("hubba: moved it to {}", backup.display()))
        .inspect_err(|err| eprintln!("hubba: could not move it aside: {err}"))
}

fn rescue_note(path: &Path) -> PathBuf {
    path.with_extension("rescued")
}

/// Remember on the disk that `path` was damaged: it may be found out by a process without
/// a window (`hubba mcp`).
fn note_rescue(path: &Path, back_to: Option<i64>) {
    let text = back_to.map_or_default(|t| t.to_string());
    if let Err(err) = fs::write(rescue_note(path), text) {
        eprintln!("hubba: could not note that a file was damaged: {err}");
    }
}

/// Create a file only this user can read, before anything is written to it.
fn create_private(path: &Path) -> io::Result<File> {
    // One left over from a crash would keep its own permissions.
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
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
    fn secrets_are_for_this_user_only() {
        let dir = temp_dir("private");
        let path = dir.join("keys.json");
        fs::create_dir_all(&dir).unwrap();
        // Left behind by a crash, readable for everyone.
        fs::write(dir.join("keys.json.new"), "{}").unwrap();
        let mut a: JsonStore<Data> = JsonStore::open(&path).private();
        a.update(|d| d.n = 1);
        a.update(|d| d.n = 2);
        assert!(!a.history_dir().exists());
        assert_eq!(JsonStore::<Data>::open(&path).get().n, 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(), 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(JsonStore::<Data>::open(&path).private().get().n, 2);
            assert_eq!(mode(), 0o600);
        }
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
    fn a_file_set_aside_is_never_written_over() {
        let dir = temp_dir("set-aside");
        let mut a: JsonStore<Data> = JsonStore::open(dir.join("data.json"));
        a.set_aside().unwrap(); // no file yet: nothing to do
        for n in 1..=3 {
            a.update(|d| d.n = n);
            a.set_aside().unwrap();
            assert!(!a.path().exists());
        }
        a.update(|d| d.n = 4);
        let mut kept: Vec<u32> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|f| is_set_aside(f.file_name().to_str().unwrap()))
            .map(|f| JsonStore::<Data>::open(f.path()).get().n)
            .collect();
        kept.sort_unstable();
        assert_eq!(kept, [1, 2, 3]);
        assert_eq!(JsonStore::<Data>::open(a.path()).get().n, 4);
        assert!(!is_set_aside("data.json") && !is_set_aside("data.broken-by-me"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
    struct List {
        items: Vec<u32>,
    }

    /// The window and `hubba mcp` saving at the same moment: the second one waits, so it
    /// adds to what the first one wrote instead of saving an older copy over it.
    #[test]
    fn a_change_made_during_another_ones_save_is_not_lost() {
        let dir = temp_dir("at-once");
        let path = dir.join("data.json");
        let mut window: JsonStore<List> = JsonStore::open(&path);
        window.update(|d| d.items.push(1));
        let mut agent: JsonStore<List> = JsonStore::open(&path);

        let mut other = None;
        window.update(|d| {
            // The window has read the file and not saved yet.
            let thread = std::thread::spawn(move || agent.update(|d| d.items.push(2)));
            std::thread::sleep(std::time::Duration::from_millis(100));
            d.items.push(3);
            other = Some(thread);
        });
        other.unwrap().join().unwrap();
        let now: JsonStore<List> = JsonStore::open(&path);
        assert_eq!(now.get().items, [1, 3, 2]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Two versions of the same length, written at the same moment by the file's clock.
    #[test]
    fn a_change_of_the_same_size_and_time_is_noticed() {
        let dir = temp_dir("same-size");
        let path = dir.join("data.json");
        let mut a: JsonStore<Data> = JsonStore::open(&path);
        let mut b: JsonStore<Data> = JsonStore::open(&path);
        for n in 0..50 {
            a.update(|d| d.n = 100 + 2 * n);
            assert!(b.reload_if_changed());
            b.update(|d| d.n += 1);
            assert!(a.reload_if_changed());
            assert_eq!(a.get().n, 101 + 2 * n);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_change_that_cant_be_saved_is_reported_and_saved_later() {
        let dir = temp_dir("cant-save");
        let path = dir.join("data.json");
        let mut a: JsonStore<Data> = JsonStore::open(&path);
        a.update(|d| d.n = 1);
        // A folder where the new version is written: saving fails.
        let in_the_way = path.with_extension("json.new");
        fs::create_dir(&in_the_way).unwrap();
        a.update(|d| d.n = 2);
        assert!(a.unsaved().is_some());
        assert_eq!(a.get().n, 2);
        fs::remove_dir(&in_the_way).unwrap();
        assert!(!a.reload_if_changed(), "too soon to try again");
        a.unsaved.as_mut().unwrap().1 = Instant::now().checked_sub(RETRY_EVERY).unwrap();
        a.reload_if_changed();
        assert!(a.unsaved().is_none());
        assert_eq!(JsonStore::<Data>::open(&path).get().n, 2);

        // Someone else saves meanwhile: theirs is used, ours is with the old versions.
        fs::create_dir(&in_the_way).unwrap();
        a.update(|d| d.n = 3);
        fs::remove_dir(&in_the_way).unwrap();
        JsonStore::<Data>::open(&path).update(|d| d.n = 4000);
        assert!(a.reload_if_changed());
        assert_eq!((a.get().n, a.unsaved()), (4000, None));
        let kept = a.versions().pop().unwrap().read().unwrap();
        assert_eq!(serde_json::from_slice::<Data>(&kept).unwrap().n, 3);

        // Or it is given up.
        fs::create_dir(&in_the_way).unwrap();
        a.update(|d| d.n = 5);
        a.forget_unsaved();
        assert_eq!((a.get().n, a.unsaved()), (4000, None));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn holding_keeps_others_out_until_released() {
        let dir = temp_dir("hold");
        let path = dir.join("data.json");
        let mut a: JsonStore<List> = JsonStore::open(&path);
        let held = a.hold().unwrap();
        let other = std::thread::spawn({
            let path = path.clone();
            move || JsonStore::<List>::open(path).update(|d| d.items.push(9))
        });
        a.update(|d| d.items.push(1));
        std::thread::sleep(Duration::from_millis(50));
        a.update(|d| d.items.push(2));
        drop(held);
        other.join().unwrap();
        a.reload_if_changed();
        assert_eq!(a.get().items, [1, 2, 9]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn many_writers_at_once_lose_nothing() {
        const EACH: u32 = if cfg!(miri) { 10 } else { 50 };
        /// Nobody pauses between saves here, so on a slow disk one of the four can be unlucky
        /// for longer than [`TURN_WAIT`]. This is about taking turns, not about giving up.
        const TURN: Duration = Duration::from_secs(600);
        let dir = temp_dir("many-writers");
        let path = dir.join("data.json");
        let writers: Vec<_> = (0..4)
            .map(|w| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let mut s: JsonStore<List> = JsonStore::open(path);
                    for n in 0..EACH {
                        s.update_within(TURN, |d| d.items.push(w * 100 + n));
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let mut s: JsonStore<List> = JsonStore::open(&path);
        s.update(|d| d.items.sort_unstable());
        let all: Vec<u32> = (0..4)
            .flat_map(|w| (0..EACH).map(move |n| w * 100 + n))
            .collect();
        assert_eq!(s.get().items, all);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A plugin that panics halfway is turned off and may be turned on again: what it had
    /// half done was saved by its next change.
    #[test]
    fn a_change_that_panics_leaves_no_trace() {
        let dir = temp_dir("panics");
        let path = dir.join("data.json");
        let mut a: JsonStore<List> = JsonStore::open(&path);
        a.update(|d| d.items.extend([1, 2, 3]));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            a.update(|d| {
                let items = std::mem::take(&mut d.items);
                d.items.extend(items.iter().map(|n| 6 / (2 - n)));
            });
        }));
        assert!(caught.is_err());
        assert_eq!(a.get().items, [1, 2, 3]);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            a.update_if(|d| -> (bool, ()) { panic!("halfway, {:?}", d.items.pop()) });
        }));
        assert!(caught.is_err());
        assert_eq!(a.get().items, [1, 2, 3]);
        a.update(|d| d.items.push(4));
        assert_eq!(JsonStore::<List>::open(&path).get().items, [1, 2, 3, 4]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// What a power cut can leave: the right name and size, and only zeros.
    #[test]
    fn a_broken_file_is_replaced_with_the_newest_readable_version() {
        let dir = temp_dir("repair");
        let path = dir.join("data.json");
        let mut a: JsonStore<Data> = JsonStore::open(&path);
        a.update(|d| d.n = 1);
        a.keep_version().unwrap();
        a.update(|d| d.n = 2);
        a.keep_version().unwrap();
        a.update(|d| d.n = 3);
        let last = a.versions().pop().unwrap().time;
        drop(a);
        // The newest copy didn't make it either.
        let copies = dir.join(".history").join("data.json");
        fs::write(copies.join(format!("{}.json", last + 1)), [0; 12]).unwrap();
        fs::write(&path, [0; 12]).unwrap();

        let mut a: JsonStore<Data> = JsonStore::open(&path);
        assert_eq!(a.get().n, 2);
        // Also for someone who opens it before it is saved again.
        let b = JsonStore::<Data>::open(&path);
        assert_eq!(b.get().n, 2);
        let back_to = Some(last);
        assert_eq!(b.rescue(), Some(Rescue { back_to }));
        b.rescue_seen();
        assert_eq!(a.rescue(), None);
        a.update(|d| d.n += 10);
        assert_eq!(JsonStore::<Data>::open(&path).get().n, 12);
        let broken = fs::read_dir(&dir).unwrap().flatten();
        let broken = broken.filter(|e| e.file_name().to_string_lossy().contains(".broken-"));
        assert_eq!(broken.count(), 1, "the broken file is kept");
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
        assert_eq!(s.rescue(), Some(Rescue { back_to: None }));
        s.rescue_seen();
        let files = fs::read_dir(&dir).unwrap().flatten();
        let files = files.filter(|e| e.file_name() != ".locks");
        assert_eq!(files.count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
