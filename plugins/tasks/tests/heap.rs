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
// (2026-12-08: fill 27 338 / 70.1 MB / 0.46 MB, search 89 152 / 7.3 MB / 0.13 MB,
// list 43 955 / 4.1 MB / 1.1 MB).
#[test]
fn heap_budget() {
    let dir = common::temp_dir("heap");
    let mut p = common::plugin(&dir);
    check(
        "fill",
        &Budget {
            blocks: 28_700,
            bytes: 73_600_000,
            peak: 487_000,
        },
        || common::fill(&mut p),
    );
    check(
        "search",
        &Budget {
            blocks: 93_600,
            bytes: 7_670_000,
            peak: 139_000,
        },
        || {
            std::hint::black_box(common::type_search(&p));
        },
    );
    check(
        "list",
        &Budget {
            blocks: 46_200,
            bytes: 4_280_000,
            peak: 1_170_000,
        },
        || common::list(&mut p),
    );
    drop(p);
    let _ = std::fs::remove_dir_all(dir);
}
