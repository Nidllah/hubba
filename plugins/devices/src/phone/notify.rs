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

/// The phone is on a network the person hasn't said anything about.
pub fn new_network(name: &str) {
    happened(Happened::Network {
        name: name.to_owned(),
    });
}

/// Only the desktop's page asks for this.
pub fn open_path(_: &Path) {}
