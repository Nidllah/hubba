//! The hubba link protocol: what goes over the network.
//!
//! **Discovery** (UDP, port [`DISCOVERY_PORT`]): each device broadcasts a small JSON
//! [`Announce`] on the local network. Nothing secret is in it.
//!
//! **Link** (TCP, port [`LINK_PORT`], inside TLS 1.3 with both sides showing a certificate):
//! a stream of frames. Each frame is
//!
//! ```text
//! u32 length (big endian, of everything after it) | u8 kind | body
//! kind 0: body is one JSON message (see [`Msg`])
//! kind 1: body is u64 transfer id (big endian) + raw file bytes (or a piece of a
//!         synced document, see `docs`)
//! ```
//!
//! Unknown JSON messages are ignored, so newer versions can add messages (data sync,
//! internet relay…) without breaking older ones.

use serde::{Deserialize, Serialize};

/// Version of this protocol. Sent in [`Msg::Hello`].
pub const PROTOCOL: u32 = 1;

/// The hubba version we tell other devices about, like "0.2.6" (or "0.2.0-dev" for a
/// build that wasn't made by the release pipeline).
pub fn app_version() -> String {
    let mut parts = env!("CARGO_PKG_VERSION").split('.');
    let major = parts.next().unwrap_or("0");
    let minor = parts.next().unwrap_or("0");
    match option_env!("HUBBA_BUILD").filter(|b| b.parse::<u64>().is_ok()) {
        Some(build) => format!("{major}.{minor}.{build}"),
        None => format!("{major}.{minor}.0-dev"),
    }
}

/// The release number at the end of a version from [`app_version`], if it has one.
pub fn build_of(version: &str) -> Option<u64> {
    version.rsplit('.').next()?.parse().ok()
}

/// What the other side said about itself in [`Msg::Hello`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeerHello {
    pub name: String,
    pub proto: u32,
    /// Its hubba version, e.g. "0.2.6". Older versions sent "0.1.0" here.
    pub app: String,
    /// Where it takes connections (None: an older version, which doesn't say).
    pub port: Option<u16>,
    /// It takes synced documents in pieces (see [`Msg::Hello`]).
    pub docs: bool,
    /// A value both ends of this one encrypted connection get from TLS (and that
    /// differs on each side of anyone in between): part of the pairing code.
    pub channel: [u8; 32],
}
pub const DISCOVERY_PORT: u16 = 41820;
/// First port tried for the link listener; the next few are tried if it is taken.
pub const LINK_PORT: u16 = 41821;
pub const LINK_PORT_TRIES: u16 = 8;

/// Largest frame we accept (file chunks are smaller than this).
pub const MAX_FRAME: usize = 4 * 1024 * 1024;
/// Largest frame we accept from a device that isn't paired (T-150): all it has to say is
/// its name and the pairing messages.
pub const MAX_STRANGER_FRAME: usize = 64 * 1024;
/// Size of the file pieces we send.
pub const CHUNK: usize = 256 * 1024;
/// Largest clipboard text we send or accept.
pub const MAX_CLIPBOARD: usize = 1024 * 1024;
/// Largest synced document an older hubba takes (e.g. the whole task board), as one
/// [`Msg::SyncDoc`]. See also [`fits_sync_doc`].
pub const MAX_SYNC_DOC: usize = 3 * 1024 * 1024;
/// Largest synced document sent in pieces (see `docs`), unpacked. Only so that a device
/// can't fill another one's memory: a board grows by some 12 MB in a year of heavy use.
pub const MAX_DOC: usize = 128 * 1024 * 1024;

const KIND_MSG: u8 = 0;
const KIND_CHUNK: u8 = 1;

/// "Here I am", broadcast on the local network.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Announce {
    /// Always `1` for this protocol version; lets us ignore other programs' packets.
    pub hubba: u32,
    /// The device's fingerprint (see `crypto`).
    pub id: String,
    pub name: String,
    /// TCP port of the link listener.
    pub port: u16,
}

