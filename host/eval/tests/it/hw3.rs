//! hw3. The AVL exam. Every `hw3-*` page is a submission to the same
//! `BST` pact in hw3-kit: three correct styles (alice/beth/cleo plus
//! the ta reference) and five failure modes (crash, infinite loop,
//! stale heights, single-rotation-only, no rebalance on remove). This
//! drives each page through run_source's check path (visible and
//! visible+secret) and through the real frame loop, where the exam
//! score plays one op per step until a verdict.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::DrawPrim;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons");

fn own(name: &str) -> String {
    std::fs::read_to_string(format!("{DIR}/{name}.lina")).unwrap()
}

fn src(name: &str) -> String {
    let own = own(name);
    literate_eval::splice_includes(&own, |inc| {
        std::fs::read_to_string(format!("{DIR}/{inc}.lina")).ok()
    })
    .unwrap()
}

fn check_counts(name: &str, extra: &str) -> (usize, usize) {
    let own = own(name) + extra;
    let spliced = literate_eval::splice_includes(&own, |inc| {
        std::fs::read_to_string(format!("{DIR}/{inc}.lina")).ok()
    })
    .unwrap();
    let rep = literate_eval::run_source(&spliced);
    assert!(
        rep.compile_error.is_none(),
        "{name}: compile: {}",
        rep.compile_error.as_deref().unwrap_or("")
    );
    (rep.passed(), rep.failed())
}

/// One arrowright per frame steps the exam score manually.
fn step_key() -> Vec<Ev> {
    vec![Ev::KeyDown {
        key: Key::ArrowRight,
        player: 0,
    }]
}

fn texts(prims: &[DrawPrim]) -> Vec<String> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, .. } => Some(text.clone()),
            DrawPrim::Prose { markup, .. } => Some(markup.clone()),
            _ => None,
        })
        .collect()
}

/// Step the exam until a verdict lands, a frame faults, or the cap
/// hits; return (verdict-or-fault, frames-run).
fn run_exam(name: &str) -> (String, usize) {
    let mut g = Game::compile(&src(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut all = Vec::new();
    for i in 0..140 {
        match g.feed_and_frame(Input::default(), step_key()) {
            Ok(prims) => all.extend(texts(&prims)),
            Err(e) => return (format!("FAULT {e}"), i),
        }
        if let Some(t) = all.iter().find(|t| t.contains("EXAM COMPLETE")) {
            return (t.clone(), i);
        }
    }
    ("STALLED".to_string(), 140)
}

// ——— the check-block half ——————————————————————————————————————————

#[test]
fn correct_trees_pass_visible_and_hidden() {
    for name in ["hw3-ta", "hw3-alice", "hw3-beth", "hw3-cleo"] {
        let (p, f) = check_counts(name, "");
        assert_eq!((p, f), (6, 0), "{name} visible checks");
        let (p, f) = check_counts(name, &format!("\n\n{}", own("hw3-secret")));
        assert_eq!((p, f), (14, 0), "{name} visible+secret checks");
    }
}

#[test]
fn wrong_trees_fail_checks() {
    // (page, visible fails, visible+secret fails)
    let expect = [
        // fix() unwraps a null child, so nothing runs: every visible
        // check fails (6 of 6), and 10 of the 14 with the secret ones
        ("hw3-dan", 6, 10),
        ("hw3-eli", 4, 6),    // the cycle survives until a traversal walks it
        ("hw3-fay", 1, 2),    // stale heights: only the sorted-build shape gate
        ("hw3-gus", 1, 2),    // only c2 — the forced left-right case
        ("hw3-hank", 1, 3),   // only c6 — the remove that must rebalance
    ];
    for (name, vis, sec) in expect {
        let (_p, f) = check_counts(name, "");
        assert_eq!(f, vis, "{name} visible failures");
        let (_p, f) = check_counts(name, &format!("\n\n{}", own("hw3-secret")));
        assert_eq!(f, sec, "{name} visible+secret failures");
    }
}

// ——— the played half ———————————————————————————————————————————————

#[test]
fn correct_trees_finish_the_exam_clean() {
    for name in ["hw3-ta", "hw3-alice", "hw3-beth", "hw3-cleo"] {
        let (v, _ops) = run_exam(name);
        assert!(v.contains("clean run"), "{name}: {v}");
    }
}

#[test]
fn dan_dies_on_the_second_add() {
    let (v, ops) = run_exam("hw3-dan");
    assert!(v.starts_with("FAULT"), "dan: {v}");
    assert!(ops <= 4, "dan survived {} ops", ops);
}

#[test]
fn eli_drones_out_after_the_first_rotation() {
    let (v, ops) = run_exam("hw3-eli");
    assert!(v.starts_with("FAULT"), "eli: {v}");
    assert!(ops >= 3 && ops <= 8, "eli died at op {ops}: {v}");
}

#[test]
fn buggy_trees_finish_with_fail_verdicts() {
    // (page, expected failed-gate count in the verdict text)
    let expect = [("hw3-fay", 7), ("hw3-gus", 8), ("hw3-hank", 2)];
    for (name, want) in expect {
        let (v, _ops) = run_exam(name);
        assert!(
            v.contains(&format!("{want} failed checks")),
            "{name}: expected {want} failed checks, got: {v}"
        );
    }
}
