//! hw3_listen_dump. A fixture generator, not a check test: plays each
//! hw3 submission through the exam's frame loop and dumps the
//! sonifier's raw feed — `trace_map` plus the per-frame `trace_take`
//! deltas — so the soundscape can be replayed offline through
//! `host/web/src/sonify.ts` (the pure mapping half).
//!
//! `HW3_DUMP=<dir> <it> hw3_listen_dump` writes `<dir>/<name>.json`;
//! without the env var the test passes doing nothing, so it stays
//! cheap inside the suite.

use literate_eval::game::{Ev, Game, Input, Key};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons");

fn own(name: &str) -> String {
    std::fs::read_to_string(format!("{DIR}/{name}.lina")).unwrap()
}

fn src(name: &str) -> String {
    let own = own(name);
    literate_eval::splice_includes(&own, |inc| {
        std::fs::read_to_string(format!("{DIR}/{inc}.lina")).ok()
    })
    .unwrap()
}

fn step_key() -> Vec<Ev> {
    vec![Ev::KeyDown {
        key: Key::ArrowRight,
        player: 0,
    }]
}

/// The same flat shape wasm's `gameTakeTrace` packs.
fn take_packed(g: &mut Game) -> Vec<u32> {
    let (hits, calls) = g.vm.trace_take();
    let mut out = Vec::with_capacity(hits.len() + calls.len() + 1);
    out.push(hits.len() as u32 / 2);
    out.extend(hits);
    out.extend(calls);
    out
}

fn map_json(g: &mut Game) -> serde_json::Value {
    let chunks: Vec<_> = g
        .vm
        .trace_map()
        .iter()
        .map(|c| {
            serde_json::json!({
                "body": c.body,
                "name": c.name,
                "offset": c.offset,
                "locs": c.locs,
                "hash": c.hash,
            })
        })
        .collect();
    serde_json::json!({ "chunks": chunks })
}

#[test]
fn dump_exam_traces() {
    let Some(dir) = std::env::var_os("HW3_DUMP") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::path::PathBuf::from(dir);
    for name in [
        "hw3-ta", "hw3-alice", "hw3-beth", "hw3-cleo", "hw3-dan", "hw3-eli", "hw3-fay", "hw3-gus",
        "hw3-hank",
    ] {
        let mut g = Game::compile(&src(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let map = map_json(&mut g);
        take_packed(&mut g); // discard compile-time hits
        g.vm.trace_path_enable(true);
        g.vm.trace_path_take();
        let mut frames = Vec::new();
        let mut outcome = "STALLED".to_string();
        for i in 0..140 {
            match g.feed_and_frame(Input::default(), step_key()) {
                Ok(prims) => {
                    let packed = take_packed(&mut g);
                    let path = g.vm.trace_path_take();
                    let ips = g.vm.trace_path_expand(&path);
                    let verdict = prims
                        .iter()
                        .filter_map(|p| match p {
                            literate_eval::DrawPrim::Text { text, .. } => Some(text.clone()),
                            _ => None,
                        })
                        .find(|t| t.contains("EXAM COMPLETE"));
                    frames.push(serde_json::json!({ "i": i, "ops": packed, "v": verdict, "path": path, "ips": ips }));
                    if verdict.is_some() {
                        outcome = verdict.unwrap();
                        break;
                    }
                }
                Err(e) => {
                    let packed = take_packed(&mut g);
                    let path = g.vm.trace_path_take();
                    let ips = g.vm.trace_path_expand(&path);
                    frames.push(serde_json::json!({ "i": i, "ops": packed, "fault": format!("{e}"), "path": path, "ips": ips }));
                    outcome = format!("FAULT {e}");
                    break;
                }
            }
        }
        let doc = serde_json::json!({ "name": name, "map": map, "frames": frames, "outcome": outcome });
        std::fs::write(
            dir.join(format!("{name}.json")),
            serde_json::to_string(&doc).unwrap(),
        )
        .unwrap();
        eprintln!("{name}: {} frames — {outcome}", frames.len());
    }
}
