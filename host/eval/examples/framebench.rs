//! Frame-time bench for the immediate draw track: `pong`, `tetris` and
//! `asteroids` run headless for N frames on a fixed input script, and each
//! frame's cost is the VM step (`feed_and_frame`) plus turning its prims
//! into the wire JSON (`game::prim_json`), the work the wasm game host does
//! before the web paints. Prints mean and p95 ms per frame.
//!
//!   cargo build -p literate-eval --profile perf --example framebench
//!   target/perf/examples/framebench [frames] [game ...]
//!   target/perf/examples/framebench --dump asteroids 2000 out.json
//!   target/perf/examples/framebench 3000 --inspect   (inspector open)
//!
//! The input script cycles held keys every 30 frames, so each game moves,
//! turns and fires; the same frames run on every build. Each game runs
//! five times; the run with the lowest mean is reported, since the machine
//! is shared and other jobs only ever add time.
use literate_eval::game::{Game, Input, Key};

const DT: f64 = 1.0 / 60.0;
const KEYS: [&[&str]; 6] = [&[], &["arrowleft"], &["arrowright", " "], &["arrowup"], &["arrowdown", "a"], &["d", "w"]];

fn load(name: &str) -> Game {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    let src = std::fs::read_to_string(dir.join(format!("{name}.lina"))).unwrap();
    let src = literate_eval::splice_includes(&src, |inc| std::fs::read_to_string(dir.join(format!("{inc}.lina"))).ok())
        .unwrap_or_else(|m| panic!("{name}: missing includes {m:?}"));
    Game::compile(&src).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `--dump GAME FRAMES OUT.json`: write the frames' wire specs (the
    // shape the web paints, tf brackets stamped) for a browser paint bench
    if args.first().map(String::as_str) == Some("--dump") {
        let (name, frames, out) = (&args[1], args[2].parse::<usize>().unwrap(), &args[3]);
        let mut g = load(name);
        g.set_rng_seed(1);
        let mut all = Vec::with_capacity(frames);
        for f in 0..frames {
            let held = KEYS[(f / 30) % KEYS.len()].iter().map(|k| Key::from_dom(k)).collect();
            let prims = g.feed_and_frame(Input { held, dt: DT, ..Default::default() }, vec![]).unwrap_or_default();
            let _ = g.take_out();
            let mut specs: Vec<serde_json::Value> = prims.iter().map(literate_eval::game::prim_json).collect();
            literate_eval::stamp_tfs(&mut specs);
            all.push(serde_json::Value::Array(specs));
        }
        std::fs::write(out, serde_json::to_string(&all).unwrap()).unwrap();
        return;
    }
    // `--inspect` times frames with the frame inspector open (each node
    // records its call site), the cost an open inspector adds
    let inspect = args.iter().any(|a| a == "--inspect");
    let args: Vec<String> = args.into_iter().filter(|a| a != "--inspect").collect();
    let frames: usize = args.first().and_then(|a| a.parse().ok()).unwrap_or(2000);
    let games: Vec<String> = if args.len() > 1 { args[1..].to_vec() } else { vec!["pong".into(), "tetris".into(), "asteroids".into()] };
    for name in games {
        let mut best: Option<(f64, f64, f64)> = None;
        for _ in 0..5 {
            let r = run(&name, frames, inspect);
            if best.is_none_or(|b| r.0 < b.0) {
                best = Some(r);
            }
        }
        let (mean, p95, prims) = best.unwrap();
        println!("{name:10} frames {frames}  mean {mean:.4} ms  p95 {p95:.4} ms  prims/frame {prims:.1}");
    }
}

/// One run: (mean ms, p95 ms, prims per frame).
fn run(name: &str, frames: usize, inspect: bool) -> (f64, f64, f64) {
    let mut g = load(name);
    g.set_inspect(inspect);
    // pinned randomness: every build runs the same frames
    g.set_rng_seed(1);
    let mut ms = Vec::with_capacity(frames);
    let mut prims_total = 0usize;
    for f in 0..frames + 200 {
        let held = KEYS[(f / 30) % KEYS.len()].iter().map(|k| Key::from_dom(k)).collect();
        let input = Input { held, dt: DT, ..Default::default() };
        let t = std::time::Instant::now();
        let prims = g.feed_and_frame(input, vec![]).unwrap_or_default();
        let json: Vec<serde_json::Value> = prims.iter().map(literate_eval::game::prim_json).collect();
        let el = t.elapsed().as_secs_f64() * 1000.0;
        let _ = g.take_out();
        if inspect {
            std::hint::black_box(g.prim_lines());
        }
        std::hint::black_box(&json);
        // the first 200 frames warm the caches and are not counted
        if f >= 200 {
            ms.push(el);
            prims_total += prims.len();
        }
    }
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    (mean, ms[(ms.len() as f64 * 0.95) as usize], prims_total as f64 / frames as f64)
}
