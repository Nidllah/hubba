//! Old versions of a data file, so a bad edit, a bug or a sync mistake can be undone.
//!
//! [`JsonStore`](crate::JsonStore) copies a file here before overwriting it:
//! `<folder>/.history/<file name>/<unix time>.json`. A short background thread then makes
//! the folder small:
//!
//! - **Fewer copies, spread out** ([`TIERS`]): close together for the last day, further
//!   apart the older they get. The newest [`ALWAYS_KEEP`] always stay, whatever their age.
//! - **Compressed** to `<unix time>.json.gz`, about a sixth of the size. Every copy stands
//!   on its own (no copy needs another one to be read), and any gzip tool opens it.
//!
//! A plain copy is only removed once its compressed twin is on disk and has been read
//! back and compared, so a crash or a full disk at any point leaves at least one of them.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use flate2::{read::GzDecoder, write::GzEncoder, Compression};

/// Take at most one copy per this many seconds.
pub const EVERY_SECS: i64 = 10 * 60;
/// The newest copies that are never thinned out, however old they are.
pub const ALWAYS_KEEP: usize = 10;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
/// (younger than, one copy per). Each step is a whole number of the one before it, so
/// the copy that stands for a day is also there to stand for its week.
const TIERS: [(i64, i64); 3] = [(DAY, HOUR), (2 * WEEK, DAY), (8 * WEEK, WEEK)];

/// A half-written file older than this was left by a crash.
const LEFTOVER_AFTER: Duration = Duration::from_hours(1);

/// One old version of a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Copy {
    /// Unix time it was put aside.
    pub time: i64,
    pub path: PathBuf,
}

impl Copy {
    /// The file exactly as it was, compressed or not.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        if is_packed(&self.path) {
            return unpack(&fs::read(&self.path)?);
        }
        match fs::read(&self.path) {
            // Compressed by another process since it was listed.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                unpack(&fs::read(self.path.with_extension("json.gz")).map_err(|_| e)?)
            }
            r => r,
        }
    }
}

/// The copies in a history folder ([`JsonStore::history_dir`](crate::JsonStore::history_dir)),
/// oldest first.
pub fn copies(dir: &Path) -> Vec<Copy> {
    let mut v: Vec<Copy> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            let time = name
                .strip_suffix(".json.gz")
                .or_else(|| name.strip_suffix(".json"))?;
            Some(Copy {
                time: time.parse().ok()?,
                path: e.path(),
            })
        })
        .collect();
    v.sort();
    v
}

/// Is it time for another copy? A newest copy "from the future" (the clock was wrong for
/// a while) doesn't count, or no copy would be taken until that time came.
pub(crate) fn is_due(newest: Option<i64>, now: i64) -> bool {
    newest.is_none_or(|t| !(-60..EVERY_SECS).contains(&now.saturating_sub(t)))
}

/// Put `file` aside as it is on disk now. The copy gets its name only when complete.
/// It never takes the place of another copy: two in one second are numbered as if the
/// second one was made a second later.
pub(crate) fn add(dir: &Path, file: &Path, now: i64) -> io::Result<()> {
    add_with(dir, now, |tmp| fs::copy(file, tmp).map(|_| ()))
}

/// Like [`add`], for a version that never got into the file.
pub(crate) fn add_bytes(dir: &Path, version: &[u8], now: i64) -> io::Result<()> {
    add_with(dir, now, |tmp| fs::write(tmp, version))
}

fn add_with(
    dir: &Path,
    mut now: i64,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let taken = |t: i64| ["json", "json.gz"].map(|x| dir.join(format!("{t}.{x}")).exists());
    while taken(now).contains(&true) {
        now += 1;
    }
    let tmp = tmp_path(dir, now);
    write(&tmp)?;
    fs::rename(&tmp, dir.join(format!("{now}.json")))
}

/// Thin out and compress what is in `dir`. Safe to stop at any point and to run in two
/// processes at once; whatever is left is done the next time.
pub(crate) fn tidy(dir: &Path, now: i64) {
    remove_leftovers(dir);
    let all = copies(dir);
    let keep = kept(&all, now);
    for copy in &all {
        if keep.binary_search(&copy.time).is_err() {
            let _ = fs::remove_file(&copy.path);
        } else if !is_packed(&copy.path) {
            match pack(copy) {
                // The other hubba process got there first.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => eprintln!("hubba: could not compress {}: {e}", copy.path.display()),
                Ok(()) => {}
            }
        }
    }
}

/// The times (sorted) of the copies to keep out of `all` (oldest first).
fn kept(all: &[Copy], now: i64) -> Vec<i64> {
    let mut times: Vec<i64> = all.iter().map(|c| c.time).collect();
    times.dedup();
    let mut keep = times[times.len().saturating_sub(ALWAYS_KEEP)..].to_vec();
    for (younger_than, step) in TIERS {
        // The last copy of each hour, day or week: `times` is sorted, so it wins.
        let slots: BTreeMap<i64, i64> = times
            .iter()
            .filter(|&&t| now.saturating_sub(t) < younger_than)
            .map(|&t| (t.div_euclid(step), t))
            .collect();
        keep.extend(slots.into_values());
    }
    keep.sort_unstable();
    keep.dedup();
    keep
}

