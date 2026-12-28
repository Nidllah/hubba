//! Adds a short text to the instructions an AI app reads in every project (`CLAUDE.md`,
//! `AGENTS.md`…), so the AI keeps the person's board up to date without being asked
//! (T-206). Only when the person says so in Settings → AI.
//!
//! The file is the person's own, so the same rules as in `ai_config.rs` hold: only the part
//! between hubba's two marks is ever written or taken out, the rest keeps every character,
//! and the old file is saved next to it first.
//!
//! Which app reads which file is in `ai_apps.rs` (and `claude.rs`).

use std::path::Path;

use crate::ai_config;

/// What the AI is asked to do. Shown to the person before it is added.
pub const TEXT: &str = "When you work for me, use hubba. Find the task on the project's board, \
move it to In progress, add short notes for me as you go, keep the details another AI needs in \
its AI notes. When you can't go on without my answer, ask me with hubba's ask_person tool \
instead of guessing. Move it to Done when it is finished.";

/// The marks are lines of their own that Markdown doesn't show. Found by how they begin, so
/// the words after that can change.
const START: &str = "<!-- hubba:start";
const START_LINE: &str = "<!-- hubba:start (added by hubba: Settings, AI) -->";
const END: &str = "<!-- hubba:end";
const END_LINE: &str = "<!-- hubba:end -->";

/// Whether an app has the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instructions {
    /// It has, and this is what it says (the person may have changed it).
    Added(String),
    NotAdded,
    /// hubba can't add it to this app; the person can paste it in.
    ByHand,
}

impl Instructions {
    /// For agents.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Added(_) => "added",
            Self::NotAdded => "not added",
            Self::ByHand => "only by hand",
        }
    }
}

/// A file that can't be read counts as not having it; adding it then says what is wrong.
pub fn state(path: &Path) -> Instructions {
    let text = ai_config::read(path).ok().flatten().unwrap_or_default();
    match find(&text) {
        Ok(Some(part)) => Instructions::Added(part.inside.trim().to_owned()),
        _ => Instructions::NotAdded,
    }
}

/// Add the text at the end of the file (made if it isn't there). `Ok(false)`: it already
/// had one, which stays as it is.
pub fn add(path: &Path) -> Result<bool, String> {
    let old = ai_config::read(path)?;
    let text = old.as_deref().unwrap_or("");
    if find(text).map_err(|e| broken(path, e))?.is_some() {
        return Ok(false);
    }
    ai_config::replace(path, old.as_deref(), &with_part(text))?;
    Ok(true)
}

/// Take the text out again. `Ok(false)`: it wasn't there. A file with nothing else in it
/// was made by [`add`] and goes too.
pub fn remove(path: &Path) -> Result<bool, String> {
    let Some(old) = ai_config::read(path)? else {
        return Ok(false);
    };
    let mut new = old.clone();
    while let Some(part) = find(&new).map_err(|e| broken(path, e))? {
        let (from, to) = (part.from, part.to);
        new.replace_range(from..to, "");
    }
    if new == old {
        return Ok(false);
    }
    // A link into a dotfiles folder stays, and so does the file it points to.
    if new.is_empty() && !path.is_symlink() {
        std::fs::remove_file(path).map_err(|e| format!("can't remove {}: {e}", path.display()))?;
    } else {
        ai_config::replace(path, Some(&old), &new)?;
    }
    Ok(true)
}

fn broken(path: &Path, why: &str) -> String {
    format!(
        "{} {why}; left it untouched. Fix it by hand.",
        path.display()
    )
}

fn with_part(text: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // One line end, which `find` takes back: a blank line after a file that ends with one.
    let gap = if text.is_empty() { "" } else { eol };
    format!("{text}{gap}{START_LINE}{eol}{TEXT}{eol}{END_LINE}{eol}")
}

/// hubba's part of a file: what it says and the bytes to cut to be rid of it.
struct Part<'a> {
    inside: &'a str,
    from: usize,
    to: usize,
}

