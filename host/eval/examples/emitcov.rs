//! Emit-coverage report for the corpus: splice and instrument each page,
//! compile it to IR, run wasmgen, and write one machine-readable JSON report.
//!
//! usage: emitcov [--out target/emitcov.json] [--games a,b] [--all-games] [--serial]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use api::ApiEntry;
use literate_eval::coverage;
use literate_eval::gamecorpus::{body_names, splice_game};
use lina_wasmgen::{Opts, SinkKind, math_op};

const CORE_GAMES: &[&str] = &[
    "meridian",
    "racer",
    "pong",
    "asteroids",
    "arcade",
    "clash",
    "mimo",
];

fn install_all(api: &mut lina::vm::api::Api<'_, '_>) {
    literate_eval::runtime::install(api, literate_eval::runtime::Runtime::Game);
    coverage::install(api);
}

fn base_reason(reason: &str) -> &str {
    reason.split(" @emit_inst(").next().unwrap_or(reason)
}

fn reason_class(reason: &str) -> String {
    let r = base_reason(reason);
    if r.starts_with("calls skipped body") {
        return "calls skipped body".into();
    }
    if r.starts_with("references skipped body") {
        return "references skipped body".into();
    }
    if r.contains("not materialized: CallNative") {
        return "inst not materialized: CallNative".into();
    }
    if r.contains("not materialized:") {
        let kind = r
            .split("not materialized: ")
            .nth(1)
            .and_then(|s| s.split([' ', '(']).next())
            .unwrap_or("unknown");
        return format!("inst not materialized: {kind}");
    }
    if r.contains("dec has no wasm form") {
        return "dec has no wasm form".into();
    }
    r.to_string()
}

fn classify_native(native: Option<&str>, class: &str) -> String {
    match (native, class) {
        (Some(n), "inst not materialized: CallNative") => format!("{class}: {n}"),
        _ => class.into(),
    }
}

fn native_in_reason(reason: &str, id_name: &HashMap<u32, String>) -> Option<String> {
    let at = reason.find("CallNative { id: ")? + "CallNative { id: ".len();
    let rest = reason[at..]
        .strip_prefix("NativeId(")
        .unwrap_or(&reason[at..]);
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let id = digits.parse::<u32>().ok()?;
    id_name.get(&id).cloned()
}

fn measure(game: &str) -> serde_json::Value {
    let src = match splice_game(game) {
        Ok(s) => s,
        Err(e) => {
            return serde_json::json!({"name": game, "status": "source-error", "error": e.to_string()});
        }
    };
    let plan = match coverage::instrument(&src, None) {
        Ok(p) => p,
        Err(e) => {
            return serde_json::json!({"name": game, "status": "instrument-error", "error": e.to_string()});
        }
    };

    let lib = lina::vm::Vm::new().install_library(|api| install_all(api));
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

    let (program, ir, _srcs) = match lina::vm::Vm::compile_parts_ir(
        &[("main", plan.text.as_str())],
        |api| install_all(api),
    ) {
        Ok(parts) => parts,
        Err(e) => {
            return serde_json::json!({"name": game, "status": "compile-error", "error": e.to_string()});
        }
    };
    if std::env::var("EMITCOV_DUMP_IR").ok().as_deref() == Some(game) {
        if let Some((_, body)) = ir.bodies.iter().next() {
            for (_, block) in body.blocks.iter() {
                for &iid in &block.stream {
                    eprintln!("ir i{} {:?}", iid.index(), body.instructions[iid]);
                }
            }
        }
    }
    let w = match lina_wasmgen::wfull::emit_waffle_ir(
        &ir,
        &program.strs,
        &Opts::default(),
        Some(&sink),
        Some(&math),
        plan.points.len() as u32,
        plan.decisions.len() as u32,
    ) {
        Ok(w) => w,
        Err(e) => return serde_json::json!({"name": game, "status": "emit-error", "error": e}),
    };

    let names = body_names(&program);
    let mut histogram: BTreeMap<String, usize> = BTreeMap::new();
    let skips: Vec<_> = w
        .skipped
        .iter()
        .map(|s| {
            let raw = base_reason(&s.reason).to_string();
            let native = native_in_reason(&raw, &id_name);
            let class = reason_class(&raw);
            let hist = classify_native(native.as_deref(), &class);
            *histogram.entry(hist.clone()).or_insert(0) += 1;
            let mut row = serde_json::json!({
                "body": s.body,
                "name": names.get(&s.body).cloned().unwrap_or_default(),
                "reason": s.reason,
                "class": hist,
            });
            if let Some(n) = native {
                row["native"] = serde_json::json!(n);
            }
            row
        })
        .collect();
    let total = ir.bodies.len();
    serde_json::json!({
        "name": game,
        "status": "ok",
        "bodies_total": total,
        "emitted": w.bodies.len(),
        "skipped": w.skipped.len(),
        "emit_ratio": if total == 0 { 1.0 } else { w.bodies.len() as f64 / total as f64 },
        "wasm_bytes": w.bytes.len(),
        "skips": skips,
        "histogram": histogram,
    })
}

