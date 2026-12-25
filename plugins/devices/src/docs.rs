//! Plugins' synced data (the whole task board, a picture) on its way over a link.
//!
//! A document goes out compressed and in small pieces, so its size doesn't matter: the
//! mouse, the clipboard and files get their turn in between, and the other side hears from
//! us all the time. On the wire it is [`Msg::DocStart`], then pieces like those of a file
//! (one deflate stream), then [`Msg::DocDone`]. The receiver checks it and answers with
//! [`Msg::DocAnswer`]. A document that is cut off is thrown away and sent again on the next
//! connection.
//!
//! An older hubba only knows [`Msg::SyncDoc`], one message with all of it, which can't be
//! bigger than [`wire::MAX_SYNC_DOC`].

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::Arc;

use flate2::{write::DeflateDecoder, write::DeflateEncoder, Compression};
use hubba_core::sync::hash64;

use crate::wire::{self, Msg};

/// How much of a document is compressed at a time.
const PIECE: usize = 256 * 1024;

struct Doc {
    name: String,
    data: Arc<str>,
    hash: u64,
}

struct Sending {
    id: u64,
    doc: Doc,
    /// Bytes of it that were compressed.
    at: usize,
    zip: DeflateEncoder<Vec<u8>>,
}

/// Documents to send, one at a time.
#[derive(Default)]
pub struct Outgoing {
    waiting: VecDeque<Doc>,
    now: Option<Sending>,
}

impl Outgoing {
    /// Send `data` when it's its turn. It takes the place of an older copy that still
    /// waits. One being sent goes on: on a slow network someone who keeps working would
    /// otherwise start it over and over, and nothing would ever arrive.
    pub fn add(&mut self, name: String, data: Arc<str>, hash: u64) {
        let doc = Doc { name, data, hash };
        match self.waiting.iter_mut().find(|d| d.name == doc.name) {
            Some(old) => *old = doc,
            None => self.waiting.push_back(doc),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_none() && self.waiting.is_empty()
    }

    /// The next bytes to send (whole frames). Empty: nothing yet, or nothing left.
    /// `new_id` gives a number no other transfer on this link has.
    pub fn next(&mut self, new_id: impl FnOnce() -> u64) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut s = if let Some(s) = self.now.take() {
            s
        } else {
            let Some(doc) = self.waiting.pop_front() else {
                return Ok(out);
            };
            let id = new_id();
            out = wire::encode_msg(&Msg::DocStart {
                id,
                doc: doc.name.clone(),
                size: doc.data.len() as u64,
                hash: doc.hash,
            });
            Sending {
                id,
                doc,
                at: 0,
                zip: DeflateEncoder::new(Vec::new(), Compression::fast()),
            }
        };
        let left = &s.doc.data.as_bytes()[s.at..];
        let piece = &left[..left.len().min(PIECE)];
        s.zip.write_all(piece)?;
        s.at += piece.len();
        let last = piece.len() == left.len();
        if last {
            s.zip.try_finish()?;
        }
        let zipped = std::mem::take(s.zip.get_mut());
        if !zipped.is_empty() {
            out.extend(wire::encode_chunk(s.id, &zipped));
        }
        if last {
            out.extend(wire::encode_msg(&Msg::DocDone { id: s.id }));
        } else {
            self.now = Some(s);
        }
        Ok(out)
    }
}

