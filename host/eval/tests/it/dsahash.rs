//! `web/lessons/dsa-hash.mimas`. The dictionary lesson. The seeded
//! compile test only steps the first case; this walks all four end to
//! end so the key/value semantics stay honest: entries are (name, age)
//! pairs, re-setting a key replaces its value in place, a get returns
//! the value on a hit and null on a miss. A map, not a hash set.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::DrawPrim;

const DT: f64 = 1.0 / 60.0;

fn hash_game() -> Game {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons");
    let src = std::fs::read_to_string(format!("{dir}/dsa-hash.lina")).unwrap();
    let src = literate_eval::splice_includes(&src, crate::shipped).unwrap();
    Game::compile(&src).unwrap()
}

fn input() -> Input {
    Input {
        dt: DT,
        ..Default::default()
    }
}

/// Text prims plus prose markup (captions typeset via `game::prose`,
/// escaped, so `a[2]` arrives as `a\[2\]` in the markup).
fn text_prims(g: &mut Game, evs: Vec<Ev>) -> Vec<String> {
    g.feed_and_frame(input(), evs)
        .unwrap()
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, .. } => Some(text.clone()),
            DrawPrim::Prose { markup, .. } => Some(markup.clone()),
            _ => None,
        })
        .collect()
}

/// One frame per step for `steps` presses; the union of all text prims
/// seen along the way (captions, node labels, the key in flight).
fn walk(g: &mut Game, steps: usize) -> Vec<String> {
    let mut all = text_prims(g, vec![]);
    for _ in 0..steps {
        all.extend(text_prims(
            g,
            vec![Ev::KeyDown {
                key: Key::Space,
                player: 0,
            }],
        ));
    }
    all
}

fn next_case(g: &mut Game) {
    text_prims(
        g,
        vec![Ev::KeyDown {
            key: Key::N,
            player: 0,
        }],
    );
}

#[test]
fn hash_lesson_teaches_keys_values_update_and_miss() {
    let mut g = hash_game();

    // hash, 'ada' folds char by char: the why and the how are on
    // screen, landing on the bucket the table will use
    let t = walk(&mut g, 12);
    assert!(
        t.iter().any(|s| s.contains("memory is indexed by numbers")),
        "the why of hashing missing: {t:?}"
    );
    assert!(
        t.iter().any(|s| s.contains("(0·31 + 97)")),
        "first fold step should show the arithmetic: {t:?}"
    );
    assert!(
        t.iter()
            .any(|s| s.contains("hash(\"ada\") = 6") && s.contains("deterministic")),
        "final bucket and determinism missing: {t:?}"
    );
    assert!(
        t.contains(&"h = 6".to_string()),
        "running h not drawn: {t:?}"
    );

    // set, eight names spread over eight buckets: the note shows the
    // interface op and the hash, nodes render key and value apart
    next_case(&mut g);
    let t = walk(&mut g, 25);
    assert!(
        t.iter()
            .any(|s| s.contains("set \"ada\" = 36") && s.contains("bucket")),
        "set caption should show the op and its bucket: {t:?}"
    );
    for (k, v) in [("ada", "36"), ("zoe", "6"), ("uma", "31")] {
        assert!(t.contains(&k.to_string()), "key {k} never drawn: {t:?}");
        assert!(t.contains(&v.to_string()), "value {v} never drawn: {t:?}");
    }
    assert!(t.iter().any(|s| s.contains("the fair table")), "{t:?}");

    // collide, five names all hash to bucket 0: one list, five probes
    next_case(&mut g);
    let t = walk(&mut g, 25);
    assert!(
        t.iter().any(|s| s.contains("degenerates into one list")),
        "worst-case caption missing: {t:?}"
    );
    assert!(
        t.iter()
            .any(|s| s.contains("\"abby\" ≠ \"xena\"") || s.contains("≠ \"abby\"")),
        "chain walk should compare keys: {t:?}"
    );

    // update, set an existing key: the chain is searched by key and
    // only the value changes
    next_case(&mut g);
    let t = walk(&mut g, 15);
    assert!(
        t.iter()
            .any(|s| s.contains("\"sam\" IS \"sam\" — same key, replace 34 → 35")),
        "overwrite should walk keys and replace the value: {t:?}"
    );
    assert!(t.iter().any(|s| s.contains("nothing grew")), "{t:?}");

    // get, a hit returns the paired value, a miss returns null
    next_case(&mut g);
    let t = walk(&mut g, 20);
    assert!(
        t.iter()
            .any(|s| s.contains("\"xena\" IS \"xena\"") && s.contains("value, 44")),
        "hit should return the value: {t:?}"
    );
    assert!(
        t.contains(&"→ 44".to_string()),
        "returned value not shown: {t:?}"
    );
    assert!(
        t.iter()
            .any(|s| s.contains("no \"paul\"") && s.contains("null")),
        "miss should end in null: {t:?}"
    );
}
