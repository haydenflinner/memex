//! Time a game page's frames natively, on the interpreter or with the
//! adaptive tier, with no frame op budget. The page reports its own
//! numbers with `game::text`, and this prints every text prim of every
//! frame, with the frame's wall time and ops.
//!
//! `cargo run -p literate-eval --example frametime -- lessons/cram-bench.mimas [--tier] [--frames N] [--all]`
//!
//! `--tier` turns the adaptive tier on for this VM (the effect of
//! `LITERATE_TIERING=1` in the frame lanes) and prints the tier report
//! at the end: compiled bodies, failed bodies, and the split of ops
//! between the interpreter and native code. Use it to see whether a
//! page's hot loops tier up, and what the tier buys them.

use literate_eval::game::{Game, Input};
use literate_eval::DrawPrim;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const DIRS: [&str; 5] = ["evalworld", "games", "lessons", "story", "mel"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "mimas") {
            out.push(p);
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(page) = args.first() else {
        eprintln!("usage: frametime <dir/name.mimas> [--tier] [--frames N]");
        return ExitCode::from(2);
    };
    let tier = args.iter().any(|a| a == "--tier");
    // `--all`: a line for every frame, not only slow ones and ones with text
    let all = args.iter().any(|a| a == "--all");
    let frames = args
        .iter()
        .position(|a| a == "--frames")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1_000_000);
    let root = std::env::var("DSA_WEB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web")));
    let mut paths = Vec::new();
    for d in DIRS {
        walk(&root.join(d), &mut paths);
    }
    paths.sort();
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for d in DIRS {
        for p in paths.iter().filter(|p| p.starts_with(root.join(d))) {
            by_stem
                .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
                .or_insert_with(|| std::fs::read_to_string(p).unwrap());
        }
    }
    let own = match std::fs::read_to_string(root.join(page)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{page}: {e}");
            return ExitCode::from(1);
        }
    };
    let src = match literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()) {
        Ok(s) => s,
        Err(missing) => {
            eprintln!("{page}: no page for include {missing:?}");
            return ExitCode::from(1);
        }
    };
    let t_compile = Instant::now();
    let mut g = match Game::compile(&src) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    println!("compile: {:.1} ms", t_compile.elapsed().as_secs_f64() * 1000.0);
    g.set_op_budget(u64::MAX);
    if tier {
        literate_eval::tiering::enable(&mut g.vm);
    }
    let input = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    let start = Instant::now();
    let (mut worst, mut worst_at) = (0u64, 0usize);
    for f in 0..frames {
        let t = Instant::now();
        let before = g.steps;
        let prims = match g.feed_and_frame(input.clone(), vec![]) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("frame {f}: {e}");
                return ExitCode::from(1);
            }
        };
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if g.steps - before > worst {
            (worst, worst_at) = (g.steps - before, f);
        }
        let texts: Vec<&str> = prims
            .iter()
            .filter_map(|p| match p {
                DrawPrim::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        if all || !texts.is_empty() || ms > 50.0 {
            println!("frame {f}: {ms:.1} ms, {} ops", g.steps - before);
            for s in texts {
                println!("  {s}");
            }
        }
        g.take_out();
        if g.quitting() {
            break;
        }
    }
    println!("total: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    println!("worst frame: {worst} ops (frame {worst_at}); a browser frame may run 1000000");
    if tier {
        match g.vm.tier_report() {
            Some(r) => {
                println!(
                    "tier: {} bodies compiled, {} failed; ops {} total, {} interpreted, {} native",
                    r.compiled.len(),
                    r.failed.len(),
                    r.total_ops,
                    r.interpreted_ops,
                    r.native_ops
                );
                for f in r.failed.iter().take(8) {
                    println!("  failed: {f:?}");
                }
            }
            None => println!("tier: not installed"),
        }
    }
    ExitCode::SUCCESS
}
