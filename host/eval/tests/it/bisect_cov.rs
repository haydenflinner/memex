//! Corpus compile check, which shipped games can the wasm lane host?
//! `cargo test -p literate-eval --test it -- --nocapture bisect_cov::`

use literate_eval::coverage;
use literate_eval::gamecorpus::splice_game;
use literate_eval::wgame::WasmGame;

#[test]
fn corpus_compile() {
    let one = std::env::var("CORPUS_GAME").ok();
    let games: &[&str] = &[
        "meridian",
        "racer",
        "pong",
        "asteroids",
        "arcade",
        "clash",
        "mimo",
    ];
    let mut ran = 0;
    let mut bad = Vec::new();
    for &game in games
        .iter()
        .filter(|g| one.as_deref().map_or(true, |o| o == **g))
    {
        ran += 1;
        let src = splice_game(game).unwrap_or_else(|e| panic!("{e}"));
        let plan = match coverage::instrument(&src, None) {
            Ok(p) => p,
            Err(e) => {
                bad.push(format!("{game}: instrument: {e}"));
                continue;
            }
        };
        match WasmGame::compile_cov(&plan) {
            Ok(mut g) => {
                // CORPUS_FRAMES=1 also steps a few frames (tick+draw),
                // catches init-only passes that break at first frame
                if std::env::var("CORPUS_FRAMES").is_ok() {
                    let inp = literate_eval::game::Input::default();
                    match (0..3)
                        .map(|_| g.feed_and_frame(inp.clone(), Vec::new()))
                        .collect::<Result<Vec<_>, _>>()
                    {
                        Ok(_) => println!("{game:10} OK +3 frames"),
                        Err(e) => bad.push(format!("{game}: frame: {e}")),
                    }
                } else {
                    println!("{game:10} OK");
                }
            }
            Err(e) => bad.push(format!("{game}: compile: {e}")),
        }
    }
    assert!(ran > 0, "CORPUS_GAME={one:?} names no game of {games:?}");
    assert!(bad.is_empty(), "{} of {ran} games fail in the wasm lane:\n{}", bad.len(), bad.join("\n"));
}