/// Replace a plain copy with a compressed one.
fn pack(copy: &Copy) -> io::Result<()> {
    let plain = fs::read(&copy.path)?;
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(&plain)?;
    let packed = gz.finish()?;

    let dir = copy.path.parent().unwrap_or(Path::new("."));
    let tmp = tmp_path(dir, copy.time);
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&packed)?;
        // On the disk for real before the plain copy goes, even if the power is cut.
        f.sync_all()?;
        drop(f);
        if unpack(&fs::read(&tmp)?)? != plain {
            return Err(io::Error::other("the compressed copy doesn't match"));
        }
        fs::rename(&tmp, dir.join(format!("{}.json.gz", copy.time)))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
        return written;
    }
    fs::remove_file(&copy.path)
}

fn unpack(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut out)?;
    Ok(out)
}

fn is_packed(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "gz")
}

/// Per process, so the window and the MCP server never write to the same one.
fn tmp_path(dir: &Path, time: i64) -> PathBuf {
    dir.join(format!("{time}.{}.tmp", std::process::id()))
}

fn remove_leftovers(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let old = || {
            let age = SystemTime::now().duration_since(e.metadata().ok()?.modified().ok()?);
            Some(age.ok()? > LEFTOVER_AFTER)
        };
        if path.extension().is_some_and(|x| x == "tmp") && old() == Some(true) {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hubba-test-history-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn at(times: impl IntoIterator<Item = i64>) -> Vec<Copy> {
        let mut v: Vec<Copy> = times
            .into_iter()
            .map(|time| Copy {
                time,
                path: PathBuf::new(),
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn copies_get_sparser_with_age() {
        // One every 10 minutes for 100 days.
        let all = at((0..100 * 144).map(|i| NOW - i * EVERY_SECS));
        let keep = kept(&all, NOW);
        assert!(keep.len() <= 10 + 25 + 15 + 9, "{} kept", keep.len());
        // However far back you look (up to 8 weeks), a copy is about as close as promised.
        for (ago, within) in [(0, 0), (HOUR, HOUR), (20 * HOUR, HOUR), (10 * DAY, DAY)] {
            let t = NOW - ago;
            assert!(keep.iter().any(|k| (k - t).abs() <= within), "{ago} s ago");
        }
        assert!(keep.iter().any(|k| (NOW - 7 * WEEK - k).abs() <= WEEK));
        assert!(keep[0] > NOW - 9 * WEEK);
    }

    #[test]
    fn thinning_every_time_keeps_the_same_as_thinning_once() {
        let step = if cfg!(miri) { 6 * HOUR } else { EVERY_SECS };
        let start = NOW - 60 * DAY;
        let mut few: Vec<i64> = Vec::new();
        let mut t = start;
        while t <= NOW {
            few.push(t);
            few = kept(&at(few), t);
            t += step;
        }
        let all = at((0..=(NOW - start) / step).map(|i| start + i * step));
        assert_eq!(few, kept(&all, NOW));
    }

    #[test]
    fn the_newest_stay_however_old() {
        let all = at((0..30).map(|i| NOW - 400 * DAY - i * DAY));
        let keep = kept(&all, NOW);
        assert_eq!(keep.len(), ALWAYS_KEEP);
        assert_eq!(keep.last(), Some(&(NOW - 400 * DAY)));
        assert!(kept(&[], NOW).is_empty());
    }

    #[test]
    fn a_wrong_clock_does_not_stop_the_copies() {
        assert!(is_due(None, NOW));
        assert!(!is_due(Some(NOW), NOW));
        assert!(!is_due(Some(NOW - EVERY_SECS + 1), NOW));
        assert!(is_due(Some(NOW - EVERY_SECS), NOW));
        assert!(is_due(Some(NOW + 5 * DAY), NOW));
        assert!(!is_due(Some(NOW + 2), NOW), "two copies in one second");
    }

    #[test]
    fn copies_from_before_are_compressed_and_read_the_same() {
        let dir = temp_dir("pack");
        let text = |t: i64| format!("{{\n  \"title\": \"åäö {t}\"\n}}").repeat(50);
        for i in 0..5 {
            let t = NOW - i * DAY;
            fs::write(dir.join(format!("{t}.json")), text(t)).unwrap();
        }
        // Compressed, but stopped before the plain copy was removed.
        let listed = copies(&dir).remove(0);
        pack(&listed).unwrap();
        let first = NOW - 4 * DAY;
        assert_eq!(listed.read().unwrap(), text(first).as_bytes());
        fs::write(dir.join(format!("{first}.json")), text(first)).unwrap();

        tidy(&dir, NOW);
        let after = copies(&dir);
        assert_eq!(after.len(), 5);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 5, "nothing else left");
        for c in &after {
            assert!(is_packed(&c.path));
            assert!(fs::metadata(&c.path).unwrap().len() < 300);
            assert_eq!(c.read().unwrap(), text(c.time).as_bytes());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plain_copy_stays_when_it_cannot_be_compressed() {
        let dir = temp_dir("fail");
        fs::write(dir.join(format!("{NOW}.json")), "{}").unwrap();
        // Something is in the way of the compressed file.
        fs::create_dir(tmp_path(&dir, NOW)).unwrap();
        tidy(&dir, NOW);
        let left = copies(&dir);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].read().unwrap(), b"{}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_copy_is_an_error_not_half_a_file() {
        let dir = temp_dir("damaged");
        fs::write(dir.join(format!("{NOW}.json")), "{\"n\": 1}".repeat(100)).unwrap();
        tidy(&dir, NOW);
        let copy = copies(&dir).remove(0);
        let mut bytes = fs::read(&copy.path).unwrap();
        bytes.truncate(bytes.len() - 6);
        fs::write(&copy.path, &bytes).unwrap();
        assert!(copy.read().is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
