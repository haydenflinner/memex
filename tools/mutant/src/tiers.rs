//! `mutant tiers`: one mutant, two tiers.
//!
//!     mutant tiers --out T.jsonl [--problem N] [--walks 200] [--stat-walks 0] [--budget-secs N]
//!
//! The subject is the staged walk of a heat problem: the straight-line
//! Nina that `tools/wos/stage.mim` prints for one solid (floats and ints
//! only), which Mimas compiles to wasm. Each mutant of it is run twice,
//! in the interpreter and as compiled wasm under wasmtime, on the same
//! point, walk count and seed.
//!
//! The two tiers are built to give the same bits. So a mutant on which
//! they differ is not a finding about the tests. It is a program on
//! which the interpreter and the compiler disagree: a compiler-bug
//! signal. Mutation makes such programs by the hundred, each one small
//! step off a program that is known to agree.
//!
//! With `--stat-walks N` each mutant also meets the statistical oracle
//! in the compiled tier: 8 seeds of N walks against the problem's exact
//! answer. That is a run the interpreter cannot do inside a build-lock
//! hold, and it gives the kill rate of the oracle itself.

use std::time::{Duration, Instant};

use mutant::{Class, Mutant, mutants};
use serde_json::{Value, json};
use wasmtime::{Config, Engine, Func, Instance, Module, Store, Trap};

use super::{Args, append, die, load, row};

/// The query points of `tools/wos/jit/tests/oracle.rs`.
fn point(which: usize) -> [f64; 3] {
    match which {
        0 => [0.75 * 2.0 / 7.0, 0.75 * 3.0 / 7.0, 0.75 * 6.0 / 7.0],
        1 => [0.3, -0.2, 0.5],
        2 | 8 => [0.1, 0.1, -0.1],
        3 => [-0.55, -0.3, 0.0],
        4 => [0.0, 0.15, 0.1],
        5 => [-0.3, 0.0, 0.0],
        6 => [0.52 * 2.0 / 7.0, 0.52 * 3.0 / 7.0, 0.52 * 6.0 / 7.0],
        _ => [0.3, 0.1, 0.0],
    }
}

/// What one tier said: the bits of `solve` and the count from `hops`.
#[derive(Debug, Clone, PartialEq)]
enum Said {
    Value { solve: u64, hops: i64 },
    /// It stopped with an error or a trap.
    Fault(String),
    /// It ran out of ops or fuel. The two budgets are not the same
    /// measure, so this is compared with nothing.
    Budget,
    /// The tier would not take the program.
    Refused(String),
}

impl Said {
    fn text(&self) -> String {
        match self {
            Said::Value { solve, hops } => format!("{} ({} hops)", f64::from_bits(*solve), hops),
            Said::Fault(e) => format!("fault: {e}"),
            Said::Budget => "out of budget".into(),
            Said::Refused(e) => format!("refused: {e}"),
        }
    }
}

struct Timed {
    said: Said,
    /// compile (and, for wasm, emit and instantiate)
    build_ms: f64,
    run_ms: f64,
    /// ops or fuel the run took
    spent: u64,
}

fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(160).collect()
}

/// The interpreter: compile against `library::scalar`, as the compiled
/// tier does, and call `solve` and `hops`.
fn interp(src: &str, p: [f64; 3], walks: i64, seed: i64, budget: u64) -> Timed {
    let t0 = Instant::now();
    let mut vm = match lina::Vm::compile(src, lina::library::scalar) {
        Ok(vm) => vm,
        Err(e) => return Timed { said: Said::Refused(first_line(&format!("{e:?}"))), build_ms: t0.elapsed().as_secs_f64() * 1e3, run_ms: 0.0, spent: 0 },
    };
    let build_ms = t0.elapsed().as_secs_f64() * 1e3;
    let t1 = Instant::now();
    vm.set_mem_budget(1 << 30);
    let mut spent = 0;
    let said = (|| {
        if let Err(e) = vm.run() {
            return Said::Fault(first_line(&format!("{e}")));
        }
        vm.set_op_budget(budget);
        let solve = vm.call::<f64>("solve", (p[0], p[1], p[2], walks, seed));
        spent += budget.saturating_sub(vm.ops_left());
        let solve = match solve {
            Ok(v) => v,
            Err(e) => return fault_or_budget(&format!("{e}")),
        };
        vm.set_op_budget(budget);
        let hops = vm.call::<i64>("hops", (p[0], p[1], p[2], walks, seed));
        spent += budget.saturating_sub(vm.ops_left());
        match hops {
            Ok(h) => Said::Value { solve: solve.to_bits(), hops: h },
            Err(e) => fault_or_budget(&format!("{e}")),
        }
    })();
    Timed { said, build_ms, run_ms: t1.elapsed().as_secs_f64() * 1e3, spent }
}

