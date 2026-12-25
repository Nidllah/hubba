//! How much a plugin may use: memory, work per call, files, and text it hands over.
//!
//! wasmi's "fuel" counts the plugin's own instructions. What hubba does *for* it (save a
//! file, lay out text) costs far more than the one instruction that asked, so every import
//! charges fuel for its work as well ([`charge`]). Otherwise a plugin could freeze the
//! window from inside its limit. `tests/attacks.rs` tries all of this.

use std::time::Duration;

use wasmi::errors::LimiterError;
use wasmi::{Caller, ResourceLimiter, TrapCode};

use crate::runtime::{Host, Res};

/// Most memory one plugin may use, all its memories together.
const MEMORY: usize = 256 << 20;
/// Most entries in its tables (function pointers), all together.
const TABLE_ENTRIES: usize = 1 << 20;

/// Largest plugin file.
pub const PLUGIN_FILE: u64 = 32 << 20;

/// Largest request body or file handed over in one go.
pub const DATA: usize = 16 << 20;
/// Largest answer to one of hubba's requests. Read into a tree, JSON takes up to 40
/// times its size.
pub const ANSWER: usize = 8 << 20;
/// Text in one widget; what is longer is cut.
pub const WIDGET_TEXT: usize = 100_000;
/// Text in one text field.
pub const FIELD_TEXT: usize = 1 << 20;
/// A plugin's own name for where on its page it is.
pub const LOCATION: usize = 4096;
/// One log line; what is longer is cut.
pub const LOG_LINE: usize = 2000;
/// Log lines per call; the rest are dropped.
pub const LOG_LINES: u32 = 100;

/// Files one plugin may keep, and their size together.
pub const FILES: usize = 256;
pub const FILES_TOTAL: u64 = 64 << 20;
/// Files of its own it couldn't read, kept beside the new ones: so many, and together no
/// more than [`FILES_TOTAL`]. Past that they are only among the old versions in `.history/`.
pub const SET_ASIDE: usize = 20;

/// Work allowed per call, in fuel (about one per instruction). Calls in the window must
/// stay short so a stuck plugin can't freeze it; tool calls (in `hubba mcp`) may take
/// longer.
pub const FUEL_WINDOW: u64 = 300_000_000;
pub const FUEL_TOOL: u64 = 5_000_000_000;

/// Longest one call may wait for others who are saving the same files, all its waiting
/// together. More than [`FUEL_WINDOW`] takes, which is the longest a plugin can hold one.
pub const TURN_WAIT_WINDOW: Duration = Duration::from_secs(2);
pub const TURN_WAIT_TOOL: Duration = Duration::from_secs(5);

/// Fuel for what hubba does when a plugin calls an import, from measured times.
pub mod cost {
    /// Copying bytes in and out: eight for one.
    pub const COPY: u64 = 8;
    pub const LOG: u64 = 2_000;
    /// Looking at a file's time stamp.
    pub const FILE_CHECK: u64 = 5_000;
    /// Keeping others from saving a file.
    pub const FILE_HOLD: u64 = 20_000;
    /// Writing a file (and its old version aside).
    pub const FILE_WRITE: u64 = 100_000;
    pub const REQUEST: u64 = 50_000;
    pub const POLL: u64 = 500;
    /// Handing one message to an open connection.
    pub const SEND: u64 = 10_000;
    pub const WIDGET: u64 = 1_500;
    /// Laying out one byte of text.
    pub const TEXT: u64 = 20;
}

/// Take `fuel` for work hubba is about to do for the plugin; stops it when there isn't
/// enough left.
pub fn charge(c: &mut Caller<'_, Host>, fuel: u64) -> Res<()> {
    let left = c.get_fuel()?;
    if left < fuel {
        c.set_fuel(0)?;
        return Err(TrapCode::OutOfFuel.into());
    }
    c.set_fuel(left - fuel)
}

/// `n` as fuel.
pub fn units(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX / 1024)
}

/// Counts all of a plugin's memories and tables together (wasmi's own limits are for each
/// of them, and a plugin can have many). Remembers when it said no: Rust code that can't get
/// memory aborts with a plain "unreachable", and the user should hear the real reason.
#[derive(Default)]
pub struct Limits {
    memory: usize,
    table_entries: usize,
    pub hit: bool,
}

impl Limits {
    fn grow(&mut self, used: fn(&mut Self) -> &mut usize, by: usize, most: usize) -> bool {
        let used = used(self);
        let ok = used.checked_add(by).filter(|n| *n <= most);
        match ok {
            Some(n) => *used = n,
            None => self.hit = true,
        }
        ok.is_some()
    }
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, LimiterError> {
        Ok(self.grow(|l| &mut l.memory, desired.saturating_sub(current), MEMORY))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, LimiterError> {
        let by = desired.saturating_sub(current);
        Ok(self.grow(|l| &mut l.table_entries, by, TABLE_ENTRIES))
    }

    fn instances(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        100
    }

    fn memories(&self) -> usize {
        16
    }
}
