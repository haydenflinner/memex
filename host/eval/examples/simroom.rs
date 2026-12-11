//! Star-topology room workload: K writers emit chan frames every tick,
//! N-K subscribers only receive. `cargo run -p literate-eval --release
//! --example simroom [case]`
//!
//! Cases: `star` (per-tick cost vs n and K), `growth` (cost vs elapsed
//! ticks, does history make each tick dearer?), `join` (late/mass join
//! snapshot cost), `frame-size` (wire bytes per emitted frame), `all`.
//!
//! What this models of the real room (`host/web/src/room.ts`): every
//! subscriber feeds each tick's delivered frames into its inner chan
//! doc via `chan_feed`/`import_batch`. Sim's per-(dst,chan) batched
//! feed is the same shape as the room's one `upd` per page per tick.
//! What it does NOT model: the outer page doc's `chan:<name>` list
//! scan that every client pays per rendered frame (see the page-side
//! `chanlist` example), JSON/base64 framing, iroh relay bandwidth, or
//! the host's per-subscriber `exportSince`+encode CPU. Those are
//! costed analytically in docs/scale.md.

use literate_eval::game::Game;
use literate_eval::sim::{Policy, Sim};
use std::hint::black_box;
use std::time::Instant;

/// A writer: own key in the shared map, bumped every tick. A paddle.
const WRITER: &str = "use chan;\nlet l = chan::open(\"room\");\nlet i = 0;\nwhile !game::quitting() { i += 1; l.map(\"m\").set(\"p\" + l.id().to_str(), i); game::yield_frame(); }\n";

/// A writer that goes quiet after 120 ticks, `join` needs a room that
/// can actually settle.
const WRITER_FINITE: &str = "use chan;\nlet l = chan::open(\"room\");\nlet i = 0;\nwhile !game::quitting() { if i < 120 { i += 1; l.map(\"m\").set(\"p\" + l.id().to_str(), i); } game::yield_frame(); }\n";

/// A subscriber: same channel open, never writes, drains each tick so
/// it pays the read-side diff a real game loop pays.
const READER: &str = "use chan;\nlet l = chan::open(\"room\");\nwhile !game::quitting() { l.drain(); game::yield_frame(); }\n";

/// Subscriber that doesn't even drain. The floor for delivery cost.
const QUIET: &str =
    "use chan;\nlet l = chan::open(\"room\");\nwhile !game::quitting() { game::yield_frame(); }\n";

fn time_it<R>(mut f: impl FnMut() -> R) -> (R, std::time::Duration) {
    let t0 = Instant::now();
    let r = f();
    black_box(&r);
    (r, t0.elapsed())
}

/// `writers` EMIT nodes then `n - writers` subscribers.
fn room(n: usize, writers: usize, reader: &str) -> Sim {
    let mut srcs: Vec<&str> = Vec::with_capacity(n);
    for _ in 0..writers.min(n) {
        srcs.push(WRITER);
    }
    for _ in writers.min(n)..n {
        srcs.push(reader);
    }
    Sim::mixed(&srcs, 3).unwrap()
}

