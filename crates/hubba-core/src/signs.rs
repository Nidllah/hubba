//! hubba's own signs: thin lines, drawn in the bundled symbol font.
//!
//! Use these in text instead of an emoji, which Windows and macOS draw in full colour.
//! They take the text's colour and size like a letter. They sit in the part of Unicode
//! that is left for private use, so an emoji a person has typed is never changed.
//! `assets/fonts/signs.py` draws them.

/// Private, or lock the screen.
pub const LOCK: &str = "\u{e000}";
/// The trash, and deleting.
pub const BIN: &str = "\u{e001}";
/// Sleep.
pub const MOON: &str = "\u{e002}";
/// A computer.
pub const COMPUTER: &str = "\u{e003}";
/// A folder, and sending files.
pub const FOLDER: &str = "\u{e004}";
/// Looking in folders.
pub const FOLDER_OPEN: &str = "\u{e005}";
/// A file of any other kind.
pub const FILE: &str = "\u{e006}";
/// A picture.
pub const PICTURE: &str = "\u{e007}";
/// Sound.
pub const MUSIC: &str = "\u{e008}";
/// A video.
pub const FILM: &str = "\u{e009}";
/// A packed file (zip).
pub const PACKAGE: &str = "\u{e00a}";
/// The clipboard.
pub const CLIPBOARD: &str = "\u{e00b}";
/// A web link.
pub const LINK: &str = "\u{e00c}";
/// A person and an AI.
pub const TOGETHER: &str = "\u{e00d}";
/// Notes.
pub const CHAT: &str = "\u{e00e}";

/// Every sign, for the tests.
#[cfg(test)]
pub(crate) const ALL: [&str; 15] = [
    LOCK,
    BIN,
    MOON,
    COMPUTER,
    FOLDER,
    FOLDER_OPEN,
    FILE,
    PICTURE,
    MUSIC,
    FILM,
    PACKAGE,
    CLIPBOARD,
    LINK,
    TOGETHER,
    CHAT,
];
