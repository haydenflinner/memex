//! `web/games/arcade.mimas`. Three games in one program whose layout,
//! input routing and shared state are page code. These drive it
//! headless to check the cross-game rules actually fire.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::DrawPrim;

const DT: f64 = 1.0 / 60.0;

/// The arcade with its randomness pinned: every drop falls straight
/// onto the basket's starting x and is gold, so keys arrive on a clock.
fn rigged() -> Game {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    let src = std::fs::read_to_string(dir.join("arcade.lina")).unwrap();
    let src = literate_eval::splice_includes(&src, |inc| {
        std::fs::read_to_string(dir.join(format!("{inc}.lina"))).ok()
    })
    .unwrap();
    // `patch` asserts the anchor text is really there, a `.replace`
    // that silently no-ops is a rig that stopped rigging.
    fn patch(src: &str, from: &str, to: &str) -> String {
        assert!(src.contains(from), "arcade.mimas anchor drifted: {from:?}");
        src.replace(from, to)
    }
    let src = patch(
        &patch(&src, "30.0px + float::random(240.0) * 1.0px", "150.0px"),
        "n mod 4 == 3",
        "true",
    );
    Game::compile(&src).unwrap()
}

fn held(keys: &[&str]) -> Input {
    Input {
        held: keys.iter().map(|k| Key::from_dom(k)).collect(),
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

/// Run `frames` frames of `input`; return the last frame's prims.
fn run(g: &mut Game, input: &Input, frames: usize) -> Vec<DrawPrim> {
    let mut last = Vec::new();
    for _ in 0..frames {
        last = g.feed_and_frame(input.clone(), vec![]).unwrap();
        g.take_out();
    }
    last
}

#[test]
fn keys_from_catch_open_the_vault() {
    let mut g = rigged();
    // Focus the vault so walking right leaves the catch basket where
    // the rigged drops land.
    let click = Ev::MouseDown {
        player: 0,
        x: 800.0,
        y: 460.0,
        button: "left".into(),
    };
    g.feed_and_frame(held(&[]), vec![click]).unwrap();
    // Walking right before any key: the door holds.
    let prims = run(&mut g, &held(&["arrowright"]), 120);
    let t = texts(&prims);
    assert!(
        t.iter().any(|s| s.starts_with("locked")),
        "door should refuse: {t:?}"
    );

    // Stand still (the basket sits under the rigged drops) until two keys land.
    let prims = run(&mut g, &held(&[]), 400);
    let t = texts(&prims);
    let held_keys = t
        .iter()
        .find_map(|s| {
            s.strip_prefix("keys ")?
                .strip_suffix(" / 2")?
                .parse::<u32>()
                .ok()
        })
        .unwrap();
    assert!(held_keys >= 2, "{t:?}");

    // Now the same walk gets through.
    let prims = run(&mut g, &held(&["arrowright"]), 60);
    assert!(texts(&prims).iter().any(|s| s == "escaped!"));
}

#[test]
fn keys_grow_the_pong_paddle() {
    let mut g = rigged();
    let paddle = |prims: &[DrawPrim]| {
        // the paddle is the only 10-wide rect
        prims
            .iter()
            .find_map(|p| match p {
                DrawPrim::Rect { w, h, .. } if (*w - 10.0).abs() < 1e-6 => Some(*h),
                _ => None,
            })
            .unwrap()
    };
    let before = paddle(&run(&mut g, &held(&[]), 1));
    let after = paddle(&run(&mut g, &held(&[]), 400));
    assert!(after > before + 70.0, "paddle {before} → {after}");
}

#[test]
fn clicking_a_tile_routes_the_keys_to_it() {
    let mut g = rigged();
    // Tile 2 (vault) spans x 685..985, y 190..490 in the grid layout.
    let click = Ev::MouseDown {
        player: 0,
        x: 800.0,
        y: 460.0,
        button: "left".into(),
    };
    let prims = g.feed_and_frame(held(&[]), vec![click]).unwrap();
    assert!(texts(&prims)
        .iter()
        .any(|s| s.starts_with("only vault hears you")));
    // Focused on the vault, arrowright no longer moves the catch basket,
    // so the rigged drops keep landing in it.
    let prims = run(&mut g, &held(&["arrowright"]), 300);
    assert!(texts(&prims)
        .iter()
        .any(|s| s.starts_with("caught ") && s != "caught 0"));
}
