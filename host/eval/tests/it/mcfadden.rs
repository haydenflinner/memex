//! `web/lessons/mcfadden.mimas`. The random-utility deck. Drives it
//! headless: the fit case's gradient descent should land the predicted
//! shares on the observed ones, and the trap's identical twin should
//! split the bus share while diluting the whole set.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::DrawPrim;
use std::collections::HashMap;

const DT: f64 = 1.0 / 60.0;

/// Page-name → source over the seeded dirs, `use "page";` spliced in.
fn compile_page(name: &str) -> Game {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut pages = HashMap::new();
    for dir_name in ["lessons", "games"] {
        for entry in std::fs::read_dir(root.join(dir_name)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("lina") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    pages.insert(stem.to_lowercase(), path);
                }
            }
        }
    }
    let src = std::fs::read_to_string(&pages[name]).unwrap();
    let src = literate_eval::splice_includes(&src, |inc| {
        pages
            .get(&inc.to_lowercase())
            .and_then(|p| std::fs::read_to_string(p).ok())
    })
    .unwrap();
    Game::compile(&src).unwrap()
}

fn input() -> Input {
    Input {
        dt: DT,
        ..Default::default()
    }
}

fn texts(prims: &[DrawPrim]) -> Vec<String> {
    prims
        .iter()
        .filter_map(|p| match p {
            DrawPrim::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn key(g: &mut Game, k: &str) {
    g.feed_and_frame(
        input(),
        vec![Ev::KeyDown {
            key: Key::from_dom(k),
            player: 0,
        }],
    )
    .unwrap();
}

/// The share a `model N.N%`-style text reports, as a percent.
fn model_pct(t: &[String], name: &str) -> f64 {
    // texts look like "real 62% · model 61.98%" on the row under `name`;
    // rows carry the mode name in their own text, shares in a sibling,
    // collect every "model " number and index by mode order instead.
    let i = ["drive", "bart", "bus"]
        .iter()
        .position(|m| *m == name)
        .unwrap();
    let vals: Vec<f64> = t
        .iter()
        .filter_map(|s| s.rsplit("model ").next()?.strip_suffix('%')?.parse().ok())
        .collect();
    vals[i]
}

#[test]
fn gradient_descent_lands_on_the_count() {
    let mut g = compile_page("mcfadden");
    // case 0 is the counter; `n` moves to the fit.
    key(&mut g, "n");
    // 7 →-presses run 2800 GD iterations.
    for _ in 0..7 {
        key(&mut g, "arrowright");
    }
    let prims = g.feed_and_frame(input(), vec![]).unwrap();
    let t = texts(&prims);
    assert!(
        (model_pct(&t, "drive") - 62.0).abs() < 1.0,
        "drive should fit ≈62%: {t:?}"
    );
    assert!(
        (model_pct(&t, "bart") - 27.0).abs() < 1.0,
        "bart should fit ≈27%: {t:?}"
    );
    assert!(
        (model_pct(&t, "bus") - 11.0).abs() < 0.7,
        "bus should fit ≈11%: {t:?}"
    );
}

#[test]
fn the_identical_twin_dilutes_everything() {
    let mut g = compile_page("mcfadden");
    key(&mut g, "n");
    key(&mut g, "n"); // the trap
    key(&mut g, "arrowright"); // paint it blue
    let prims = g.feed_and_frame(input(), vec![]).unwrap();
    let t = texts(&prims);
    // The twin keeps ~the bus's whole share (exp(V) appears twice), so
    // transit grows 11% → ~19.8% while everyone else dilutes: drive
    // 62 → ~56, bart 27 → ~24. Nobody's options changed, that jump
    // is the IIA absurdity.
    let bus = model_pct(&t, "bus");
    assert!(
        bus > 8.0 && bus < 11.0,
        "each bus should hold ≈9.9%, got {bus}: {t:?}"
    );
    let drive = model_pct(&t, "drive");
    assert!(
        drive < 60.0 && drive > 50.0,
        "drive should dilute to ≈56%, got {drive}: {t:?}"
    );
    assert!(
        t.iter().any(|s| s.contains("model")),
        "trap should draw model bars: {t:?}"
    );
}
