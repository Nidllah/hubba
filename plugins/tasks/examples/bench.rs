//! Workloads for hubba's instruction-count benchmarks. CI runs each one under valgrind
//! (`ci/perf/bench.py`), which counts executed instructions: unlike time, that number is
//! the same on every run, so even a 3 % slowdown is visible.
//!
//! `cargo run --release -p hubba-tasks --example bench -- <fill|search|list>`

#[path = "../tests/common/mod.rs"]
mod common;

fn main() {
    let mut args = std::env::args().skip(1);
    let case = args.next().unwrap_or_default();
    if case == "prepare" {
        // Child process of `search`/`list`: makes their board, so only the case is counted.
        let dir = args.next().expect("folder");
        common::fill(&mut common::plugin(std::path::Path::new(&dir)));
        return;
    }
    let dir = common::temp_dir(&format!("bench-{case}"));
    match case.as_str() {
        // An agent creates the board: TASKS create_task (+ add_note) calls, each saved.
        "fill" => common::fill(&mut common::plugin(&dir)),
        // Typing "sync login" in the search bar / an agent listing tasks, on a full board.
        "search" | "list" => {
            let ok = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("prepare")
                .arg(&dir)
                .status()
                .is_ok_and(|s| s.success());
            assert!(ok, "couldn't prepare the board");
            let mut p = common::plugin(&dir);
            if case == "search" {
                std::hint::black_box(common::type_search(&p));
            } else {
                common::list(&mut p);
            }
        }
        _ => {
            eprintln!("usage: bench <fill|search|list>");
            std::process::exit(2);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
