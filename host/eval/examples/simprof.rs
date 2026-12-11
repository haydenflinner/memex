// Continuous n=16 emit workload for sampling, where does a tick go?
// Time-bounded: every tick grows 16 Loro docs' history + dedup state,
// so an unbounded loop OOMs the machine (learned the hard way). Arg is
// seconds (default 1, turnaround should feel instant; pass more only
// when a sampling profiler needs a longer window).
use literate_eval::sim::Sim;

const EMIT: &str = "use chan;\nlet l = chan::open(\"w\");\nlet i = 0;\nwhile !game::quitting() { i += 1; l.map(\"m\").set(\"k\", i); game::yield_frame(); }\n";

fn main() {
    let secs: f64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1.0);
    let mut s = Sim::new(EMIT, 16, 3).unwrap();
    let t0 = std::time::Instant::now();
    let mut n = 0u64;
    while t0.elapsed().as_secs_f64() < secs {
        s.tick(&[]).unwrap();
        n += 1;
    }
    let d = t0.elapsed().as_secs_f64();
    eprintln!("{n} ticks in {d:.1}s ({:.1} µs/tick)", d * 1e6 / n as f64);
}
