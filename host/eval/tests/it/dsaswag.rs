//! `web/lessons/dsa-swag.mimas`. Two-stack sliding-window aggregation.
//! The seeded compile test only steps the first case; this runs the
//! page's `check`s (eval == brute-force fold at every op, ≤ 2 combines
//! per op, the article's first flip) and walks every case through the
//! real frame loop, including the free-play `i`/`o` keys.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::DrawPrim;

fn src() -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons");
    let own = std::fs::read_to_string(format!("{dir}/dsa-swag.lina")).unwrap();
    literate_eval::splice_includes(&own, crate::shipped).unwrap()
}

fn texts(g: &mut Game, keys: &[&str]) -> Vec<String> {
    let evs = keys
        .iter()
        .map(|k| Ev::KeyDown {
            key: Key::from_dom(k),
            player: 0,
        })
        .collect();
    g.feed_and_frame(
        Input {
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        evs,
    )
    .unwrap()
    .iter()
    .filter_map(|p| match p {
        DrawPrim::Text { text, .. } => Some(text.clone()),
        DrawPrim::Prose { markup, .. } => Some(markup.clone()),
        _ => None,
    })
    .collect()
}

fn walk(g: &mut Game, steps: usize) -> Vec<String> {
    let mut all = texts(g, &[]);
    for _ in 0..steps {
        all.extend(texts(g, &[" "]));
    }
    all
}

#[test]
fn page_checks_pass() {
    let report = literate_eval::run_source(&src());
    assert!(
        report.compile_error.is_none(),
        "compile: {}",
        report.compile_error.as_deref().unwrap_or("")
    );
    assert!(
        report.results.len() >= 8,
        "checks missing: {}",
        report.results.len()
    );
    let bad: Vec<String> = report
        .results
        .iter()
        .filter(|r| !r.ok)
        .map(|r| format!("{}: {} {:?}", r.check.name, r.message, r.fx))
        .collect();
    assert!(bad.is_empty(), "checks failed: {bad:#?}");
}

#[test]
fn every_case_flips_and_evaluates() {
    let mut g = Game::compile(&src()).unwrap();
    // sum 1..10 / 4: the first flip builds the article's 4, 3+4, 2+3+4
    let t = walk(&mut g, 40);
    for want in [
        "= 3+4 = 7",
        "= 2+3+4 = 9",
        "eval = combine(cum_aggs.top, values_agg) = combine(9, 5) = 14",
    ] {
        assert!(t.iter().any(|s| s == want), "missing {want:?}: {t:?}");
    }
    assert!(t.iter().any(|s| s.contains("flip all 4 values")), "{t:?}");

    // max: `a` re-traces in place
    texts(&mut g, &["n"]);
    let t = walk(&mut g, 40);
    assert!(t.iter().any(|s| s.starts_with("= max(")), "{t:?}");
    assert!(t.iter().any(|s| s.contains("max has no inverse")), "{t:?}");

    // concat keeps stream order
    texts(&mut g, &["n"]);
    let t = walk(&mut g, 40);
    assert!(t.iter().any(|s| s.contains("= \"lidi\"")), "{t:?}");

    // floats: the naive running sum goes wrong once 1e20 leaves
    texts(&mut g, &["n"]);
    let t = walk(&mut g, 12);
    assert!(
        t.iter().any(|s| s.starts_with("wrong — the window holds")),
        "{t:?}"
    );

    // free play: three pushes seeded, push one more, pop through a flip
    texts(&mut g, &["n"]);
    texts(&mut g, &["i"]);
    let mut t = Vec::new();
    for _ in 0..3 {
        t.extend(texts(&mut g, &["o"]));
    }
    t.extend(walk(&mut g, 20));
    assert!(t.iter().any(|s| s.contains("flip all 4 values")), "{t:?}");
    assert!(t.iter().any(|s| s.contains("over 7 ops")), "{t:?}");
}
