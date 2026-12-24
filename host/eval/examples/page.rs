//! Run one shipped page the way the app does: splice its `use "kit";`
//! includes from the web source folders, then run its `check` lines,
//! and with `--frames N` run it as a game for N frames.
//!
//! `cargo run -p literate-eval --example page -- evalworld/eval-kit.lina`
//! `cargo run -p literate-eval --example page -- evalworld/eval-world.lina --frames 120`
//!
//! `--lint WORD` prints the compile warnings that have WORD in them.
//!
//! With `--frames` it also prints the ops a frame used, mean and worst,
//! against the frame budget. `--source` prints the program with its
//! includes spliced in, which is what a compile error's line numbers
//! count.
//!
//! `run.rs` takes a bare file and cannot follow includes. This one is
//! the edit loop for a kit: a compile error or a failed check prints
//! in full, where the corpus test prints one line.

use literate_eval::game::{Game, Input};
use literate_eval::DrawPrim;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(page) = args.first() else {
        eprintln!("usage: page <dir/name.lina> [--frames N]");
        return ExitCode::from(2);
    };
    let frames = args
        .iter()
        .position(|a| a == "--frames")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse::<usize>().ok());
    let root = literate_eval::shipped::root();
    let own = match std::fs::read_to_string(root.join(page)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{page}: {e}");
            return ExitCode::from(1);
        }
    };
    // `--raw`: the file is a whole program already (a `--source` dump,
    // cut down to find what breaks)
    let spliced = if args.iter().any(|a| a == "--raw") {
        Ok(own.clone())
    } else {
        literate_eval::splice_includes(&own, literate_eval::shipped::resolver_from(&root.join(page)))
    };
    let src = match spliced {
        Ok(s) => s,
        Err(missing) => {
            eprintln!("{page}: no page for include {missing:?}");
            return ExitCode::from(1);
        }
    };
    if args.iter().any(|a| a == "--source") {
        // the program as the compiler gets it, includes spliced in
        print!("{src}");
        return ExitCode::SUCCESS;
    }
    // `--lint WORD`: print the compile warnings whose message has WORD
    // in it (every warning for `--lint ""`), and nothing else.
    if let Some(word) = args.iter().position(|a| a == "--lint").and_then(|i| args.get(i + 1)) {
        return match Game::compile(&src) {
            Ok(g) => {
                for w in g.vm.warnings() {
                    if w.to_string().contains(word.as_str()) {
                        println!("{page}: {w:?}");
                    }
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{page}: {}", e.lines().next().unwrap_or(""));
                ExitCode::from(1)
            }
        };
    }
    let Some(n) = frames else {
        let report = literate_eval::run_source(&src);
        if let Some(e) = &report.compile_error {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
        println!("{}", report.overlay());
        return if report.ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    };
    let mut g = match Game::compile(&src) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let input = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    let mut last = Vec::new();
    // Ops a frame, against the 1,000,000 a frame may run.
    let (mut worst, mut worst_at) = (0u64, 0usize);
    let start = g.steps;
    for f in 0..n {
        let before = g.steps;
        match g.feed_and_frame(input.clone(), vec![]) {
            Ok(p) => last = p,
            Err(e) => {
                eprintln!("frame {f}: {e}");
                return ExitCode::from(1);
            }
        }
        let used = g.steps - before;
        if used > worst {
            (worst, worst_at) = (used, f);
        }
        g.take_out();
    }
    println!("{n} frames, {} prims in the last", last.len());
    println!(
        "ops a frame: mean {}, worst {} (frame {worst_at}), of 1000000",
        (g.steps - start) / n.max(1) as u64,
        worst
    );
    for p in &last {
        if let DrawPrim::Text { text, .. } = p {
            println!("  text: {text}");
        }
    }
    ExitCode::SUCCESS
}
