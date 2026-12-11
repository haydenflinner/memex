//! `web/lessons/malbolge.mimas`. The Malbolge machine page. The
//! seeded compile test only steps three frames; this runs the machine
//! to its `v` halt so the ternary semantics stay honest: Scheffer's
//! famous program must print "Hello World!" in 39 instructions, and
//! the page's own `check` lines must pass under run_source.

use literate_eval::game::{Game, Input};
use literate_eval::DrawPrim;

fn src() -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../web");
    let own = std::fs::read_to_string(format!("{root}/lessons/malbolge.lina")).unwrap();
    // `use "game-kit";` splices like the host's compileSourceFor.
    literate_eval::splice_includes(&own, |inc| {
        ["games", "lessons", "mel"]
            .into_iter()
            .find_map(|d| std::fs::read_to_string(format!("{root}/{d}/{inc}.lina")).ok())
    })
    .unwrap()
}

fn texts(g: &mut Game) -> Vec<String> {
    g.feed_and_frame(
        Input {
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        vec![],
    )
    .unwrap()
    .iter()
    .filter_map(|p| match p {
        DrawPrim::Text { text, .. } => Some(text.clone()),
        _ => None,
    })
    .collect()
}

#[test]
fn hello_world_halts_with_the_famous_output() {
    let mut g = Game::compile(&src()).unwrap();
    let mut all = Vec::new();
    let mut halted = false;
    for _ in 0..120 {
        let t = texts(&mut g);
        halted = t.iter().any(|s| s.contains("halted"));
        all.extend(t);
        if halted {
            break;
        }
    }
    assert!(halted, "the machine never halted: {all:?}");
    assert!(
        all.contains(&"Hello World!".to_string()),
        "stdout never printed Hello World!: {all:?}"
    );
    assert!(
        all.iter().any(|s| s.contains("'v' — end of program")),
        "halt reason missing: {all:?}"
    );
}

#[test]
fn where_checks_prove_the_machine() {
    let report = literate_eval::run_source(&src());
    assert!(
        report.compile_error.is_none(),
        "compile: {}",
        report.compile_error.as_deref().unwrap_or("")
    );
    assert!(!report.results.is_empty(), "no checks ran");
    for r in &report.results {
        assert!(r.ok, "check failed: {}", r.message);
    }
}
