//! Time one MCTS match configuration against clash.mimas. Used to
//! size sims/rollout for the real eval. `cargo run -p literate-eval
//! --release --example clash_profile -- <sims> <moves> <rollout> <hold>`

use literate_eval::explore::segment;
use literate_eval::explore::Action;
use literate_eval::game::{Ev, Game, Key, Secs};
use literate_eval::mcts::{play, MctsSpec};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let sims: usize = a.get(1).map(|s| s.parse().unwrap()).unwrap_or(32);
    let moves: usize = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(60);
    let rollout: u32 = a.get(3).map(|s| s.parse().unwrap()).unwrap_or(2);
    let hold: u32 = a.get(4).map(|s| s.parse().unwrap()).unwrap_or(60);
    let own = include_str!("../../web/games/clash.lina");
    let src = literate_eval::splice_includes(own, |inc| match inc {
        "game-kit" => Some(include_str!("../../web/games/game-kit.lina").to_string()),
        _ => None,
    })
    .unwrap();
    let mut acts = vec![Action::Keys(vec![])];
    for slot in 1..=4usize {
        for &ty in &[19, 23, 27, 30] {
            for &tx in &[1, 4, 8, 12, 16] {
                acts.push(Action::Events {
                    held: vec![],
                    evs: vec![
                        Ev::KeyDown {
                            key: Key::from_dom(&slot.to_string()),
                            player: 0,
                        },
                        Ev::MouseDown {
                            x: 460.0 + tx as f64 * 20.0 + 10.0,
                            y: 44.0 + ty as f64 * 20.0 + 10.0,
                            button: "left".into(),
                            player: 0,
                        },
                    ],
                });
            }
        }
    }
    if std::env::var("BASELINE").is_ok() {
        // Uniform-random commits, same alphabet/hold, no search. The
        // floor the MCTS has to beat to mean anything.
        let mut g = Game::compile(&src).unwrap();
        g.set_rng_seed(7);
        g.feed_and_frame(Default::default(), vec![]).unwrap();
        let mut rng: u64 = a.get(5).map(|s| s.parse().unwrap()).unwrap_or(1);
        let mut prev = None;
        let mut tape = Vec::new();
        let score_paths = vec![
            "w.over".to_string(),
            "w.crowns.0".to_string(),
            "w.crowns.1".to_string(),
        ];
        while tape.len() < moves {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let act = (rng % acts.len() as u64) as usize;
            // the same 1/60 s frame MctsSpec defaults to
            for (i, e) in segment(&acts, prev, act, hold, Secs(1.0 / 60.0)) {
                if g.finished {
                    break;
                }
                g.feed_and_frame(i, e).unwrap();
            }
            tape.push(act);
            prev = Some(act);
            let over = g.sample(&score_paths)[0].unwrap_or(0.0);
            if over > 0.0 {
                break;
            }
        }
        let s = g.sample(&score_paths);
        println!(
            "baseline: moves={} over={} crowns {:.0}-{:.0}",
            tape.len(),
            s[0].unwrap_or(0.0),
            s[1].unwrap_or(0.0),
            s[2].unwrap_or(0.0)
        );
        return;
    }
    let spec = MctsSpec {
        actions: acts,
        hold,
        sims,
        top_k: 8,
        moves,
        rollout,
        score: vec![
            (4.0, "w.crowns.0".into()),
            (-4.0, "w.crowns.1".into()),
            (0.001, "sum:w.objs.side=0.*.hp".into()),
            (-0.001, "sum:w.objs.side=1.*.hp".into()),
            (0.05, "w.elixir.0".into()),
        ],
        terminal: vec!["w.over".into()],
        ..Default::default()
    };
    let t = Instant::now();
    let p = play(&src, &spec).unwrap();
    let el = t.elapsed();
    println!(
        "sims={sims} moves={} rollout={rollout} hold={hold}: committed={} expanded={} score={:.2} over={} in {:?} ({:.1}ms/committed-move)",
        spec.moves,
        p.tape.len(),
        p.expanded,
        p.score,
        p.over,
        el,
        el.as_secs_f64() * 1000.0 / p.tape.len().max(1) as f64
    );
}
