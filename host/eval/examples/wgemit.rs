//! wgemit <game> <outdir> [target_line]. Regenerate the search/watch-GUI
//! artifact set through the real eval path (splice -> instrument ->
//! compile_parts_ir -> wfull::emit_waffle_ir with the cov sink):
//!
//!   <outdir>/src_plain.mimas. Spliced source (pre-instrumentation)
//!   <outdir>/src.mimas, plan.text (instrumented source)
//!   <outdir>/plan.json. {decisions, own, points}
//!   <outdir>/game.wasm. Emitted module
//!   <outdir>/manifest.json. {adts, bodies, bytes, names, natives,
//!                              skipped, strs, target_line}
//!
//! `driver.mjs` consumes natives (env.n* import binding), adts (heap
//! decode), target_line (solve goal); bodies/names/strs are informational.

use std::collections::HashMap;

use api::ApiEntry;
use literate_eval::coverage;
use literate_eval::gamecorpus::{body_names, splice_game};
use lina_wasmgen::{Opts, SinkKind, math_op};

fn main() {
    let mut args = std::env::args().skip(1);
    let game = args
        .next()
        .expect("usage: wgemit <game> <outdir> [target_line]");
    let out = args
        .next()
        .expect("usage: wgemit <game> <outdir> [target_line]");
    let target_line: usize = args.next().map(|s| s.parse().unwrap()).unwrap_or(0);

    let src_plain = splice_game(&game).unwrap_or_else(|e| panic!("{e}"));
    let plan = coverage::instrument(&src_plain, None).expect("instrument");

    // Same native install + sink/math split as WasmGame::compile_cov.
    let install = |api: &mut lina::vm::api::Api<'_, '_>| {
        lina::library::std(api);
        literate_eval::game::install(api);
        coverage::install(api);
    };
    let lib = lina::vm::Vm::new().install_library(|api| install(api));
    let mut id_name: HashMap<u32, String> = HashMap::new();
    let mut sink = lina_wasmgen::CovSink::new();
    let mut math = lina_wasmgen::MathNatives::new();
    for (id, e) in lib.natives() {
        let name = match e {
            ApiEntry::Function(f) => {
                if f.module.is_empty() {
                    f.name.clone()
                } else {
                    format!("{}::{}", f.module.join("::"), f.name)
                }
            }
            ApiEntry::Method(m) => format!("{}::{}", m.recv_ty, m.name),
            _ => continue,
        };
        let k = id.index() as u32;
        match name.as_str() {
            "cov::hit" => {
                sink.insert(k, SinkKind::Point);
            }
            "cov::pass" => {
                sink.insert(k, SinkKind::PointPass);
            }
            "cov::begin" => {
                sink.insert(k, SinkKind::Begin);
            }
            "cov::lhs" | "cov::rhs" => {
                sink.insert(k, SinkKind::Leaf);
            }
            "cov::cond" => {
                sink.insert(k, SinkKind::Cond);
            }
            "cov::cmp" => {
                sink.insert(k, SinkKind::Cmp);
            }
            "cov::dec" => {
                sink.insert(k, SinkKind::Dec);
            }
            n => {
                if let Some(op) = math_op(n) {
                    math.insert(k, op);
                }
            }
        }
        id_name.insert(k, name);
    }

    let (program, ir, _srcs) =
        lina::vm::Vm::compile_parts_ir(&[("main", plan.text.as_str())], |api| install(api))
            .unwrap_or_else(|e| panic!("compile: {e}"));
    let w = lina_wasmgen::wfull::emit_waffle_ir(
        &ir,
        &program.strs,
        &Opts::default(),
        Some(&sink),
        Some(&math),
        plan.points.len() as u32,
        plan.decisions.len() as u32,
    )
    .unwrap_or_else(|e| panic!("emit_waffle_ir: {e}"));

    std::fs::create_dir_all(&out).expect("mkdir");
    let w = w;
    std::fs::write(format!("{out}/src_plain.lina"), &src_plain).expect("src_plain");
    std::fs::write(format!("{out}/src.lina"), &plan.text).expect("src");
    std::fs::write(format!("{out}/game.wasm"), &w.bytes).expect("wasm");
    std::fs::write(
        format!("{out}/plan.json"),
        serde_json::json!({
            "decisions": plan.decisions,
            "own": plan.own,
            "points": plan.points,
        })
        .to_string(),
    )
    .expect("plan.json");

    let names = body_names(&program);
    let manifest = serde_json::json!({
        "adts": program
            .struct_names
            .iter()
            .map(|(aid, name)| {
                (
                    name.clone(),
                    serde_json::json!({
                        "fields": program.field_names.get(aid).cloned().unwrap_or_default(),
                        "id": aid.index() as u32,
                    }),
                )
            })
            .collect::<serde_json::Map<_, _>>(),
        "bodies": w
            .bodies
            .iter()
            .map(|b| serde_json::json!({"body": b.body, "func": b.func, "name": b.name}))
            .collect::<Vec<_>>(),
        "bytes": w.bytes.len(),
        "names": names
            .iter()
            .map(|(b, n)| (b.to_string(), serde_json::json!(n)))
            .collect::<serde_json::Map<_, _>>(),
        "natives": id_name
            .iter()
            .map(|(i, n)| (i.to_string(), serde_json::json!(n)))
            .collect::<serde_json::Map<_, _>>(),
        "skipped": w
            .skipped
            .iter()
            .map(|s| serde_json::json!({"body": s.body, "reason": s.reason}))
            .collect::<Vec<_>>(),
        "strs": (0..program.strs.len())
            .filter_map(|i| program.strs.id_at(i))
            .collect::<Vec<_>>(),
        "target_line": target_line,
    });
    std::fs::write(format!("{out}/manifest.json"), manifest.to_string()).expect("manifest");

    println!(
        "{game}: {} emitted, {} skipped, {} bytes -> {out}/",
        w.bodies.len(),
        w.skipped.len(),
        w.bytes.len()
    );
    for s in &w.skipped {
        eprintln!(
            "  skip b{} {}: {}",
            s.body,
            names.get(&s.body).cloned().unwrap_or_default(),
            s.reason
        );
    }
}
