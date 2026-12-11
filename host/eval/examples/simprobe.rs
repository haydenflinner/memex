// Scratch probe: which half of a delivery tick costs. The wire feed
// (`chan_feed`/`import_batch`) or the program's own ops (`attach` on
// set/map)? And does per-tick cost grow with history (O(t) rescans)?
use literate_eval::sim::Sim;
use std::time::Instant;

/// Emits every tick, writes `m.k`.
const EMIT: &str = "use chan;\nlet l = chan::open(\"w\");\nlet i = 0;\nwhile !game::quitting() { i += 1; l.map(\"m\").set(\"k\", i); game::yield_frame(); }\n";
/// Opens the same channel but never writes. Pure receiver.
const RECV: &str =
    "use chan;\nlet l = chan::open(\"w\");\nwhile !game::quitting() { game::yield_frame(); }\n";
/// Writes every tick AND drains. The realistic game loop.
const EMIT_DRAIN: &str = "use chan;\nlet l = chan::open(\"w\");\nlet i = 0;\nwhile !game::quitting() { i += 1; l.map(\"m\").set(\"k\", i); l.drain(); game::yield_frame(); }\n";

fn growth(src: &str, n: usize, label: &str, ticks: usize) {
    let mut s = Sim::new(src, n, 3).unwrap();
    let mut t = Instant::now();
    let mut marks = Vec::new();
    for i in 0..ticks {
        s.tick(&[]).unwrap();
        if i > 0 && i % (ticks / 4) == 0 {
            let d = t.elapsed();
            marks.push(format!(
                "tick {i}: {:8.1} µs/tick",
                d.as_secs_f64() * 1e6 / (ticks / 4) as f64
            ));
            t = Instant::now();
        }
    }
    println!("{label} n={n}: {}", marks.join(" | "));
}

fn main() {
    for n in [8usize, 16] {
        growth(EMIT, n, "emit ", 400);
        growth(EMIT_DRAIN, n, "emit+drain", 400);
    }
    // Mixed: one emitter, n-1 receivers, delivery-only cost at n.
    let mut srcs = vec![EMIT];
    for _ in 0..15 {
        srcs.push(RECV);
    }
    let mut s = Sim::mixed(&srcs, 3).unwrap();
    let t = Instant::now();
    for _ in 0..200 {
        s.tick(&[]).unwrap();
    }
    println!(
        "fanout 1->15 recv-only x200: {:.1} µs/tick",
        t.elapsed().as_secs_f64() * 1e6 / 200.0
    );
    // Quiet sim, no traffic, tick-loop floor.
    let mut s = Sim::new(RECV, 16, 3).unwrap();
    let t = Instant::now();
    for _ in 0..200 {
        s.tick(&[]).unwrap();
    }
    println!(
        "quiet n=16 x200: {:.1} µs/tick",
        t.elapsed().as_secs_f64() * 1e6 / 200.0
    );
}
