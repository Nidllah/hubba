//! Workloads for hubba's instruction-count benchmarks. CI runs each one under valgrind
//! (`ci/perf/bench.py`), which counts executed instructions: unlike time, that number is
//! the same on every run, so even a 3 % slowdown is visible.
//!
//! `cargo run --release -p hubba-tasks --example bench -- <fill|search|list|draw>`

#[path = "../tests/common/mod.rs"]
mod common;

use hubba_core::egui::{self, pos2, vec2, Event, Rect};
use hubba_core::{fonts, theme, Plugin};

/// Draw the full board: a second of moving the mouse over the cards, after the first frames
/// (which also lay out all text).
fn draw(p: &mut dyn Plugin) {
    let ctx = egui::Context::default();
    let look = theme::THEMES[0];
    fonts::install(&ctx, &look.fonts);
    look.palette(egui::Color32::BLUE, theme::Strength::Medium)
        .apply(&ctx);
    p.refresh();
    for i in 0..60_u8 {
        let step = f32::from(i);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
            time: Some(f64::from(i) / 60.0),
            focused: true,
            events: vec![Event::PointerMoved(pos2(100.0 + step * 6.0, 200.0 + step))],
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| p.ui(ui));
        std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let case = args.next().unwrap_or_default();
    if case == "prepare" {
        // Child process of the others: makes their board, so only the case is counted.
        let dir = args.next().expect("folder");
        common::fill(&mut common::plugin(std::path::Path::new(&dir)));
        return;
    }
    let dir = common::temp_dir(&format!("bench-{case}"));
    match case.as_str() {
        // An agent creates the board: TASKS create_task (+ add_note) calls, each saved.
        "fill" => common::fill(&mut common::plugin(&dir)),
        // Typing "sync login" in the search bar / an agent listing tasks / the
        // board on screen, on a full board.
        "search" | "list" | "draw" => {
            let ok = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("prepare")
                .arg(&dir)
                .status()
                .is_ok_and(|s| s.success());
            assert!(ok, "couldn't prepare the board");
            let mut p = common::plugin(&dir);
            match case.as_str() {
                "search" => drop(std::hint::black_box(common::type_search(&p))),
                "list" => common::list(&mut p),
                _ => draw(&mut p),
            }
        }
        _ => {
            eprintln!("usage: bench <fill|search|list|draw>");
            std::process::exit(2);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