fn fault_or_budget(e: &str) -> Said {
    if e.contains("op budget ran out") { Said::Budget } else { Said::Fault(first_line(e)) }
}

/// A staged program as compiled wasm, with fuel so that a loop ends.
struct Wasm {
    store: Store<()>,
    solve: wasmtime::TypedFunc<(f64, f64, f64, i64, i64), f64>,
    hops: wasmtime::TypedFunc<(f64, f64, f64, i64, i64), i64>,
}

fn build_wasm(engine: &Engine, natives: &sdfflatten::Natives, src: &str) -> Result<Wasm, String> {
    let c = sdfflatten::compile(src).map_err(|e| format!("compile: {}", first_line(&e)))?;
    let e = sdfflatten::codegen(&c, natives).map_err(|e| format!("wasmgen: {}", first_line(&e)))?;
    if !e.skipped.is_empty() {
        return Err(format!("wasmgen skipped {:?}", e.skipped));
    }
    let module = Module::new(engine, &e.bytes).map_err(|e| format!("the module does not validate: {}", first_line(&format!("{e:?}"))))?;
    let mut store = Store::new(engine, ());
    let mut imports = Vec::new();
    for imp in module.imports() {
        let ty = imp.ty().func().cloned().ok_or_else(|| format!("non-fn import {}", imp.name()))?;
        let name = imp.name().to_string();
        imports.push(Func::new(&mut store, ty, move |_, _, _| Err(wasmtime::format_err!("staged code called import {name}"))).into());
    }
    store.set_fuel(u64::MAX).unwrap();
    let inst = Instance::new(&mut store, &module, &imports).map_err(|e| format!("instantiate: {}", first_line(&format!("{e:?}"))))?;
    let mut get = |name: &str| -> Result<Func, String> {
        let export = e.export(name).ok_or_else(|| format!("no export for fn {name}"))?;
        inst.get_func(&mut store, export).ok_or_else(|| format!("no wasm export {export}"))
    };
    let (solve, hops) = (get("solve")?, get("hops")?);
    Ok(Wasm {
        solve: solve.typed(&store).map_err(|e| format!("solve: {e}"))?,
        hops: hops.typed(&store).map_err(|e| format!("hops: {e}"))?,
        store,
    })
}

fn trap_text(e: &wasmtime::Error) -> Said {
    match e.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => Said::Budget,
        Some(t) => Said::Fault(format!("trap: {t}")),
        None => Said::Fault(first_line(&format!("{e}"))),
    }
}

fn compiled(engine: &Engine, natives: &sdfflatten::Natives, src: &str, p: [f64; 3], walks: i64, seed: i64, fuel: u64) -> (Timed, Option<Wasm>) {
    let t0 = Instant::now();
    let mut w = match build_wasm(engine, natives, src) {
        Ok(w) => w,
        Err(e) => return (Timed { said: Said::Refused(e), build_ms: t0.elapsed().as_secs_f64() * 1e3, run_ms: 0.0, spent: 0 }, None),
    };
    let build_ms = t0.elapsed().as_secs_f64() * 1e3;
    let t1 = Instant::now();
    let mut spent = 0;
    let said = (|| {
        w.store.set_fuel(fuel).unwrap();
        let solve = w.solve.call(&mut w.store, (p[0], p[1], p[2], walks, seed));
        spent += fuel - w.store.get_fuel().unwrap_or(0);
        let solve = match solve {
            Ok(v) => v,
            Err(e) => return trap_text(&e),
        };
        w.store.set_fuel(fuel).unwrap();
        let hops = w.hops.call(&mut w.store, (p[0], p[1], p[2], walks, seed));
        spent += fuel - w.store.get_fuel().unwrap_or(0);
        match hops {
            Ok(h) => Said::Value { solve: solve.to_bits(), hops: h },
            Err(e) => trap_text(&e),
        }
    })();
    (Timed { said, build_ms, run_ms: t1.elapsed().as_secs_f64() * 1e3, spent }, Some(w))
}

