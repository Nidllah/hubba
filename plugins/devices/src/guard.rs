//! Limits for devices that aren't paired: anyone on the same network can connect and ask
//! to pair, so what they can cost or bother us with is kept small.
//!
//! - [`AskGuard`]: who may ask to pair right now (T-149). One at a time, and a pause
//!   after a no or after asking too often.
//! - [`Strangers`]: how many connections strangers may hold open (T-150).

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a device can't ask to pair after a no, and how far back asks count.
pub const PAUSE: Duration = Duration::from_secs(600);
/// Times one device may ask within [`PAUSE`] without getting an answer (it gave up, or
/// nobody was at the computer).
const MAX_ASKS: usize = 3;
/// The same for all strangers together. Making up a new id is free, so counting per
/// device isn't enough.
const MAX_ALL_ASKS: usize = 8;
/// After this many no's within [`PAUSE`], nobody may ask until it has passed.
const MAX_NOS: usize = 3;

struct Ask {
    id: String,
    ip: IpAddr,
    at: Instant,
    /// The person said no.
    refused: bool,
}

/// Remembers who asked to pair lately. Only about devices asking *us*: the person can
/// always click Pair here themselves, which also ends that device's pause.
#[derive(Default)]
pub struct AskGuard {
    asks: Vec<Ask>,
}

impl AskGuard {
    /// Device `id` at `ip` asks to pair. True (and counted) if the person should see it.
    pub fn ask(&mut self, id: &str, ip: IpAddr, now: Instant) -> bool {
        self.asks
            .retain(|a| now.saturating_duration_since(a.at) < PAUSE);
        let same = |a: &&Ask| a.id == id || a.ip == ip;
        let paused = self.asks.iter().filter(same).any(|a| a.refused)
            || self.asks.iter().filter(same).count() >= MAX_ASKS
            || self.asks.iter().filter(|a| a.refused).count() >= MAX_NOS
            || self.asks.len() >= MAX_ALL_ASKS;
        if !paused {
            self.asks.push(Ask {
                id: id.to_owned(),
                ip,
                at: now,
                refused: false,
            });
        }
        !paused
    }

    /// The person said no to `id`: its pause starts now.
    pub fn refused(&mut self, id: &str, now: Instant) {
        if let Some(a) = self.asks.iter_mut().rev().find(|a| a.id == id) {
            a.refused = true;
            a.at = now;
        }
    }

    /// The person wants to pair with `id` after all (or just did).
    pub fn forgive(&mut self, id: &str, ip: Option<IpAddr>) {
        self.asks.retain(|a| a.id != id && Some(a.ip) != ip);
    }
}

/// Most connections from strangers (devices that haven't proven they're paired) at once.
pub const MAX_STRANGERS: usize = 8;
/// Most of them from one address.
const MAX_PER_ADDRESS: usize = 4;

/// Counts connections others made to us that haven't proven to be from a paired device.
#[derive(Default)]
pub struct Strangers {
    open: Mutex<HashMap<IpAddr, usize>>,
}

/// One counted connection. Dropping it gives the place back.
pub struct Slot {
    strangers: Arc<Strangers>,
    ip: IpAddr,
}

impl Strangers {
    /// A place for a new connection from `ip`, or `None` when there are too many.
    /// `known`: addresses where paired devices were last reached. Those aren't held up by
    /// strangers filling all the places.
    pub fn enter(self: &Arc<Self>, ip: IpAddr, known: &HashSet<IpAddr>) -> Option<Slot> {
        let mut open = self.open.lock().ok()?;
        let here = open.get(&ip).copied().unwrap_or(0);
        let others: usize = open
            .iter()
            .filter(|(ip, _)| !known.contains(*ip))
            .map(|(_, n)| n)
            .sum();
        if here >= MAX_PER_ADDRESS || (!known.contains(&ip) && others >= MAX_STRANGERS) {
            return None;
        }
        open.insert(ip, here + 1);
        drop(open);
        Some(Slot {
            strangers: self.clone(),
            ip,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let Ok(mut open) = self.strangers.open.lock() else {
            return;
        };
        if let Some(n) = open.get_mut(&self.ip) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                open.remove(&self.ip);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> IpAddr {
        [192, 168, 1, n].into()
    }

    #[test]
    fn a_no_pauses_the_device_even_under_a_new_id() {
        let mut g = AskGuard::default();
        let t = Instant::now();
        assert!(g.ask("a", ip(1), t));
        g.refused("a", t);
        let soon = t + Duration::from_secs(30);
        assert!(!g.ask("a", ip(1), soon), "asked again");
        assert!(!g.ask("a", ip(2), soon), "from another address");
        assert!(!g.ask("b", ip(1), soon), "with a new id");
        assert!(g.ask("c", ip(3), soon), "someone else may still ask");
        assert!(g.ask("a", ip(1), t + PAUSE), "the pause is over");
    }

    #[test]
    fn a_no_counts_from_when_it_was_said() {
        let mut g = AskGuard::default();
        let t = Instant::now();
        assert!(g.ask("a", ip(1), t));
        g.refused("a", t + Duration::from_secs(100));
        assert!(!g.ask("a", ip(1), t + PAUSE));
        assert!(g.ask("a", ip(1), t + PAUSE + Duration::from_secs(100)));
    }

    #[test]
    fn asking_over_and_over_is_paused_too() {
        let mut g = AskGuard::default();
        let t = Instant::now();
        for _ in 0..MAX_ASKS {
            assert!(g.ask("a", ip(1), t));
        }
        assert!(!g.ask("a", ip(1), t));
        // New ids from new addresses run into the total.
        let mut shown = MAX_ASKS;
        for n in 10..200 {
            shown += usize::from(g.ask(&format!("x{n}"), ip(n), t));
        }
        assert_eq!(shown, MAX_ALL_ASKS);
    }

    #[test]
    fn a_few_nos_pause_everyone_until_the_person_pairs() {
        let mut g = AskGuard::default();
        let t = Instant::now();
        for n in 0..3 {
            let id = format!("x{n}");
            assert!(g.ask(&id, ip(n), t));
            g.refused(&id, t);
        }
        assert!(!g.ask("laptop", ip(50), t));
        g.forgive("x1", Some(ip(1)));
        assert!(g.ask("x1", ip(1), t), "clicking Pair here ends its pause");
    }

    #[test]
    fn strangers_get_a_few_places_and_give_them_back() {
        let s = Arc::new(Strangers::default());
        let none = HashSet::new();
        let mut held: Vec<Slot> = (0..MAX_PER_ADDRESS)
            .map(|_| s.enter(ip(1), &none).expect("room"))
            .collect();
        assert!(
            s.enter(ip(1), &none).is_none(),
            "one address can't take all"
        );
        for n in 2.. {
            match s.enter(ip(n), &none) {
                Some(slot) => held.push(slot),
                None => break,
            }
        }
        assert_eq!(held.len(), MAX_STRANGERS);
        // A paired device's address still gets in, and its places aren't the strangers'.
        let known = HashSet::from([ip(99)]);
        let laptop = s.enter(ip(99), &known).expect("known address");
        assert!(s.enter(ip(100), &known).is_none());
        held.pop();
        assert!(s.enter(ip(100), &known).is_some());
        drop((held, laptop));
        assert!(s.open.lock().unwrap().is_empty());
    }
}
