//! Deterministic-sim throughput: `cargo run -p literate-eval --release --example simbench [case]`
//!
//! Cases: compile, frame-idle, frame-math, frame-alloc, sim-lobby,
//! sim-emit, sim-fanout, sim-sync, seeds. `all` runs the lot.

use literate_eval::game::{Ev, Game, Input};
use literate_eval::sim::{Policy, Sim};
use std::hint::black_box;
use std::time::Instant;

const IDLE: &str = "use game;\nwhile !game::quitting() { game::yield_frame(); }\n";

/// `K` iterations of arithmetic between yields. Isolates op dispatch cost.
fn math_src(k: u64) -> String {
    format!(
        "use game;\nlet acc = 0.0;\nwhile !game::quitting() {{\n\
         \x20   let i = 0;\n\
         \x20   while i < {k} {{ acc += i * 1.0001; i += 1; }}\n\
         \x20   game::yield_frame();\n}}\n"
    )
}

/// String churn per frame. Exercises the per-op `collect_debt` check.
fn alloc_src(k: u64) -> String {
    format!(
        "use game;\nlet s = \"\";\nwhile !game::quitting() {{\n\
         \x20   s = \"\";\n\
         \x20   let i = 0;\n\
         \x20   while i < {k} {{ s += \"ab\"; i += 1; }}\n\
         \x20   game::yield_frame();\n}}\n"
    )
}

const LOBBY: &str = "use chan;\nlet l = chan::open(\"lobby\");\nl.map(\"seats\").set(\"seat\", l.id());\nwhile !game::quitting() { game::yield_frame(); }\n";

/// Emits a frame every tick. Queue growth vs. the per-tick due-scan.
const EMIT: &str = "use chan;\nlet l = chan::open(\"w\");\nlet i = 0;\nwhile !game::quitting() { i += 1; l.map(\"m\").set(\"k\", i); game::yield_frame(); }\n";

/// Fat state. Every write lands in a growing map; sync snapshots it.
const FAT: &str = "use chan;\nlet l = chan::open(\"fat\");\nlet i = 0;\nwhile !game::quitting() {\n    if i < 500 { l.map(\"m\").set(\"k\" + i.to_str(), i * 2); }\n    i += 1; game::yield_frame();\n}\n";

fn time_it<R>(mut f: impl FnMut() -> R) -> (R, std::time::Duration) {
    let t0 = Instant::now();
    let r = f();
    let d = t0.elapsed();
    black_box(&r);
    (r, d)
}