/// How the two tiers compare on one program.
fn verdict(a: &Said, b: &Said) -> &'static str {
    match (a, b) {
        (Said::Refused(_), Said::Refused(_)) => "invalid",
        // the interpreter runs it and the compiler will not take it (or the reverse)
        (Said::Refused(_), _) | (_, Said::Refused(_)) => "refused",
        (Said::Budget, _) | (_, Said::Budget) => "budget",
        (Said::Value { .. }, Said::Value { .. }) if a == b => "agree",
        (Said::Fault(_), Said::Fault(_)) => "agree-fault",
        _ => "DIVERGE",
    }
}

/// The compiled tier against the exact answer: `seeds` runs of `walks`
/// walks; the error of their mean in its own standard errors.
fn z_score(w: &mut Wasm, p: [f64; 3], walks: i64, seeds: i64, truth: f64, fuel: u64) -> Result<(f64, f64), Said> {
    let mut est = Vec::new();
    for i in 0..seeds {
        w.store.set_fuel(fuel).unwrap();
        est.push(w.solve.call(&mut w.store, (p[0], p[1], p[2], walks, 1001 + 1000 * i)).map_err(|e| trap_text(&e))?);
    }
    let n = est.len() as f64;
    let m = est.iter().sum::<f64>() / n;
    let var = est.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (n - 1.0);
    Ok((m, (m - truth) / (var / n).sqrt()))
}

