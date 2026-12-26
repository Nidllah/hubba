//! The clipboard on a phone (instead of `clip.rs`): the app puts text there. It can't
//! watch it: Android only lets the app in front of the person read it.

use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::phone::{happened, Happened};
use crate::service::Shared;

/// The same requests as on a computer; a phone only does [`ClipReq::Set`].
#[allow(
    dead_code,
    reason = "the texts for the others are never read on a phone"
)]
pub enum ClipReq {
    Watch(bool),
    Set(String),
    Follow(String),
    SendTo(String),
}

/// Runs until the service drops its side of `requests`.
pub fn run(_: &Arc<Shared>, requests: &Receiver<ClipReq>) {
    for r in requests {
        if let ClipReq::Set(text) = r {
            happened(Happened::Clipboard { text });
        }
    }
}