fn main() {
    let which = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let run = |c: &str| which == "all" || which == c;
    let input = || (Input::default(), Vec::<Ev>::new());

    if run("compile") {
        for src_name in ["idle", "lobby", "emit", "fat"] {
            let src = match src_name {
                "idle" => IDLE,
                "lobby" => LOBBY,
                "emit" => EMIT,
                _ => FAT,
            };
            const N: u32 = 20;
            let (_, d) = time_it(|| {
                for _ in 0..N {
                    black_box(Game::compile(src).unwrap());
                }
            });
            println!(
                "compile {src_name:>5}: {:.2} ms/compile",
                d.as_secs_f64() * 1e3 / N as f64
            );
        }
    }

    if run("frame-idle") {
        let mut g = Game::compile(IDLE).unwrap();
        for f in [1000, 10_000] {
            let (_, d) = time_it(|| {
                for _ in 0..f {
                    g.feed_and_frame(input().0, input().1).unwrap();
                }
            });
            println!(
                "frame-idle x{f:>6}: {:8.2} µs/frame  ({:.0} frames/s)",
                d.as_secs_f64() * 1e6 / f as f64,
                f as f64 / d.as_secs_f64()
            );
        }
    }

    if run("frame-math") {
        for k in [100u64, 1000, 10_000] {
            let mut g = Game::compile(&math_src(k)).unwrap();
            const F: u32 = 200;
            let (_, d) = time_it(|| {
                for _ in 0..F {
                    g.feed_and_frame(input().0, input().1).unwrap();
                }
            });
            println!(
                "frame-math k={k:>6}: {:9.2} µs/frame ({:7.3} µs/iter)",
                d.as_secs_f64() * 1e6 / F as f64,
                d.as_secs_f64() * 1e6 / (F as f64 * k as f64)
            );
        }
    }

    if run("frame-alloc") {
        for k in [100u64, 1000] {
            let mut g = Game::compile(&alloc_src(k)).unwrap();
            const F: u32 = 100;
            let (_, d) = time_it(|| {
                for _ in 0..F {
                    g.feed_and_frame(input().0, input().1).unwrap();
                }
            });
            println!(
                "frame-alloc k={k:>6}: {:9.2} µs/frame ({:7.3} µs/iter)",
                d.as_secs_f64() * 1e6 / F as f64,
                d.as_secs_f64() * 1e6 / (F as f64 * k as f64)
            );
        }
    }

    if run("sim-lobby") {
        let (_, d) = time_it(|| {
            let mut s = Sim::new(LOBBY, 2, 7).unwrap();
            s.settle(400).unwrap();
            s.converged("lobby")
        });
        println!("sim-lobby settle: {:.1} ms", d.as_secs_f64() * 1e3);
    }

    if run("sim-emit") {
        for delay in [0u64, 50, 200] {
            let mut s = Sim::new(EMIT, 4, 3).unwrap().policy(Policy {
                delay,
                dups: 1,
                shuffle: true,
                ..Default::default()
            });
            let (_, d) = time_it(|| {
                for _ in 0..300 {
                    s.tick(&[]).unwrap();
                }
            });
            println!(
                "sim-emit n=4 delay={delay:>3} x300 ticks: {:8.1} µs/tick",
                d.as_secs_f64() * 1e6 / 300.0
            );
        }
    }

    if run("run-bulk") {
        // Vm::run batches FUEL ops per dispatch, the non-stepped baseline.
        for iters in [1_000_000u64, 10_000_000] {
            let src = format!("let acc = 0.0;\nlet i = 0;\nwhile i < {iters} {{ acc += i * 1.0001; i += 1; }}\ncheck acc > 0\n");
            let (_, d) = time_it(|| {
                let mut vm = lina::vm::Vm::compile(&src, |api| {
                    lina::library::std(api);
                })
                .unwrap();
                vm.run().unwrap();
            });
            println!(
                "run-bulk iters={iters:>9}: {:7.1} ms ({:5.1} ns/iter ≈ {:>4.0} Mops/s)",
                d.as_secs_f64() * 1e3,
                d.as_secs_f64() * 1e9 / iters as f64,
                iters as f64 / 4.0 / d.as_secs_f64() / 1e6
            );
        }
    }

    if run("frame-vs-bulk") {
        // Same inner loop, two hosts: `Game::frame` (debug_step per op)
        // vs `Vm::run` (FUEL-batched). The ratio is stepping overhead.
        const K: u64 = 10_000;
        const F: u64 = 100;
        let mut g = Game::compile(&math_src(K)).unwrap();
        let (_, stepped) = time_it(|| {
            for _ in 0..F {
                g.feed_and_frame(input().0, input().1).unwrap();
            }
        });
        let src = format!(
            "let acc = 0.0;\nlet i = 0;\nwhile i < {} {{ acc += i * 1.0001; i += 1; }}\n",
            K * F
        );
        let (_, bulk) = time_it(|| {
            let mut vm = lina::vm::Vm::compile(&src, |api| {
                lina::library::std(api);
            })
            .unwrap();
            vm.run().unwrap();
        });
        let sp = stepped.as_secs_f64() * 1e9 / (K * F) as f64;
        let bk = bulk.as_secs_f64() * 1e9 / (K * F) as f64;
        println!("frame-vs-bulk: stepped {sp:5.1} ns/iter | bulk {bk:5.1} ns/iter | stepping overhead {:.1}×", sp / bk);
    }

    if run("sim-deepq") {
        // Long delay + emit-every-tick = deep in-flight backlog; the
        // per-tick due-scan + Vec::remove shifts show quadratic growth.
        for delay in [500u64, 2000] {
            let mut s = Sim::new(EMIT, 8, 3).unwrap().policy(Policy {
                delay,
                dups: 1,
                ..Default::default()
            });
            let ticks = (delay + 100) as usize; // fill the pipe, then some
            let (_, d) = time_it(|| {
                for _ in 0..ticks {
                    s.tick(&[]).unwrap();
                }
            });
            println!(
                "sim-deepq n=8 delay={delay:>5} x{ticks} ticks: {:9.1} µs/tick (queue ~{} msgs)",
                d.as_secs_f64() * 1e6 / ticks as f64,
                8 * 7 * 2 * delay as usize
            );
        }
    }

    if run("sim-fat") {
        // Every node grows a 500-key map, then syncs, snapshot bytes ×
        // (n-1) clones per sync, then CRDT import per dst.
        let mut s = Sim::new(FAT, 4, 5).unwrap();
        for _ in 0..600 {
            s.tick(&[]).unwrap();
        }
        let (_, d) = time_it(|| {
            for _ in 0..10 {
                s.sync("fat").unwrap();
            }
            for _ in 0..60 {
                s.tick(&[]).unwrap();
            }
        });
        println!(
            "sim-fat n=4 (10 syncs + 60 ticks): {:.1} ms",
            d.as_secs_f64() * 1e3
        );
    }

    if run("sim-fanout") {
        for n in [2usize, 4, 8, 16] {
            let mut s = Sim::new(EMIT, n, 3).unwrap();
            let (_, d) = time_it(|| {
                for _ in 0..100 {
                    s.tick(&[]).unwrap();
                }
            });
            println!(
                "sim-fanout n={n:>2} x100 ticks: {:9.1} µs/tick",
                d.as_secs_f64() * 1e6 / 100.0
            );
        }
        // drop_pct=100 isolates the step/harvest half from delivery,
        // the wire frames never leave the sender.
        for n in [4usize, 16] {
            let mut s = Sim::new(EMIT, n, 3).unwrap().policy(Policy {
                drop_pct: 100,
                ..Default::default()
            });
            let (_, d) = time_it(|| {
                for _ in 0..100 {
                    s.tick(&[]).unwrap();
                }
            });
            println!(
                "sim-fanout n={n:>2} drop-all x100 ticks: {:9.1} µs/tick (step+harvest only)",
                d.as_secs_f64() * 1e6 / 100.0
            );
        }
    }

    if run("sim-sync") {
        let mut s = Sim::new(FAT, 3, 5).unwrap();
        for _ in 0..600 {
            s.tick(&[]).unwrap();
        }
        let (_, d) = time_it(|| {
            for _ in 0..20 {
                s.sync("fat").unwrap();
            }
        });
        println!(
            "sim-sync n=3 x20: {:.2} ms/sync",
            d.as_secs_f64() * 1e3 / 20.0
        );
    }

    if run("seeds") {
        let page = r#"use sim;

fn lobby_run(seed: int) -> bool {
    let s = sim::new("lobby", 2, seed);
    sim::policy(s, 2, 3, 0, 0, true);
    sim::settle(s, 400);
    let ok = sim::converged(s, "lobby");
    sim::free(s);
    ok
}

check sim::seeds(10, lobby_run) == true
"#;
        let (_, d) = time_it(|| {
            let r = literate_eval::run_source_pages(page, &[("lobby", LOBBY)]);
            assert!(r.results[0].ok, "{}", r.results[0].message);
        });
        println!("seeds(10, lobby x2): {:.1} ms total", d.as_secs_f64() * 1e3);
    }

    if run("sweep") {
        // The `sim` cell's chunk shape: 24 seeds x 240 ticks x 2 nodes
        // on a source that emits once then idles (settles ~tick 3) vs
        // one that chatters every tick (never quiet). `stable` is the
        // early-retire horizon; 0 keeps the old full-budget behavior.
        use literate_eval::sim::{sweep, SweepSpec};
        const CALM: &str = "use game;\nuse chan;\nlet l = chan::open(\"lobby\");\nl.map(\"seats\").set(\"seat\", l.id());\nwhile !game::quitting() {\n    let seat = l.map(\"seats\").get(\"seat\");\n    game::rect(10.0px, 10.0px, 8.0px, 8.0px, \"#d05\", \"\", 0.0px);\n    game::yield_frame();\n}\n";
        // Per-run fixed cost after compile-once: fresh VM + natives +
        // chan fixture per node. If this is big, `stable` savings cap
        // out early, short runs are all overhead.
        {
            let parts = Game::compile_parts(CALM).unwrap();
            const N: u32 = 60;
            let (_, d) = time_it(|| {
                for _ in 0..N {
                    black_box(Game::from_parts(parts.0.clone(), parts.1.clone()));
                }
            });
            println!(
                "sweep spawn: {:.2} ms/VM (from_parts, chan fixture incl.)",
                d.as_secs_f64() * 1e3 / N as f64
            );
            // Phase breakdown, vm::new / install_library / load_program.
            const M: u32 = 60;
            let (_, d) = time_it(|| {
                for _ in 0..M {
                    black_box(lina::vm::Vm::new());
                }
            });
            println!(
                "  Vm::new:        {:.3} ms",
                d.as_secs_f64() * 1e3 / M as f64
            );
            let (_, d) = time_it(|| {
                for _ in 0..M {
                    let mut vm = lina::vm::Vm::new();
                    vm.install_library(|api| {
                        lina::library::std(api);
                    });
                    black_box(&vm);
                }
            });
            println!(
                "  +install std:   {:.3} ms",
                d.as_secs_f64() * 1e3 / M as f64
            );
            let (_, d) = time_it(|| {
                for _ in 0..M {
                    let mut vm = lina::vm::Vm::new();
                    vm.load_prebuilt(parts.0.clone(), parts.1.clone(), |api| {
                        lina::library::std(api);
                    });
                    black_box(&vm);
                }
            });
            println!(
                "  +load_prebuilt: {:.3} ms (std only — game natives extra)",
                d.as_secs_f64() * 1e3 / M as f64
            );
        }
        for (name, src) in [("calm", CALM), ("emit", EMIT)] {
            for stable in [0u64, 24] {
                let spec = SweepSpec {
                    from: 0,
                    count: 24,
                    ticks: 240,
                    nodes: 2,
                    keys: vec![],
                    seen: vec![],
                    slim: true,
                    stable,
                    policy: Default::default(),
                };
                let (runs, d) = time_it(|| sweep(src, &spec, None).unwrap());
                let ticks: u64 = runs.iter().map(|r| r.ticks).sum();
                let settled = runs.iter().filter(|r| r.settled).count();
                println!(
                    "sweep {name:>4} stable={stable:>2}: {:7.1} ms ({} ticks sim'd, {} settled)",
                    d.as_secs_f64() * 1e3,
                    ticks,
                    settled
                );
            }
        }
    }
}