impl Announce {
    pub fn to_bytes(&self) -> Vec<u8> {
        hubba_core::serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let a: Announce = hubba_core::serde_json::from_slice(bytes).ok()?;
        let id_ok = a.id.len() == 64 && a.id.bytes().all(|b| b.is_ascii_hexdigit());
        (a.hubba == 1 && id_ok && a.port != 0).then(|| Announce {
            name: clean_name(&a.name),
            ..a
        })
    }
}

/// Messages sent over a link.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    /// First message on every link, from both sides. Sent again when the name changes.
    Hello {
        name: String,
        proto: u32,
        app: String,
        /// Where the sender takes connections ([`LINK_PORT`] or one of the next few).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        /// The sender takes synced documents of any size, in pieces ([`Msg::DocStart`]).
        /// Missing (older versions): only small ones, as [`Msg::SyncDoc`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        docs: bool,
    },
    /// "Do you want to pair with me?" `commit` is [`crate::crypto::pair_commit`] of the
    /// sender's random number, which it only sends (as [`Msg::PairNonce`]) after it has
    /// the other side's. Then both screens show the same code and both users confirm.
    /// Missing: an older version, which can't pair safely and is told to update (a
    /// device that is already paired may still ask, to get its pairing back).
    PairRequest {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    /// "My user saw the same code and said yes." Pairing is done when both sides have
    /// sent it. (Older versions sent it right away to say yes, without the code.)
    PairAccept,
    PairReject {
        /// The device isn't taking requests from us right now (it is busy with another
        /// one, or its user said no a moment ago), so its user wasn't asked. Older
        /// versions don't say, and ignore it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        later: bool,
    },
    /// A side's random number for the pairing code (hex): first from the side that was
    /// asked, then from the side that asked, which must match its `commit`.
    PairNonce {
        nonce: String,
    },
    /// "I no longer trust you." Both sides forget each other.
    Unpair,
    /// Devices the person said are lost or stolen: forget them here too and never let
    /// them back in without pairing again. Sent to paired devices when a link comes up
    /// and when the list grows; each passes on what was new to it.
    Forgotten {
        devices: Vec<ForgottenDevice>,
    },
    /// New clipboard text. `at_ms` is when it was copied (ms since 1970). `manual`: the
    /// user pressed "Send clipboard" (or an agent sent it), so it is applied even when
    /// automatic clipboard sharing is off on the receiving side.
    Clipboard {
        text: String,
        at_ms: i64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        manual: bool,
        /// The mouse just went over to the receiver (or came back from it): the
        /// clipboard goes along, applied even when automatic sharing is off, quietly.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        follow: bool,
    },
    /// "I want to send you this file."
    FileOffer {
        id: u64,
        name: String,
        size: u64,
        modified_ms: i64,
        /// Put it in this folder (a path as in [`Msg::Browse`]) instead of the download
        /// folder. Only accepted from devices that may add files there; it never
        /// replaces a file that is already there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dest: Option<String>,
    },
    /// "Go ahead, start at byte `offset`" (non-zero when resuming a broken transfer).
    FileAccept {
        id: u64,
        offset: u64,
    },
    /// All bytes sent; `sha256` of the whole file so the receiver can check it.
    FileDone {
        id: u64,
        sha256: String,
    },
    /// Receiver checked the file and saved it.
    FileSaved {
        id: u64,
    },
    /// Either side gives up on a transfer.
    FileCancel {
        id: u64,
        reason: String,
    },
    /// This device's whole copy of a synced document (`doc` = "tasks"), as JSON text.
    /// Sent when a paired device connects and after every change; the receiver merges
    /// it (see `hubba_core::sync` and the tasks plugin's `sync.rs`).
    /// Only between devices of which one is older; otherwise it goes in pieces:
    SyncDoc {
        doc: String,
        data: String,
    },
    /// The same, compressed and in pieces (see `docs`). The pieces follow, as frames of
    /// kind 1 with this `id`. `size` and `hash` are those of the whole document.
    DocStart {
        id: u64,
        doc: String,
        size: u64,
        hash: u64,
    },
    /// That was the last piece.
    DocDone {
        id: u64,
    },
    /// The answer: the document with this `hash` arrived, or can't be taken (too big).
    DocAnswer {
        doc: String,
        hash: u64,
        ok: bool,
    },
    /// "Run this on your computer." `action` is "lock", "sleep", "restart", "shutdown"
    /// or "script:<id>" (one of the receiver's own scripts, see [`Msg::Commands`]).
    /// Only accepted from paired devices, and only if the receiver allows commands.
    RunCommand {
        id: u64,
        action: String,
    },
    /// The answer to [`Msg::RunCommand`].
    CommandResult {
        id: u64,
        ok: bool,
        message: String,
    },
    /// What the sender lets paired devices run on it. Sent when a link comes up and
    /// whenever it changes.
    Commands {
        allowed: bool,
        scripts: Vec<ScriptInfo>,
        /// The sender opens links from paired devices ([`Msg::OpenLink`]). Missing
        /// (older versions): it can't open links.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<bool>,
        /// The sender lets paired devices move its mouse and type on it
        /// ([`Msg::Input`]), and this is its screen. Missing (older versions, or
        /// switched off): it can't be controlled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<Screen>,
        /// The sender can send its own mouse and keyboard to other devices. `false`:
        /// it never can (Wayland, Steam Deck), so no one needs to let it control them.
        /// Missing: older versions, which don't say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sends_input: Option<bool>,
        /// The receiver may use the sender's assistant ([`Msg::AssistantAsk`]). Missing:
        /// it has none, or an older version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        assistant: Option<bool>,
    },
    /// A chat on the sender with the receiver's assistant (see [`hubba_core::chat`]).
    /// `chat` is the sender's number for it. Only accepted from devices that may.
    AssistantAsk {
        chat: u64,
        ask: hubba_core::chat::Ask,
    },
    /// What the sender's assistant says in a chat on the receiver. No `event`: it stopped.
    AssistantSay {
        chat: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event: Option<hubba_core::chat::Event>,
    },
    /// Mouse and keyboard events to replay here, from a paired device whose mouse just
    /// crossed onto our screen. Only accepted from devices we let control us (and only
    /// those get our `screen` above).
    Input {
        ev: Vec<InputEv>,
    },
    /// "Open this web link in your browser" (http/https only). Answered with
    /// [`Msg::CommandResult`] using the same `id`. Only accepted from paired devices, and
    /// only if the receiver allows it.
    OpenLink {
        id: u64,
        url: String,
    },
    /// This device's battery, or `None` when it has none (a desktop). Sent to paired
    /// devices when a link comes up and whenever the level or charging changes.
    Battery {
        battery: Option<crate::battery::Battery>,
    },
    /// Whether the sender lets the receiver browse its shared folders (see `browse`).
    /// Sent to each paired device on its own, since it is allowed per device: when a
    /// link comes up, at pairing, and whenever it changes.
    Files {
        browse: bool,
        /// It also lets the receiver add files to its folders ([`Msg::FileOffer`]'s
        /// `dest`). Copies only: nothing there is ever overwritten or removed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        add: bool,
    },
    /// "What's in this folder?" `path` is relative, `/`-separated: "" for the shared
    /// folders themselves, "Documents/Work" inside one. Or a path as typed on that
    /// device ("/home/deck/Videos", "C:\Users", "~/Videos"); the answer's `path` then
    /// says where that is. Answered with
    /// [`Msg::Listing`] (same `id`). Only answered for paired devices that are allowed.
    Browse {
        id: u64,
        path: String,
    },
    /// The answer to [`Msg::Browse`]: what's in `path`, or why it can't be shown.
    Listing {
        id: u64,
        path: String,
        #[serde(default)]
        entries: Vec<crate::browse::Entry>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        error: String,
        /// There was more than fits in one listing.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,

        /// `path` as written on the device ("/home/deck/Videos"), for the address bar.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        location: String,
    },
    /// "Send me the file at `path`" (as in [`Msg::Browse`]). Answered with
    /// [`Msg::CommandResult`] (same `id`); the file then comes as an ordinary transfer.
    Fetch {
        id: u64,
        path: String,
    },
    /// Where all the devices' screens sit (see `desk`): the sender's whole desk, sent
    /// to paired devices when a link comes up (before [`Msg::Commands`]), at pairing,
    /// and whenever it changes. The receiver merges it and passes on what was new.
    Desk {
        desk: crate::desk::Desk,
    },
    /// "Please send me your synced documents again" (sent when sync with a device is
    /// switched back on, since what it sent while sync was off was ignored).
    SyncRequest,
    Ping,
    Pong,
    /// Anything a newer version sends that we don't know.
    #[serde(other)]
    Unknown,
}