/// The first part of hubba's in `text`. An error when the marks don't pair up: then nobody
/// knows which lines are hubba's.
fn find(text: &str) -> Result<Option<Part<'_>>, &'static str> {
    let mut at = 0;
    // Where hubba's part begins, and where its first line ends.
    let mut open: Option<(usize, usize)> = None;
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        if line.starts_with(START) {
            if open.is_some() {
                return Err("has a hubba:start mark without its hubba:end");
            }
            open = Some((at, next));
        } else if line.starts_with(END) {
            let Some((from, inside)) = open else {
                return Err("has a hubba:end mark without its hubba:start");
            };
            return Ok(Some(Part {
                inside: &text[inside..at],
                // The gap `with_part` made, unless something was written after it.
                from: if next == text.len() {
                    let before = &text[..from];
                    let before = before.strip_suffix('\n').unwrap_or(before);
                    before.strip_suffix('\r').unwrap_or(before).len()
                } else {
                    from
                },
                to: next,
            }));
        }
        at = next;
    }
    if open.is_some() {
        return Err("has a hubba:start mark without its hubba:end");
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hubba-aitext-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn taking_it_out_gives_every_character_back() {
        let d = temp("roundtrip");
        let f = d.join("CLAUDE.md");
        for old in [
            "# Mine\n\nBe short.\n",
            "no line end",
            "windows\r\nlines\r\n",
            "blank lines last\n\n\n",
            "\n",
            "\u{feff}åäö 🙂\n",
        ] {
            std::fs::write(&f, old).unwrap();
            assert_eq!(state(&f), Instructions::NotAdded);
            assert_eq!(add(&f), Ok(true));
            let new = std::fs::read_to_string(&f).unwrap();
            assert!(new.starts_with(old), "{new:?}");
            assert_eq!(old.contains("\r\n"), new.contains("\r\n"));
            let backup = std::fs::read_to_string(ai_config::backup_path(&f)).unwrap();
            assert_eq!(backup, old);
            assert_eq!(state(&f), Instructions::Added(TEXT.into()));
            assert_eq!(add(&f), Ok(false), "only once");
            assert_eq!(remove(&f), Ok(true));
            assert_eq!(std::fs::read_to_string(&f).unwrap(), old);
            assert_eq!(remove(&f), Ok(false));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_hubba_made_goes_away_again() {
        let d = temp("made");
        let f = d.join("new").join("AGENTS.md");
        assert_eq!(remove(&f), Ok(false));
        assert_eq!(add(&f), Ok(true));
        assert_eq!(state(&f), Instructions::Added(TEXT.into()));
        assert_eq!(remove(&f), Ok(true));
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_the_person_wrote_around_it_and_in_it_is_kept() {
        let d = temp("around");
        let f = d.join("AGENTS.md");
        std::fs::write(&f, "before\n").unwrap();
        add(&f).unwrap();
        let text = std::fs::read_to_string(&f).unwrap() + "after\n";
        std::fs::write(&f, text.replace(TEXT, "My own words.")).unwrap();
        assert_eq!(state(&f), Instructions::Added("My own words.".into()));
        assert_eq!(add(&f), Ok(false), "their words stay");
        assert_eq!(remove(&f), Ok(true));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "before\n\nafter\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn marks_that_do_not_pair_up_are_left_alone() {
        let d = temp("broken");
        let f = d.join("AGENTS.md");
        for text in [
            format!("a\n{START_LINE}\nmine\n"),
            format!("a\n{END_LINE}\nmine\n"),
            format!("{START_LINE}\nmine\n{START_LINE}\nb\n{END_LINE}\n"),
        ] {
            std::fs::write(&f, &text).unwrap();
            assert_eq!(state(&f), Instructions::NotAdded);
            assert!(add(&f).is_err());
            assert!(remove(&f).is_err());
            assert_eq!(std::fs::read_to_string(&f).unwrap(), text);
        }
        // Not text at all.
        std::fs::write(&f, [0xff, 0xfe, 0x00]).unwrap();
        assert!(add(&f).is_err());
        assert_eq!(std::fs::read(&f).unwrap(), [0xff, 0xfe, 0x00]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
