//! Connections that stay open (WebSocket), to hear at once when something happens: a lamp
//! that was switched, a message that came. For everything else, [`crate::http`] is simpler.
//!
//! The hosts are the same as for requests ([`crate::Info::net`]), and the user allows each
//! one once. `ws://` is to `wss://` what `http://` is to `https://`: not encrypted, and
//! asked about separately. For a server of the user's own, declare a [`crate::Login`]: hubba
//! then says the key first, before anything of yours.
//!
//! ```ignore
//! // in refresh(): keep one connection open
//! if self.live.is_none() && now_ms() > self.try_again {
//!     self.live = Some(ws::connect("login:home/api/websocket"));
//! }
//! // at the start of ui() and refresh(): take in what came (hubba redraws your page when
//! // something does)
//! while let Some(event) = self.live.as_ref().and_then(|l| l.next()) {
//!     match event {
//!         ws::Event::Message(text) => self.heard(&text),
//!         ws::Event::Closed(why) => {
//!             self.live = None;
//!             self.error = Some(why.message);
//!             self.try_again = now_ms() + 10_000;
//!         }
//!     }
//! }
//! ```
//!
//! What you send before the connection is there goes out as soon as it is. The connection is
//! closed when you drop the [`Connection`], when the user switches the plugin off and when
//! they take back their yes. Messages that wait for you are kept, so don't leave them long.

use std::cell::Cell;

use serde_json::{json, Value};

use crate::http::{failed, HttpError};
use crate::sys;

/// An open connection. Dropping it closes it.
#[derive(Debug)]
pub struct Connection {
    handle: i64,
    closed: Cell<bool>,
}

/// What happened on a [`Connection`].
#[derive(Clone, Debug)]
pub enum Event {
    /// The other side said this.
    Message(String),
    /// It is over, and why. Comes last and only once.
    Closed(HttpError),
}

/// Open a connection to a `wss://` or `ws://` address, or to `login:<key>/<path>`.
pub fn connect(url: &str) -> Connection {
    connect_with(url, &[])
}

/// The same with headers, e.g. `&[("Authorization", "Bearer …")]`.
pub fn connect_with(url: &str, headers: &[(&str, &str)]) -> Connection {
    let headers: std::collections::BTreeMap<&str, &str> = headers.iter().copied().collect();
    let json = json!({"url": url, "headers": headers});
    Connection {
        handle: sys::ws_open(&serde_json::to_vec(&json).unwrap_or_default()),
        closed: Cell::new(false),
    }
}

impl Connection {
    /// What happened since last time, one thing at a time; `None` when that was all.
    pub fn next(&self) -> Option<Event> {
        self.event(sys::ws_poll(self.handle))
    }

    /// Wait up to `timeout_ms` for the next thing to happen. Use it in tool calls, not in
    /// `ui` (in the window it doesn't wait).
    pub fn wait(&self, timeout_ms: u32) -> Option<Event> {
        self.event(sys::ws_wait(self.handle, i64::from(timeout_ms)))
    }

    fn event(&self, came: Result<Vec<u8>, i32>) -> Option<Event> {
        match came {
            Ok(text) => Some(Event::Message(String::from_utf8_lossy(&text).into_owned())),
            Err(sys::WS_CLOSED) if !self.closed.replace(true) => {
                let why = sys::ws_closed(self.handle).unwrap_or_default();
                let why = serde_json::from_slice(&why).unwrap_or_default();
                Some(Event::Closed(failed(&why).unwrap_or_default()))
            }
            Err(_) => None,
        }
    }

    /// Send text. `false`: it is closed, or too much is waiting to be sent already.
    pub fn send(&self, text: &str) -> bool {
        sys::ws_send(self.handle, text)
    }

    pub fn send_json(&self, value: &Value) -> bool {
        self.send(&value.to_string())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        sys::ws_close(self.handle);
    }
}

#[cfg(test)]
mod tests {
    use super::{connect, Event};

    #[test]
    fn closed_is_said_once() {
        let c = connect("wss://a.com");
        assert!(!c.send("hi"));
        assert!(matches!(c.next(), Some(Event::Closed(e)) if e.message.contains("outside")));
        assert!(c.next().is_none());
    }
}