/// A device the person said is lost or stolen (see [`Msg::Forgotten`]).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ForgottenDevice {
    /// Its fingerprint.
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// When it was forgotten (seconds since 1970). A pairing made after this wins.
    #[serde(default)]
    pub at: i64,
}

/// A screen that paired devices can move the mouse on: the whole desktop, in pixels.
/// [`InputEv::Move`] positions are inside it, with (0, 0) the top-left corner.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub w: u32,
    pub h: u32,
}

/// One mouse or keyboard event (see [`Msg::Input`]).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum InputEv {
    /// The pointer is now at (x, y) on the receiver's [`Screen`].
    Move { x: i32, y: i32 },
    /// `b`: 1 left, 2 right, 3 middle, 4 back, 5 forward.
    Button { b: u8, down: bool },
    /// Scrolling, 120 per wheel notch. `dy` > 0 scrolls up, `dx` > 0 scrolls right.
    Wheel { dx: i32, dy: i32 },
    /// A key, as a Linux evdev key code (the same on every OS here: the receiver
    /// translates it). `down` again while held is the keyboard's auto-repeat.
    Key { code: u16, down: bool },
    /// The mouse went back to the sender: let go of every key and button still held.
    Leave,
    /// Anything a newer version sends that we don't know.
    #[serde(other)]
    Unknown,
}