fn all_game_names() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    let mut out: Vec<String> = std::fs::read_dir(&dir)
        .expect("read games dir")
        .filter_map(|e| {
            let e = e.ok()?;
            let n = e.file_name().into_string().ok()?;
            n.strip_suffix(".lina").map(str::to_string)
        })
        .collect();
    out.sort();
    out
}

fn main() {
    let mut out = PathBuf::from("target/emitcov.json");
    let mut games: Vec<String> = CORE_GAMES.iter().map(|s| s.to_string()).collect();
    let mut serial = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = PathBuf::from(args.next().expect("--out PATH")),
            "--games" => {
                games = args
                    .next()
                    .expect("--games a,b")
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "--all-games" => games = all_game_names(),
            "--serial" => serial = true,
            "--help" | "-h" => {
                println!(
                    "usage: emitcov [--out target/emitcov.json] [--games a,b] [--all-games] [--serial]"
                );
                return;
            }
            other => panic!("unknown argument {other}"),
        }
    }

    let rows: Vec<serde_json::Value> = if serial || games.len() <= 1 {
        games.iter().map(|g| measure(g)).collect()
    } else {
        literate_eval::par_map(&games, |g| measure(g))
    };

    let mut totals = (0usize, 0usize, 0usize);
    let mut aggregate: BTreeMap<String, usize> = BTreeMap::new();
    let mut statuses: BTreeMap<String, usize> = BTreeMap::new();
    for row in &rows {
        *statuses
            .entry(row["status"].as_str().unwrap_or("unknown").into())
            .or_insert(0) += 1;
        totals.0 += row["bodies_total"].as_u64().unwrap_or(0) as usize;
        totals.1 += row["emitted"].as_u64().unwrap_or(0) as usize;
        totals.2 += row["skipped"].as_u64().unwrap_or(0) as usize;
        if let Some(h) = row["histogram"].as_object() {
            for (k, v) in h {
                *aggregate.entry(k.clone()).or_insert(0) += v.as_u64().unwrap_or(0) as usize;
            }
        }
    }
    let report = serde_json::json!({
        "schema": 1,
        "lane": "instrumented-corpus-wasmgen",
        "corpus": games,
        "programs": rows,
        "aggregate": {
            "programs_by_status": statuses,
            "bodies_total": totals.0,
            "emitted": totals.1,
            "skipped": totals.2,
            "emit_ratio": if totals.0 == 0 { 1.0 } else { totals.1 as f64 / totals.0 as f64 },
            "skip_reasons": aggregate,
        }
    });
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).expect("create report dir");
    }
    let text = serde_json::to_string_pretty(&report).expect("json");
    std::fs::write(&out, format!("{text}\n")).expect("write report");
    for row in report["programs"].as_array().unwrap() {
        if row["status"] == "ok" {
            println!(
                "{:16} {:4}/{:<4} emitted, {:3} skipped, {:.1}%",
                row["name"].as_str().unwrap(),
                row["emitted"].as_u64().unwrap(),
                row["bodies_total"].as_u64().unwrap(),
                row["skipped"].as_u64().unwrap(),
                row["emit_ratio"].as_f64().unwrap() * 100.0,
            );
        } else {
            println!(
                "{:16} {}",
                row["name"].as_str().unwrap(),
                row["status"].as_str().unwrap()
            );
        }
    }
    println!("wrote {}", out.display());
}
