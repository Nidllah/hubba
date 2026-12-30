//! Heap budget: how many allocations and how much memory the main tasks workloads need,
//! counted exactly with dhat. Fails when a change makes them heavier than the limits
//! below (the numbers are the same on every run, so the margins can be small).
//!
//! Linux only: the counts differ a little per OS (file system code), and one OS is
//! enough to catch a regression. Raise a limit only on purpose, with the reason in the
//! pull request.

#![cfg(target_os = "linux")]

mod common;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Limits for one workload.
struct Budget {
    /// Number of allocations.
    blocks: u64,
    /// Bytes allocated in total (also counts memory that was freed again).
    bytes: u64,
    /// Most memory in use at one moment.
    peak: u64,
}

fn check(name: &str, budget: &Budget, run: impl FnOnce()) {
    let _profiler = dhat::Profiler::builder().testing().build();
    run();
    let s = dhat::HeapStats::get();
    println!(
        "{name}: {} allocations, {} bytes in total, peak {} bytes",
        s.total_blocks, s.total_bytes, s.max_bytes
    );
    let over = |what, got: u64, max: u64| {
        assert!(
            got <= max,
            "{name}: {what} {got} is over the budget of {max} (see tests/heap.rs)"
        );
    };
    over("allocations", s.total_blocks, budget.blocks);
    over("bytes allocated", s.total_bytes, budget.bytes);
    over("peak bytes", s.max_bytes as u64, budget.peak);
}

// One test: dhat can only watch one thing at a time. Limits = measured + ~5 %
// (2026-12-08: fill 27 338 / 70.1 MB / 0.46 MB, list 43 955 / 4.1 MB / 1.1 MB.
// 2026-12-09, T-85 search index: search 89 152 / 7.3 MB / 0.13 MB -> 8 274 / 0.57 MB /
// 0.21 MB: the prepared index (~80 KB for 300 tasks) now stays between keystrokes;
// list -> 32 012 / 3.3 MB / 0.98 MB.
// 2026-12-14, T-158 task keys per board: every task has two more fields (its key and its
// old keys, 48 bytes), fill peak 0.46 -> 0.49 MB.
// 2026-12-24, T-196 + T-204: a note on a task still in To do is answered with a reminder
// (5 allocations each), and every save takes the file lock (1 each), fill -> 28 970.
// 2026-12-24, T-199 steps: every task has room for a list of steps (24 bytes), fill peak
// 0.50 -> 0.52 MB.
// 2026-12-28, T-237 short notes: room for one more list (24 bytes a task), and the notes in
// an answer are numbered (4 allocations each), fill -> 30 166, peak 0.535 -> 0.548 MB.
// 2026-12-30, T-248: the search knows every task's number by itself, to put the one typed
// first (one short text a task), search -> 0.226 MB.)
#[test]
fn heap_budget() {
    let dir = common::temp_dir("heap");
    let mut p = common::plugin(&dir);
    check(
        "fill",
        &Budget {
            blocks: 31_700,
            bytes: 73_600_000,
            peak: 575_000,
        },
        || common::fill(&mut p),
    );
    check(
        "search",
        &Budget {
            blocks: 8_700,
            bytes: 600_000,
            peak: 237_000,
        },
        || {
            std::hint::black_box(common::type_search(&p));
        },
    );
    check(
        "list",
        &Budget {
            blocks: 33_600,
            bytes: 3_470_000,
            peak: 1_040_000,
        },
        || common::list(&mut p),
    );
    drop(p);
    let _ = std::fs::remove_dir_all(dir);
}
