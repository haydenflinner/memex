//! `cargo run -p literate-eval --profile perf --bin gewatch`,
//! the Go-Explore mimo watch lane as a binary: no test harness, so a
//! `perf` build links in seconds instead of release's ~4min LTO link.
//!
//!   FUZZ_WATCH=/tmp/mimo-ge.jsonl FUZZ_WATCH_BUDGET=20000 \
//!     cargo run -p literate-eval --profile perf --bin gewatch

use literate_eval::explore::{Action, Spec, Strategy, Target, explore};
#[cfg(not(target_arch = "wasm32"))]
use literate_eval::explore::explore_wasm;

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut pages: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for dir in ["games", "lessons", "story", "mel"] {
        let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("lina") {
                continue;
            }
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                pages.insert(stem.to_lowercase(), std::fs::read_to_string(&p).unwrap());
            }
        }
    }
    let src =
        literate_eval::splice_includes(include_str!("../../../web/games/mimo.lina"), |inc| {
            pages.get(&inc.to_lowercase()).cloned()
        })
        .unwrap_or_else(|missing| panic!("missing includes {missing:?}"));
    let csv = include_str!("../../../../lina/search/mimo/level.csv");
    let esc = csv
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    let src = format!(
        "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{esc}\")!\n}}\n{src}"
    );
    let line = src
        .lines()
        .position(|l| l.contains("won = true"))
        .map(|i| i + 1);
    let k = |ks: &[&str]| Action::Keys(ks.iter().map(|s| s.to_string()).collect());
    // Goal-conditioned finishing: coin ids + centers straight from the
    // level CSV the game itself parses, the scheduler can name a
    // missing coin and steer toward it. FUZZ_GOALS=0 disables.
    let goals = if std::env::var("FUZZ_GOALS").map_or(true, |v| v != "0") {
        csv.lines()
            .skip(1)
            .filter_map(|l| {
                let f: Vec<&str> = l.split(',').collect();
                match f.get(1) {
                    Some(&"coin") => Some((
                        f[0].to_string(),
                        f[2].parse::<f64>().unwrap_or(0.0) + 10.0,
                        f[3].parse::<f64>().unwrap_or(0.0) + 10.0,
                    )),
                    // The flag never joins `got`, it's always
                    // "missing" so it only draws launches once it's
                    // the last thing the champion lacks. Steer at its
                    // box center.
                    Some(&"goal") => Some((
                        f[0].to_string(),
                        f[2].parse::<f64>().unwrap_or(0.0)
                            + f[4].parse::<f64>().unwrap_or(0.0) / 2.0,
                        f[3].parse::<f64>().unwrap_or(0.0)
                            + f[5].parse::<f64>().unwrap_or(0.0) / 2.0,
                    )),
                    _ => None,
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let spec = Spec {
        actions: vec![
            k(&[]),
            k(&["arrowup"]),
            k(&["arrowleft"]),
            k(&["arrowright"]),
            k(&["arrowup", "arrowleft"]),
            k(&["arrowup", "arrowright"]),
            k(&[" "]),
        ],
        hold: 4,
        depth: 128,
        budget: std::env::var("FUZZ_WATCH_BUDGET")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20000),
        seed: 1,
        target: line.map(Target::Line),
        strategy: Strategy::GoExplore,
        cells: ["w.px", "w.py", "w.vx", "w.vy", "count:w.got"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        score: vec![(1.0, "w.score".to_string())],
        elite: 0.5,
        goals,
        scene: std::env::var("FUZZ_SCENE").map_or(true, |v| v != "0"),
        nodraw: true,
        ..Spec::default()
    };
    let t0 = std::time::Instant::now();
    // FUZZ_WATCH_WASM=1 runs the same plan on the resumable-wasm lane
    // (host/eval/src/wgame.rs), identical scheduler, ~bytes snapshots.
    #[cfg(not(target_arch = "wasm32"))]
    let ex = if std::env::var("FUZZ_WATCH_WASM").map_or(false, |v| v != "0") {
        eprintln!("[gewatch] wasm lane");
        explore_wasm(&src, None, &spec).unwrap()
    } else {
        explore(&src, None, &spec).unwrap()
    };
    #[cfg(target_arch = "wasm32")]
    let ex = explore(&src, None, &spec).unwrap();
    eprintln!(
        "cells={} states={} found={} in {:?}",
        ex.cells,
        ex.states,
        ex.found.is_some(),
        t0.elapsed()
    );
    if let Some(t) = &ex.tier {
        eprintln!(
            "tier inert={} compiled={} failed={} compile_ms={:.1} code_bytes={} frozen_ops={} interpreted_ops={} native_ops={} total_ops={} requests={} inflight={} dropped={} backpressure_boundaries={}",
            t.inert,
            t.compiled,
            t.failed,
            t.compile_ms,
            t.code_bytes,
            t.interpreted_ops_frozen,
            t.interpreted_ops,
            t.native_ops,
            t.total_ops,
            t.requests,
            t.inflight_bodies,
            t.dropped_completions,
            t.backpressure_boundaries
        );
        for b in &t.bodies {
            eprintln!(
                "tier body#{} name={} source={} chunk_ops={} regs={} shadow={}/{} flush_sites={} flush_entries={} frozen_ops={} native_ops={} compile_ms={:.1} submit_ms={:.1} install_ms={:.1} code_bytes={} opt={} tier={}",
                b.body,
                b.name.as_deref().unwrap_or("-"),
                b.source.as_deref().unwrap_or("-"),
                b.chunk_ops,
                b.registers,
                b.shadow_ints,
                b.shadow_floats,
                b.flush_sites,
                b.flush_entries,
                b.frozen_ops,
                b.native_ops,
                b.compile_ms,
                b.submit_ms,
                b.install_ms,
                b.code_bytes,
                b.opt_level,
                b.tier
            );
        }
        for (body, err) in &t.failures {
            eprintln!("tier failure body#{body}: {err}");
        }
        let mut hot: Vec<(usize, u64)> = t
            .hot_counts
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, ops)| *ops > 0)
            .collect();
        hot.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        eprintln!(
            "tier hot_bodies={} nonzero={}",
            t.hot_counts.len(),
            hot.len()
        );
        for (body, ops) in hot.iter().take(20) {
            eprintln!("tier hot body#{body} ops={ops}");
        }
        match t.hot_counts.get(162) {
            Some(ops) => eprintln!("tier hot body#162 ops={ops}"),
            None => eprintln!("tier hot body#162 absent hot_bodies={}", t.hot_counts.len()),
        }
    }
}