/// A script as other devices see it: a button label, never the command itself.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ScriptInfo {
    pub id: String,
    pub name: String,
}

/// One decoded frame.
#[derive(Debug, PartialEq)]
pub enum Frame {
    Msg(Msg),
    Chunk { id: u64, data: Vec<u8> },
}

/// The 4-byte length in front of a frame. A length that doesn't fit (never happens:
/// frames are at most MAX_FRAME) becomes u32::MAX, which the receiver rejects, instead
/// of silently wrapping into a wrong length.
fn frame_len(n: usize) -> [u8; 4] {
    u32::try_from(n).unwrap_or(u32::MAX).to_be_bytes()
}

pub fn encode_msg(msg: &Msg) -> Vec<u8> {
    let json = hubba_core::serde_json::to_vec(msg).unwrap_or_default();
    let mut out = Vec::with_capacity(json.len() + 5);
    out.extend_from_slice(&frame_len(json.len() + 1));
    out.push(KIND_MSG);
    out.extend_from_slice(&json);
    out
}

pub fn encode_chunk(id: u64, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 13);
    out.extend_from_slice(&frame_len(data.len() + 9));
    out.push(KIND_CHUNK);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(data);
    out
}

/// Whether an older hubba can take this document as one [`Msg::SyncDoc`]. A frame bigger
/// than [`MAX_FRAME`] would end its connection, again and again, so what text grows by
/// inside JSON counts too.
pub fn fits_sync_doc(doc: &str, data: &str) -> bool {
    let grows = |b: u8| match b {
        b'"' | b'\\' => 1,
        0..0x20 => 5,
        _ => 0,
    };
    data.len() <= MAX_SYNC_DOC
        && data.len() + data.bytes().map(grows).sum::<usize>() + doc.len() + 100 <= MAX_FRAME
}

