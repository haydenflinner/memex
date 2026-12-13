//! Every ```lina block in docs/tour.memex is a complete program a newcomer
//! types in by hand. Each must compile, run with keys held, and pass
//! its own `where` checks. Keeps the tour honest as the language moves.

use literate_eval::game::{Game, Input, Key};
use literate_eval::run_source;

fn blocks() -> Vec<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/tour.memex");
    let doc = std::fs::read_to_string(path).unwrap();
    doc.split("```lina\n")
        .skip(1)
        .map(|rest| rest.split("\n```").next().unwrap().to_string())
        .collect()
}

#[test]
fn tour_programs_compile_run_and_check() {
    let progs = blocks();
    assert!(
        progs.len() >= 3,
        "expected the tour's step programs, found {}",
        progs.len()
    );
    let mut games = 0;
    for (i, src) in progs.iter().enumerate() {
        let report = run_source(src);
        assert!(report.ok(), "tour block {i}: {}", report.summary());

        // The introductory overlap example finishes after its checks.
        if !src.contains("game::yield_frame()") {
            continue;
        }
        games += 1;
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("tour block {i}: {e}"));
        let held = Input {
            held: vec![Key::ArrowRight],
            dt: 1.0 / 60.0,
            ..Default::default()
        };
        for _ in 0..600 {
            g.feed_and_frame(held.clone(), vec![])
                .unwrap_or_else(|e| panic!("tour block {i}: {e}"));
        }
        assert!(!g.finished, "tour block {i} ended early");
    }
    assert!(games >= 3, "expected three interactive examples");
}
