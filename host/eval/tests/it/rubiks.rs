//! rubiks page. Compile the kit's model checks, then run the game
//! frames including a scramble and a staged solve, and time the
//! interpreter-side search so we know whether `h` stalls the page.

use literate_eval::game::{Ev, Game, Input, Key};
use literate_eval::{run_source, splice_includes};
use std::time::Instant;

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
fn kit_checks_pass() {
    let own = read_game("rubiks-kit").unwrap();
    let src = splice_includes(&own, |inc| read_game(inc)).unwrap();
    let t = Instant::now();
    let report = run_source(&src);
    eprintln!("kit checks: {} in {:?}", report.summary(), t.elapsed());
    if let Some(e) = &report.compile_error {
        eprintln!("{e}");
    }
    assert!(
        report.ok(),
        "rubiks-kit checks failed: {}",
        report.summary()
    );
}

#[test]
fn rubiks_frames_and_solve() {
    let own = read_game("rubiks").unwrap();
    let src = splice_includes(&own, |inc| read_game(inc)).unwrap();
    let t = Instant::now();
    let mut g = Game::compile(&src).unwrap_or_else(|e| panic!("compile: {e}"));
    eprintln!("compiled in {:?}", t.elapsed());

    let inp = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    for i in 0..3 {
        let p = g
            .feed_and_frame(inp.clone(), Vec::new())
            .unwrap_or_else(|e| panic!("frame {i}: {}", &e[..e.len().min(400)]));
        assert!(p.len() > 30, "frame {i}: only {} prims", p.len());
    }

    // 's' scrambles, the queue then animates 21 turns (~4s of frames)
    let mut evs = vec![Ev::KeyDown {
        key: Key::S,
        player: 0,
    }];
    for i in 0..300 {
        let e = if i == 0 {
            std::mem::take(&mut evs)
        } else {
            Vec::new()
        };
        g.feed_and_frame(inp.clone(), e).unwrap();
    }

    // 'h' runs one staged solve step (cross), then the queue animates
    let t = Instant::now();
    g.feed_and_frame(
        inp.clone(),
        vec![Ev::KeyDown {
            key: Key::H,
            player: 0,
        }],
    )
    .unwrap();
    eprintln!("solve_next(cross) frame took {:?}", t.elapsed());
    for _ in 0..200 {
        g.feed_and_frame(inp.clone(), Vec::new()).unwrap();
    }

    // 'a' auto, let it chew through stages for a while
    g.feed_and_frame(
        inp.clone(),
        vec![Ev::KeyDown {
            key: Key::A,
            player: 0,
        }],
    )
    .unwrap();
    let t = Instant::now();
    let mut last_texts: Vec<String> = Vec::new();
    for i in 0..2400 {
        match g.feed_and_frame(inp.clone(), Vec::new()) {
            Err(e) => panic!("auto frame {i}: {}", &e[..e.len().min(300)]),
            Ok(prims) => {
                if i % 300 == 299 || i == 2399 {
                    last_texts = prims
                        .iter()
                        .filter_map(|p| match p {
                            literate_eval::DrawPrim::Text { text, .. } => Some(text.clone()),
                            _ => None,
                        })
                        .collect();
                    eprintln!("frame {i}: {last_texts:?}");
                }
            }
        }
    }
    eprintln!("auto window took {:?}", t.elapsed());
    assert!(
        last_texts.iter().any(|t| t == "✓ solved"),
        "auto solve never reached solved: {last_texts:?}"
    );
}
