//! Interpreter-side counterpart to bisect_cov's frame check, runs the
//! same default-Input frames through `Game` (the interpreter host) to tell
//! game-level traps from wasm emission bugs.

use literate_eval::game::{Game, Input};

fn read_game(name: &str) -> Option<String> {
    for dir in ["games", "lessons", "story", "mel"] {
        let p = format!("{}/../web/{dir}/{name}.lina", env!("CARGO_MANIFEST_DIR"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            return Some(s);
        }
    }
    None
}

#[test]
fn interp_frames() {
    let game = std::env::var("CORPUS_GAME").unwrap_or_else(|_| "clash".into());
    let own = read_game(&game).unwrap();
    let src = literate_eval::splice_includes(&own, |inc| read_game(inc)).unwrap();
    let mut g = Game::compile(&src).unwrap();
    for i in 0..3 {
        match g.feed_and_frame(Input::default(), Vec::new()) {
            Ok(p) => println!("frame {i}: {} prims", p.len()),
            Err(e) => println!("frame {i} FAIL: {}", &e[..e.len().min(300)]),
        }
    }
}
