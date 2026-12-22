//! Lets a network thread sleep until there is something to do, instead of looking a few
//! times a second whether there is (T-83).

use std::io;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use polling::{AsRawSource, AsSource, Event, Events, Poller};

/// One thread waits on it; any other can wake it.
pub struct Waiter(Poller);

impl Waiter {
    pub fn new() -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self(Poller::new()?)))
    }

    /// End the wait now, or the next one at once if nobody is waiting yet.
    pub fn wake(&self) {
        let _ = self.0.notify();
    }

    /// Make a socket one that [`Waiter::wait`] can wait for. It must be non-blocking.
    pub fn watch<S: AsSource>(self: &Arc<Self>, socket: S) -> io::Result<Watched<S>>
    where
        for<'a> &'a S: AsRawSource,
    {
        // SAFETY: `Watched` owns the socket, and takes it out of the poller before the
        // socket is closed.
        unsafe { self.0.add(&socket, Event::none(0))? };
        Ok(Watched {
            socket,
            waiter: self.clone(),
        })
    }

    /// Sleep until one of `sockets` has something to read, someone calls
    /// [`Waiter::wake`], or `timeout` has passed (`None`: however long it takes).
    pub fn wait<'a, S: AsSource + 'a>(
        &self,
        sockets: impl IntoIterator<Item = &'a Watched<S>>,
        timeout: Option<Duration>,
    ) {
        // The poller tells about a socket once and then forgets it, so ask every time.
        // One that already has something to read ends the wait at once.
        let asked = sockets
            .into_iter()
            .try_for_each(|s| self.0.modify(&s.socket, Event::readable(0)));
        let waited = asked.and_then(|()| self.0.wait(&mut Events::new(), timeout));
        if waited.is_err_and(|e| e.kind() != io::ErrorKind::Interrupted) {
            // Never spin, whatever is wrong.
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// A socket a [`Waiter`] can wait for.
pub struct Watched<S: AsSource> {
    socket: S,
    waiter: Arc<Waiter>,
}

impl<S: AsSource> Deref for Watched<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.socket
    }
}

impl<S: AsSource> Drop for Watched<S> {
    fn drop(&mut self) {
        let _ = self.waiter.0.delete(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;
    use std::time::Instant;

    #[test]
    fn wakes_for_data_for_a_call_and_when_time_is_up() {
        let long = Some(Duration::from_secs(20));
        let start = Instant::now();
        let w = Waiter::new().unwrap();
        let none: [&Watched<UdpSocket>; 0] = [];

        // Woken before it waits: that isn't lost.
        w.wake();
        w.wait(none, long);
        let other = w.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            other.wake();
        });
        w.wait(none, long);
        t.join().unwrap();

        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        udp.set_nonblocking(true).unwrap();
        let udp = w.watch(udp).unwrap();
        let from = UdpSocket::bind("127.0.0.1:0").unwrap();
        from.send_to(b"hi", udp.local_addr().unwrap()).unwrap();
        // Twice: what isn't read yet still counts.
        w.wait([&udp], long);
        w.wait([&udp], long);
        assert_eq!(udp.recv(&mut [0; 8]).unwrap(), 2);
        assert!(start.elapsed() < Duration::from_secs(10));

        let start = Instant::now();
        w.wait([&udp], Some(Duration::from_millis(60)));
        assert!(start.elapsed() >= Duration::from_millis(50));
    }
}