fn main() {
    let which = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let run = |c: &str| which == "all" || which == c;

    if run("frame-size") {
        // Bytes on the wire per writer per tick, the unit every
        // fan-out multiplies.
        let mut g = Game::compile(WRITER).unwrap();
        let input = (
            literate_eval::game::Input::default(),
            Vec::<literate_eval::game::Ev>::new(),
        );
        let mut sizes = Vec::new();
        for _ in 0..20 {
            g.feed_and_frame(input.0.clone(), input.1.clone()).unwrap();
            for (name, frame) in g.chan_take().unwrap() {
                sizes.push((name, frame.len()));
            }
        }
        let total: usize = sizes.iter().map(|(_, l)| l).sum();
        println!(
            "frame-size: {} frames, mean {} B, total {} B over 20 ticks",
            sizes.len(),
            total / sizes.len().max(1),
            total
        );
        // Inner-doc snapshot growth, what a crash/rejoin replays.
        let snap = g.chan_snapshot("room").unwrap();
        println!(
            "frame-size: inner-doc snapshot after 20 ticks: {} B",
            snap.len()
        );
    }

    if run("star") {
        // Per-tick cost as n grows at fixed writer count, then as the
        // writer count grows at fixed n. Tick count shrinks with n so
        // the big cases finish.
        for writers in [1usize, 8, 32] {
            for n in [8usize, 16, 32, 64, 128] {
                if writers >= n {
                    continue;
                }
                let ticks = (6000 / n).max(20);
                let mut s = room(n, writers, READER);
                let (_, d) = time_it(|| {
                    for _ in 0..ticks {
                        s.tick(&[]).unwrap();
                    }
                });
                let per = d.as_secs_f64() * 1e6 / ticks as f64;
                println!(
                    "star n={n:>4} writers={writers:>2} x{ticks:>4} ticks: {:9.1} µs/tick \
                     (~{:5.1} µs per delivery)",
                    per,
                    per / (writers * (n - 1)) as f64
                );
            }
        }
    }

    if run("growth") {
        // Does a tick get dearer as history accrues? Windowed timings.
        // The inner doc holds every op ever imported; if import cost
        // is superlinear in doc size the windows climb.
        for (n, writers) in [(32usize, 4usize), (32, 16)] {
            let mut s = room(n, writers, READER);
            let total_ticks = 480;
            let window = 80;
            let mut marks = Vec::new();
            let mut t = Instant::now();
            for i in 0..total_ticks {
                s.tick(&[]).unwrap();
                if (i + 1) % window == 0 {
                    marks.push(format!(
                        "t{}: {:7.1}",
                        i + 1,
                        t.elapsed().as_secs_f64() * 1e6 / window as f64
                    ));
                    t = Instant::now();
                }
            }
            println!(
                "growth n={n} writers={writers} µs/tick: {}",
                marks.join(" | ")
            );
        }
    }

    if run("join") {
        // Mass join: settle a busy room, then add subscribers one at a
        // time, each `join` queues a snapshot from every existing
        // node's chans (mesh semantics; in the room it's the host's
        // state-only export per page).
        let n0 = 24;
        let mut srcs: Vec<&str> = Vec::with_capacity(n0);
        for _ in 0..6 {
            srcs.push(WRITER_FINITE);
        }
        for _ in 6..n0 {
            srcs.push(QUIET);
        }
        let mut s = Sim::mixed(&srcs, 3).unwrap();
        s.settle(400).unwrap();
        let joins = 16;
        let (_, d) = time_it(|| {
            for _ in 0..joins {
                s.join(QUIET).unwrap();
            }
        });
        println!(
            "join x{joins} onto n={n0} (120-tick history): {:.1} ms/join enqueue",
            d.as_secs_f64() * 1e3 / joins as f64
        );
        let (_, d) = time_it(|| {
            for _ in 0..200 {
                s.tick(&[]).unwrap();
            }
        });
        println!(
            "join: drain+settle after mass join (n={}): {:.1} ms",
            s.len(),
            d.as_secs_f64() * 1e3
        );
        println!("join: converged = {}", s.converged("room"));
    }

    if run("star-dropall") {
        // Delivery-vs-step split at scale: drop_pct=100 means frames
        // are harvested but never delivered, isolates step+export.
        for n in [32usize, 128] {
            let ticks = (4000 / n).max(20);
            let mut s = room(n, 8, READER).policy(Policy {
                drop_pct: 100,
                ..Default::default()
            });
            let (_, d) = time_it(|| {
                for _ in 0..ticks {
                    s.tick(&[]).unwrap();
                }
            });
            println!(
                "star-dropall n={n:>4} writers=8 x{ticks:>4}: {:9.1} µs/tick (no deliveries)",
                d.as_secs_f64() * 1e6 / ticks as f64
            );
        }
    }
}
