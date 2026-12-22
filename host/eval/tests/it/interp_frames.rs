//! Interpreter-side counterpart to bisect_cov's frame check, runs the
//! same default-Input frames through `Game` (the interpreter host) to tell
//! game-level traps from wasm emission bugs.

use literate_eval::game::{Game, Input};

#[test]
fn interp_frames() {
    let game = std::env::var("CORPUS_GAME").unwrap_or_else(|_| "clash".into());
    let src = crate::spliced(&game);
    let mut g = Game::compile(&src).unwrap();
    for i in 0..3 {
        match g.feed_and_frame(Input::default(), Vec::new()) {
            Ok(p) => println!("frame {i}: {} prims", p.len()),
            Err(e) => println!("frame {i} FAIL: {}", &e[..e.len().min(300)]),
        }
    }
}
