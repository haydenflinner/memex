//! hw2. The object-oriented linked-list exam. Every `hw2-*` page is a
//! submission to the same `LL` pact in hw2-kit: three correct styles
//! (alice/beth/cleo plus the ta reference) and five failure modes
//! (crash, infinite loop, off-by-one, stale tail, reversed links).
//! This drives each page through run_source's check path (visible
//! and visible+secret) and through the real frame loop, where the
//! exam score plays one op per step until a verdict.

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
/// hits; return (verdict-or-fault, ops-run).
fn run_exam(name: &str) -> (String, usize) {
    let mut g = Game::compile(&src(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut all = Vec::new();
    for i in 0..80 {
        match g.feed_and_frame(Input::default(), step_key()) {
            Ok(prims) => all.extend(texts(&prims)),
            Err(e) => return (format!("FAULT {e}"), i),
        }
        if let Some(t) = all.iter().find(|t| t.contains("EXAM COMPLETE")) {
            return (t.clone(), i);
        }
    }
    ("STALLED".to_string(), 80)
}

// ——— the check-block half ——————————————————————————————————————————

#[test]
fn correct_lists_pass_visible_and_hidden() {
    for name in ["hw2-ta", "hw2-alice", "hw2-beth", "hw2-cleo"] {
        let (p, f) = check_counts(name, "");
        assert_eq!((p, f), (6, 0), "{name} visible checks");
        let (p, f) = check_counts(name, &format!("\n\n{}", own("hw2-secret")));
        assert_eq!((p, f), (14, 0), "{name} visible+secret checks");
    }
}

#[test]
fn wrong_lists_fail_checks() {
    // (page, visible fails, visible+secret fails)
    let expect = [
        ("hw2-dan", 5, 12), // add_back unwraps empty head (one lucky pass
        ("hw2-eli", 3, 5),  // to_list never advances) fuel deaths on every to_list check
        ("hw2-fay", 1, 2),  // off-by-one splice
        ("hw2-gus", 1, 3),  // stale tail: c6 + h2 + h8
        ("hw2-hank", 3, 6), // add_back prepends, list checks all fail
    ];
    for (name, vis, sec) in expect {
        let (_p, f) = check_counts(name, "");
        assert_eq!(f, vis, "{name} visible failures");
        let (_p, f) = check_counts(name, &format!("\n\n{}", own("hw2-secret")));
        assert_eq!(f, sec, "{name} visible+secret failures");
    }
}

// ——— the played half ———————————————————————————————————————————————

#[test]
fn correct_lists_finish_the_exam_clean() {
    for name in ["hw2-ta", "hw2-alice", "hw2-beth", "hw2-cleo"] {
        let (v, _ops) = run_exam(name);
        assert!(v.contains("clean run"), "{name}: {v}");
    }
}

#[test]
fn dan_dies_on_the_first_op() {
    let (v, ops) = run_exam("hw2-dan");
    assert!(v.starts_with("FAULT"), "dan: {v}");
    assert!(ops <= 2, "dan survived {} ops", ops);
}

#[test]
fn eli_drones_out_at_the_first_list_gate() {
    let (v, ops) = run_exam("hw2-eli");
    assert!(v.starts_with("FAULT"), "eli: {v}");
    // op 4 is the first List verify, he lives that long and no longer
    assert!(ops >= 3 && ops <= 8, "eli died at op {ops}: {v}");
}

#[test]
fn buggy_lists_finish_with_fail_verdicts() {
    // (page, expected failed-gate count in the verdict text)
    let expect = [("hw2-fay", 8), ("hw2-gus", 3), ("hw2-hank", 14)];
    for (name, want) in expect {
        let (v, _ops) = run_exam(name);
        assert!(
            v.contains(&format!("{want} failed checks")),
            "{name}: expected {want} failed checks, got: {v}"
        );
    }
}