/// Length of the frame at the front of `buf` (without the length itself), once it is in.
pub fn next_len(buf: &[u8]) -> Option<usize> {
    let len = buf.first_chunk::<4>()?;
    Some(u32::from_be_bytes(*len) as usize)
}

/// Take one complete frame off the front of `buf`, if there is one. `max`: the largest
/// one to accept ([`MAX_FRAME`], or [`MAX_STRANGER_FRAME`] from strangers).
pub fn next_frame(buf: &mut Vec<u8>, max: usize) -> Result<Option<Frame>, String> {
    let Some(len) = next_len(buf) else {
        return Ok(None);
    };
    if len == 0 || len > max {
        return Err(format!("bad frame length {len}"));
    }
    if buf.len() < 4 + len {
        return Ok(None);
    }
    let body: Vec<u8> = buf.drain(..4 + len).skip(4).collect();
    match body[0] {
        KIND_MSG => {
            // A message we can't parse at all is skipped rather than killing the link.
            let msg = hubba_core::serde_json::from_slice(&body[1..]).unwrap_or(Msg::Unknown);
            Ok(Some(Frame::Msg(msg)))
        }
        KIND_CHUNK if body.len() >= 9 => {
            let mut id = [0u8; 8];
            id.copy_from_slice(&body[1..9]);
            Ok(Some(Frame::Chunk {
                id: u64::from_be_bytes(id),
                data: body[9..].to_vec(),
            }))
        }
        k => Err(format!("unknown frame kind {k}")),
    }
}