/// Takes what is unpacked, but never more than was announced.
struct Capped {
    data: Vec<u8>,
    size: usize,
}

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.data.len() + bytes.len() > self.size {
            return Err(io::Error::other("more data than announced"));
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A document coming in.
pub struct Incoming {
    pub id: u64,
    pub name: String,
    pub hash: u64,
    unzip: DeflateDecoder<Capped>,
}

impl Incoming {
    /// `None`: it is bigger than anything we take.
    pub fn start(id: u64, name: String, size: u64, hash: u64) -> Option<Self> {
        let size = usize::try_from(size).ok().filter(|n| *n <= wire::MAX_DOC)?;
        let data = Vec::new();
        Some(Self {
            id,
            name,
            hash,
            unzip: DeflateDecoder::new(Capped { data, size }),
        })
    }

    pub fn piece(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.unzip.write_all(bytes)
    }

    /// All pieces are in: the document, if it is exactly what was sent.
    pub fn finish(self) -> io::Result<String> {
        let Capped { data, size } = self.unzip.finish()?;
        if data.len() != size || hash64(&data) != self.hash {
            return Err(io::Error::other("it was damaged on the way"));
        }
        String::from_utf8(data).map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{next_frame, Frame, MAX_FRAME};

    fn add(o: &mut Outgoing, name: &str, data: &str) {
        o.add(name.into(), data.into(), hash64(data.as_bytes()));
    }

    /// Everything `o` sends, as the other side takes it in: (name, document).
    fn receive(o: &mut Outgoing) -> Vec<(String, String)> {
        let (mut buf, mut got, mut now, mut ids) = (Vec::new(), Vec::new(), None, 0);
        while !o.is_empty() {
            buf.extend(
                o.next(|| {
                    ids += 1;
                    ids
                })
                .unwrap(),
            );
            while let Some(f) = next_frame(&mut buf, MAX_FRAME).unwrap() {
                match f {
                    Frame::Msg(Msg::DocStart {
                        id,
                        doc,
                        size,
                        hash,
                    }) => now = Incoming::start(id, doc, size, hash),
                    Frame::Chunk { id, data } => {
                        let d = now.as_mut().unwrap();
                        assert_eq!(d.id, id);
                        assert!(data.len() < 2 * PIECE);
                        d.piece(&data).unwrap();
                    }
                    Frame::Msg(Msg::DocDone { .. }) => {
                        let d = now.take().unwrap();
                        got.push((d.name.clone(), d.finish().unwrap()));
                    }
                    f @ Frame::Msg(_) => panic!("{f:?}"),
                }
            }
        }
        got
    }

    /// Text that hardly gets smaller.
    fn noise(len: usize) -> String {
        let mut x = 1u64;
        (0..len)
            .map(|_| {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                char::from(b' ' + (x >> 33) as u8 % 90)
            })
            .collect()
    }

    #[test]
    fn every_size_arrives_as_it_was() {
        let mut o = Outgoing::default();
        let mut sizes = vec![0, 1, PIECE - 1, PIECE, PIECE + 1];
        if !cfg!(miri) {
            sizes.push(5_000_000);
        }
        for n in sizes {
            for text in [noise(n), "å".repeat(n / 2)] {
                add(&mut o, "tasks", &text);
                assert!(receive(&mut o) == [("tasks".to_owned(), text)], "{n}");
            }
        }
    }

    #[test]
    fn a_newer_copy_takes_the_place_of_one_that_waits() {
        let mut o = Outgoing::default();
        let first = noise(2 * PIECE);
        add(&mut o, "tasks", &first);
        let mut sent = o.next(|| 1).unwrap();
        // Two more changes while it is being sent, and a picture.
        add(&mut o, "tasks", "second");
        add(&mut o, "picture", "png");
        add(&mut o, "tasks", "third");
        assert!(!sent.is_empty());
        while o.now.is_some() {
            sent.extend(o.next(|| 2).unwrap());
        }
        assert!(sent.len() > PIECE, "the first goes out whole");
        let names = |v: &[(&str, &str)]| -> Vec<(String, String)> {
            v.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect()
        };
        assert_eq!(
            receive(&mut o),
            names(&[("tasks", "third"), ("picture", "png")])
        );
    }

    /// A paired device may be taken over: it can't fill the memory, or pass off
    /// something else as the document.
    #[test]
    fn what_was_not_announced_is_refused() {
        let zip = |text: &str| {
            let mut z = DeflateEncoder::new(Vec::new(), Compression::fast());
            z.write_all(text.as_bytes()).unwrap();
            z.finish().unwrap()
        };
        let start = |size: usize, hash| Incoming::start(1, "tasks".into(), size as u64, hash);
        let hash = hash64(b"board");
        assert!(start(wire::MAX_DOC + 1, 0).is_none());
        // Much more than it said.
        let mut d = start(5, hash).unwrap();
        let bomb = zip(&"0".repeat(100_000));
        assert!(d.piece(&bomb).is_err() || d.finish().is_err());
        // Cut off, something else, not compressed at all, not text.
        let mut d = start(5, hash).unwrap();
        d.piece(&zip("board")[..3]).unwrap();
        assert!(d.finish().is_err());
        let mut d = start(5, hash).unwrap();
        d.piece(&zip("b0ard")).unwrap();
        assert!(d.finish().is_err());
        let mut d = start(5, hash).unwrap();
        assert!(d.piece(&[0xff; 100]).is_err() || d.finish().is_err());
        let mut d = start(5, hash).unwrap();
        d.piece(&zip("board")).unwrap();
        assert_eq!(d.finish().unwrap(), "board");
    }
}
