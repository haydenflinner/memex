//! Transport bench for `Img::Raster`: what it costs to carry a bitmap a
//! Nina program computed from the VM to the wire, apart from computing it.
//!
//!   cargo build -p literate-eval --profile perf --example rasterbench
//!   target/perf/examples/rasterbench [side ...]        (default 256 512)
//!
//! Two paths, the two a host has:
//!
//! * **page**: `live_draws_diag` on a page whose top-level `let` holds one
//!   raster (the `fields/raster` shape), then the report JSON a host gets.
//!   Three pages share the same pixel loop, so their differences are the
//!   transport: `compute` only counts the pixels, `hold` binds the list,
//!   `raster` draws it.
//! * **game**: a session that draws the same precomputed list every frame
//!   (`game::draw`) with one pixel changed, then the frame's specs. The
//!   pixel list is made once, so a frame's time is the walk and the wire
//!   and nothing else.
//!
//! Each figure is the lowest of several runs: the machine is shared and
//! other jobs only add time. The JSON here is the text wire, base64 in
//! the spec. The browser bench (`host/web/e2e/binfeed_bench.js`) measures
//! both wires end to end, and its figures are the ones in
//! docs/devlog/binfeed-2026-12-01.md.
use literate_eval::game::{Game, Input};
use std::time::Instant;

const RAMP: &str = r#"
fn ramp(n: int) -> [int] {
    let out = []
    for j in 0 .. n {
        for i in 0 .. n {
            out.push(((i * 255 ~/ (n - 1)) << 16) | ((j * 255 ~/ (n - 1)) << 8) | 64)
        }
    }
    out
}
"#;

fn page(kind: &str, n: usize) -> String {
    let tail = match kind {
        "compute" => "let count = ramp(cells).len()\n".to_string(),
        "hold" => "let px = ramp(cells)\nlet count = px.len()\n".to_string(),
        _ => "let pic = [Img::Raster { x = 0.0px, y = 0.0px, w = 256.0px, h = 256.0px, cols = cells, pixels = ramp(cells) }]\n".to_string(),
    };
    format!("{RAMP}\nlet cells = {n}\n{tail}")
}

fn game(n: usize, draw: bool) -> String {
    let body = if draw {
        "game::draw([Img::Raster { x = 0.0px, y = 0.0px, w = 256.0px, h = 256.0px, cols = cells, pixels = px }]);"
    } else {
        r##"game::text(0.0px, 0.0px, "idle", 10.0px, "#fff");"##
    };
    // the list is made by doubling, so a large one fits the first frame's op budget
    format!(
        "let cells = {n}\nlet px = [0x204080]\nwhile px.len() < cells * cells {{ px = px + px }}\nlet t = 0\nwhile !game::quitting() {{\n    px[0] = t\n    t += 1\n    {body}\n    game::yield_frame();\n}}\n"
    )
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn best(runs: usize, mut f: impl FnMut() -> f64) -> f64 {
    (0..runs).map(|_| f()).fold(f64::INFINITY, f64::min)
}

/// The report JSON `liveDrawsSource` builds, less the typeset kinds this
/// page has none of: scenes, `envDraw`, `env`, `envText`, echoes.
fn report_json(out: &literate_eval::LiveOut) -> (String, usize, usize) {
    use serde_json::json;
    let env_draw: serde_json::Map<String, serde_json::Value> =
        out.env_draws.iter().map(|(n, prims)| (n.clone(), literate_eval::live_prims_json(prims))).collect();
    let scenes: Vec<_> = out
        .scenes
        .iter()
        .map(|s| json!({"name": s.name, "error": s.error, "prims": literate_eval::live_prims_json(&s.prims)}))
        .collect();
    let draw_bytes = serde_json::to_string(&env_draw).unwrap().len() + serde_json::to_string(&scenes).unwrap().len();
    let env: serde_json::Map<String, serde_json::Value> =
        out.env.iter().map(|(n, v)| (n.clone(), literate_eval::inspect_json(v))).collect();
    let env_text: serde_json::Map<String, serde_json::Value> =
        out.env.iter().map(|(n, v)| (n.clone(), json!(literate_eval::fmt_inspect(v)))).collect();
    let env_bytes = serde_json::to_string(&env).unwrap().len() + serde_json::to_string(&env_text).unwrap().len();
    let echoes: Vec<_> = out
        .echoes
        .iter()
        .map(|e| json!({"line": e.line, "text": e.text, "value": literate_eval::inspect_json(&e.value), "binding": e.binding}))
        .collect();
    let s = serde_json::to_string(&json!({"scenes": scenes, "echoes": echoes, "env": env, "envText": env_text, "envDraw": env_draw}))
        .unwrap();
    (s, draw_bytes, env_bytes)
}

fn main() {
    let sides: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let sides = if sides.is_empty() { vec![256, 512] } else { sides };
    for &n in &sides {
        println!("== {n} x {n} ({} pixels) ==", n * n);
        // -- page path
        let mut walk = [0.0; 3];
        for (i, kind) in ["compute", "hold", "raster"].iter().enumerate() {
            let src = page(kind, n);
            walk[i] = best(5, || {
                let t = Instant::now();
                let out = literate_eval::live_draws_diag(&src, true, None).unwrap_or_else(|e| panic!("{kind}: {e}"));
                let el = ms(t);
                std::hint::black_box(&out);
                el
            });
        }
        let src = page("raster", n);
        let out = literate_eval::live_draws_diag(&src, true, None).unwrap();
        assert!(
            out.env_draws.iter().any(|(_, p)| p.iter().any(|lp| matches!(lp.prim, literate_eval::DrawPrim::Raster { .. }))),
            "the page drew no raster"
        );
        let mut sizes = (0, 0, 0);
        let text = best(5, || {
            let t = Instant::now();
            let (s, d, e) = report_json(&out);
            let el = ms(t);
            sizes = (s.len(), d, e);
            el
        });
        println!("page  run: compute {:.2} ms  hold {:.2} ms  raster {:.2} ms", walk[0], walk[1], walk[2]);
        println!(
            "page  walk and env, over compute: {:.2} ms   report JSON (text): {:.2} ms, {} bytes ({} draw, {} env)",
            walk[2] - walk[0],
            text,
            sizes.0,
            sizes.1,
            sizes.2
        );
        // -- game path
        let frames = 60;
        let mut per = [0.0; 2];
        for (i, draw) in [false, true].into_iter().enumerate() {
            let mut g = Game::compile(&game(n, draw)).unwrap_or_else(|e| panic!("{e}"));
            for _ in 0..5 {
                let _ = g.feed_and_frame(Input::default(), vec![]).unwrap();
            }
            per[i] = best(frames, || {
                let t = Instant::now();
                let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
                let el = ms(t);
                std::hint::black_box(&prims);
                let _ = g.take_out();
                el
            });
        }
        let mut g = Game::compile(&game(n, true)).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let mut bytes = 0;
        let wire = best(frames, || {
            let t = Instant::now();
            let specs: Vec<serde_json::Value> = prims.iter().map(literate_eval::game::prim_json).collect();
            let s = serde_json::to_string(&specs).unwrap();
            let el = ms(t);
            bytes = s.len();
            el
        });
        println!(
            "game  frame: idle {:.3} ms  raster {:.3} ms  (walk {:.3} ms)   specs JSON (text): {:.3} ms, {} bytes",
            per[0],
            per[1],
            per[1] - per[0],
            wire,
            bytes
        );
    }
}