/// Device names come from the network: keep them short and printable.
pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    let n = n.trim();
    if n.is_empty() {
        "Unnamed device".into()
    } else {
        n.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_roundtrip_and_split() {
        let mut buf = encode_msg(&Msg::Clipboard {
            text: "hej".into(),
            at_ms: 5,
            manual: false,
            follow: false,
        });
        buf.extend(encode_chunk(7, b"abc"));
        // Feed it one byte at a time, like a slow network.
        let mut partial = Vec::new();
        let mut got = Vec::new();
        for b in buf {
            partial.push(b);
            while let Some(f) = next_frame(&mut partial, MAX_FRAME).unwrap() {
                got.push(f);
            }
        }
        assert_eq!(
            got,
            vec![
                Frame::Msg(Msg::Clipboard {
                    text: "hej".into(),
                    at_ms: 5,
                    manual: false,
                    follow: false,
                }),
                Frame::Chunk {
                    id: 7,
                    data: b"abc".to_vec()
                }
            ]
        );
    }

    #[test]
    fn versions_and_builds() {
        assert_eq!(build_of("0.2.6"), Some(6));
        assert_eq!(build_of("0.2.0-dev"), None);
        assert_eq!(build_of("0.1.0"), Some(0));
        assert!(app_version().starts_with(&format!(
            "{}.",
            env!("CARGO_PKG_VERSION").rsplit_once('.').unwrap().0
        )));
    }

    #[test]
    fn pairing_messages_work_with_older_versions() {
        // How versions before the safer pairing code saw these messages.
        #[derive(Deserialize, Debug, PartialEq)]
        #[serde(tag = "t", rename_all = "snake_case")]
        enum Old {
            Hello {
                name: String,
            },
            PairRequest,
            PairAccept,
            PairReject,
            #[serde(other)]
            Unknown,
        }
        let old = |m: &Msg| -> Old {
            hubba_core::serde_json::from_slice(&hubba_core::serde_json::to_vec(m).unwrap()).unwrap()
        };
        // A new request is still a request to them (they then tell their user, and
        // we see that they can't do the new pairing)...
        let req = Msg::PairRequest {
            commit: Some("ab".repeat(32)),
        };
        assert_eq!(old(&req), Old::PairRequest);
        assert_eq!(old(&Msg::PairAccept), Old::PairAccept);
        assert_eq!(old(&Msg::PairReject { later: true }), Old::PairReject);
        let hello = Msg::Hello {
            name: "Laptop".into(),
            proto: 1,
            app: "0.2.26".into(),
            port: Some(41822),
            docs: true,
        };
        let name = "Laptop".to_owned();
        assert_eq!(old(&hello), Old::Hello { name });
        // ...and the new messages are ignored.
        let nonce = Msg::PairNonce {
            nonce: "cd".repeat(32),
        };
        assert_eq!(old(&nonce), Old::Unknown);
        let lost = Msg::Forgotten {
            devices: vec![ForgottenDevice {
                id: "ef".repeat(32),
                name: "Laptop".into(),
                at: 5,
            }],
        };
        assert_eq!(old(&lost), Old::Unknown);
        // An old request reads as one without a commitment.
        let back: Msg = hubba_core::serde_json::from_slice(br#"{"t":"pair_request"}"#).unwrap();
        assert_eq!(back, Msg::PairRequest { commit: None });
        let back: Msg = hubba_core::serde_json::from_slice(br#"{"t":"pair_reject"}"#).unwrap();
        assert_eq!(back, Msg::PairReject { later: false });
        let back: Msg = hubba_core::serde_json::from_slice(
            br#"{"t":"hello","name":"Laptop","proto":1,"app":"0.2.24"}"#,
        )
        .unwrap();
        assert!(matches!(
            back,
            Msg::Hello {
                port: None,
                docs: false,
                ..
            }
        ));
        for m in [req, nonce, lost] {
            let json = hubba_core::serde_json::to_vec(&m).unwrap();
            assert_eq!(hubba_core::serde_json::from_slice::<Msg>(&json).unwrap(), m);
        }
    }

    #[test]
    fn unknown_messages_are_tolerated() {
        let json = br#"{"t":"sync_tasks","data":1}"#;
        let mut buf = frame_len(json.len() + 1).to_vec();
        buf.push(0);
        buf.extend_from_slice(json);
        assert_eq!(
            next_frame(&mut buf, MAX_FRAME).unwrap(),
            Some(Frame::Msg(Msg::Unknown))
        );
    }

    #[test]
    #[cfg_attr(miri, ignore)] // megabytes of text: far too slow in the interpreter
    fn an_older_hubba_never_gets_a_frame_it_rejects() {
        let frame = |data: &str| {
            encode_msg(&Msg::SyncDoc {
                doc: "tasks".into(),
                data: data.into(),
            })
            .len()
        };
        // Nearly every character of these doubles or worse inside JSON.
        for (text, fits) in [("a", true), ("\"", false), ("\\n", false), ("\u{1}", false)] {
            let data = text.repeat(MAX_SYNC_DOC / text.len());
            assert_eq!(fits_sync_doc("tasks", &data), fits, "{text:?}");
            assert_eq!(frame(&data) - 4 <= MAX_FRAME, fits, "{text:?}");
        }
        assert!(!fits_sync_doc("tasks", &"a".repeat(MAX_SYNC_DOC + 1)));
        // Right at the edge.
        let quotes = |n: usize| "\"".repeat(n) + &"a".repeat(MAX_SYNC_DOC - n);
        let n = MAX_FRAME - MAX_SYNC_DOC - 105;
        assert!(fits_sync_doc("tasks", &quotes(n)) && !fits_sync_doc("tasks", &quotes(n + 1)));
        assert!(frame(&quotes(n)) - 4 <= MAX_FRAME);
    }

    #[test]
    fn battery_message_roundtrip() {
        use crate::battery::Battery;
        for battery in [
            Some(Battery {
                percent: 42,
                charging: true,
            }),
            None,
        ] {
            let mut buf = encode_msg(&Msg::Battery { battery });
            assert_eq!(
                next_frame(&mut buf, MAX_FRAME).unwrap(),
                Some(Frame::Msg(Msg::Battery { battery }))
            );
        }
        let json = br#"{"t":"battery","battery":{"percent":7,"charging":false}}"#;
        assert_eq!(
            hubba_core::serde_json::from_slice::<Msg>(json).unwrap(),
            Msg::Battery {
                battery: Some(Battery {
                    percent: 7,
                    charging: false
                })
            }
        );
    }

    #[test]
    fn huge_frames_are_rejected() {
        let mut buf = u32::MAX.to_be_bytes().to_vec();
        buf.push(0);
        assert!(next_frame(&mut buf, MAX_FRAME).is_err());
        // From a stranger much less is too much already, as soon as its length is in.
        let mut start = frame_len(MAX_STRANGER_FRAME + 1).to_vec();
        assert!(next_frame(&mut start, MAX_STRANGER_FRAME).is_err());
        assert_eq!(next_frame(&mut start, MAX_FRAME).unwrap(), None);
    }

    #[test]
    fn announce_validation() {
        let a = Announce {
            hubba: 1,
            id: "ab".repeat(32),
            name: "Laptop\n".into(),
            port: 41821,
        };
        let back = Announce::parse(&a.to_bytes()).unwrap();
        assert_eq!(back.name, "Laptop");
        assert!(Announce::parse(b"{\"hubba\":1,\"id\":\"x\",\"name\":\"a\",\"port\":1}").is_none());
        assert!(Announce::parse(b"garbage").is_none());
    }

    #[test]
    fn browse_messages_roundtrip() {
        use crate::browse::Entry;
        for msg in [
            Msg::Files {
                browse: true,
                add: true,
            },
            Msg::FileOffer {
                id: 1,
                name: "a.txt".into(),
                size: 3,
                modified_ms: 0,
                dest: Some("Home/Documents".into()),
            },
            Msg::Browse {
                id: 3,
                path: "Docs/Work".into(),
            },
            Msg::Listing {
                id: 3,
                path: "Docs".into(),
                entries: vec![
                    Entry {
                        name: "Work".into(),
                        dir: true,
                        size: 0,
                        modified: 9,
                    },
                    Entry {
                        name: "a.txt".into(),
                        dir: false,
                        size: 5,
                        modified: 10,
                    },
                ],
                error: String::new(),
                truncated: false,
                location: "/home/me/Docs".into(),
            },
            Msg::Fetch {
                id: 4,
                path: "Docs/a.txt".into(),
            },
        ] {
            let mut buf = encode_msg(&msg);
            assert_eq!(
                next_frame(&mut buf, MAX_FRAME).unwrap(),
                Some(Frame::Msg(msg))
            );
        }
        // From an older version (nothing about adding files): adding is off.
        assert_eq!(
            hubba_core::serde_json::from_str::<Msg>(r#"{"t":"files","browse":true}"#).unwrap(),
            Msg::Files {
                browse: true,
                add: false
            }
        );
    }

    /// A listing that is as big as allowed still fits in one frame. Building and encoding
    /// 5000 long names takes hours under Miri, so it only runs in normal tests.
    #[test]
    #[cfg_attr(miri, ignore)] // far too slow in the interpreter
    fn biggest_listing_fits_in_one_frame() {
        use crate::browse::Entry;
        let entries = (0..crate::browse::MAX_ENTRIES)
            .map(|i| Entry {
                name: format!("{i:0>255}"),
                dir: false,
                size: u64::MAX,
                modified: i64::MAX,
            })
            .collect();
        let big = encode_msg(&Msg::Listing {
            id: u64::MAX,
            path: "x".repeat(crate::browse::MAX_PATH),
            entries,
            error: String::new(),
            truncated: true,
            location: "x".repeat(crate::browse::MAX_PATH),
        });
        assert!(big.len() <= MAX_FRAME, "{} bytes", big.len());
    }
}