pub fn main(args: &Args) {
    let out = args.need("out");
    let which: usize = args.one("problem").map(|s| s.parse().unwrap_or_else(|_| die("--problem N"))).unwrap_or(0);
    let walks = args.secs("walks", 200.0) as i64;
    let stat_walks = args.secs("stat-walks", 0.0) as i64;
    let seed = 7;
    let deadline = Instant::now() + Duration::from_secs_f64(args.secs("budget-secs", 240.0));

    let mut kit = wos::load();
    let eps = kit.call::<f64>("kit_eps", ()).unwrap();
    let src = kit.call::<String>("program_of", (which as i64, 1.0, eps)).unwrap();
    let p = point(which);
    let truth = wos::exact(&mut kit, which, p);
    let natives = sdfflatten::Natives::new();
    let mut config = Config::new();
    config.consume_fuel(true);
    let engine = Engine::new(&config).unwrap_or_else(|e| die(format!("{e:?}")));

    // the unmutated program: the two tiers must agree before any mutant is read
    let base_i = interp(&src, p, walks, seed, u64::MAX);
    let (base_w, base_wasm) = compiled(&engine, &natives, &src, p, walks, seed, u64::MAX);
    if verdict(&base_i.said, &base_w.said) != "agree" {
        die(format!("the tiers do not agree on the unmutated program: interpreter {}, wasm {}", base_i.said.text(), base_w.said.text()));
    }
    let ops = base_i.spent.saturating_mul(30).max(5_000_000);
    let fuel = base_w.spent.saturating_mul(30).max(50_000_000);
    let mut stat_fuel = 0;
    let mut base_z = None;
    if stat_walks > 0 {
        let mut w = base_wasm.unwrap();
        w.store.set_fuel(u64::MAX).unwrap();
        let t = Instant::now();
        let (m, z) = z_score(&mut w, p, stat_walks, 8, truth, u64::MAX).unwrap_or_else(|e| die(e.text()));
        let secs = t.elapsed().as_secs_f64();
        stat_fuel = ((u64::MAX - w.store.get_fuel().unwrap()) / 8).saturating_mul(30);
        if z.abs() > 5.0 {
            die(format!("the unmutated walk misses the exact answer by {z:.1} standard errors"));
        }
        base_z = Some(json!({ "mean": m, "z": z, "secs": secs }));
    }

    let (ms, skipped) = mutants(&src, &Class::ALL).unwrap_or_else(|e| die(format!("the staged program does not parse: {e}")));
    let (header, mut rows, _) = load(out);
    if header.is_none() {
        append(
            out,
            &json!({ "header": true, "problem": wos::PROBLEMS[which], "which": which, "walks": walks, "seed": seed, "stat_walks": stat_walks, "truth": truth, "mutants": ms.len(), "lines": src.lines().count(),
                "skipped": { "unlocated": skipped.unlocated, "in_checks": skipped.in_checks, "unparseable": skipped.unparseable, "duplicate": skipped.duplicate },
                "baseline": { "value": base_i.said.text(), "interp_build_ms": base_i.build_ms, "interp_run_ms": base_i.run_ms, "interp_ops": base_i.spent,
                    "wasm_build_ms": base_w.build_ms, "wasm_run_ms": base_w.run_ms, "wasm_fuel": base_w.spent, "stat": base_z } }),
        );
    }
    eprintln!(
        "{}: {} mutants of {} lines; baseline {} | interpreter {:.0} + {:.1} ms, wasm {:.0} + {:.2} ms; {} done already",
        wos::PROBLEMS[which], ms.len(), src.lines().count(), base_i.said.text(), base_i.build_ms, base_i.run_ms, base_w.build_ms, base_w.run_ms, rows.len()
    );

    for m in &ms {
        let id = m.id as u64;
        if rows.contains_key(&id) {
            continue;
        }
        if Instant::now() >= deadline {
            eprintln!("time is up at {} of {}; run again to continue", rows.len(), ms.len());
            std::process::exit(3);
        }
        let text = m.apply(&src);
        let i = interp(&text, p, walks, seed, ops);
        let (w, wasm) = compiled(&engine, &natives, &text, p, walks, seed, fuel);
        let v = verdict(&i.said, &w.said);
        let mut r = one(m, v, &i, &w);
        // does this mutant change the answer at all at this point?
        r["same_as_original"] = json!(i.said == base_i.said);
        if stat_walks > 0 && let Some(mut wasm) = wasm {
            let t = Instant::now();
            match z_score(&mut wasm, p, stat_walks, 8, truth, stat_fuel) {
                Ok((mean, z)) => {
                    r["stat_mean"] = json!(mean);
                    // NaN (a mean that is not a number) is a kill
                    r["stat_z"] = json!(if z.is_finite() { z } else { 1e9 });
                    r["stat"] = json!(if z.abs() > 5.0 || !z.is_finite() { "killed" } else { "survived" });
                }
                Err(said) => r["stat"] = json!(if said == Said::Budget { "timeout" } else { "fault" }),
            }
            r["stat_secs"] = json!(t.elapsed().as_secs_f64());
        }
        if v == "DIVERGE" || v == "refused" {
            eprintln!("{v} {id} {}:{} {} | interpreter: {} | wasm: {}", m.line, m.col, m.change(), i.said.text(), w.said.text());
        }
        append(out, &r);
        rows.insert(id, r);
    }
    let mut t = std::collections::BTreeMap::new();
    for r in rows.values() {
        *t.entry(r["verdict"].as_str().unwrap_or("?").to_string()).or_insert(0usize) += 1;
    }
    eprintln!("{t:?}");
}

fn one(m: &Mutant, verdict: &str, i: &Timed, w: &Timed) -> Value {
    let mut r = row(m);
    r["verdict"] = json!(verdict);
    r["interp"] = json!(i.said.text());
    r["wasm"] = json!(w.said.text());
    r["interp_build_ms"] = json!(i.build_ms);
    r["interp_run_ms"] = json!(i.run_ms);
    r["wasm_build_ms"] = json!(w.build_ms);
    r["wasm_run_ms"] = json!(w.run_ms);
    r
}
