//! What a computer shows as a notification (instead of `notify.rs`): the app hears it.

use std::path::{Path, PathBuf};

use crate::phone::{happened, Happened};

/// A file from another device was saved here.
pub fn file_received(from: &str, name: &str, path: PathBuf) {
    happened(Happened::File {
        from: from.to_owned(),
        name: name.to_owned(),
        path,
    });
}

/// The app is told with the text itself (see `clip`).
pub fn clipboard_received(_from: &str) {}

/// The app asks about a network when the person wants to look for new devices on it.
pub fn new_network(_name: &str) {}

/// Only the desktop's page asks for this.
pub fn open_path(_: &Path) {}
