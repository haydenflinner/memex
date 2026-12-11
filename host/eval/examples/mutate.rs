//! Mutation-test one page's Mimas checks.
//!
//! `cargo run -p literate-eval --example mutate -- lessons/hw3-ta.mimas --lines 37-138`
//!
//! The input page is scanned before includes are spliced, so reported lines
//! are the file the author edited. Every mutant is then spliced like the app
//! does and its checks run in a fresh deterministic VM. `--raw` treats the
//! input as an already-complete program.

use literate_eval::mutation::{
    evaluate_mutant, evaluate_oracle, human_report, scan, summarize, MutantStatus,
    MutationOperator, OracleSpec, ScanSpec,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const DIRS: [&str; 5] = ["evalworld", "games", "lessons", "story", "mel"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "mimas") {
            out.push(p);
        }
    }
}

fn web_pages() -> HashMap<String, String> {
    let root = std::env::var("DSA_WEB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web")));
    let mut paths = Vec::new();
    for d in DIRS {
        walk(&root.join(d), &mut paths);
    }
    paths.sort();
    let mut by_stem = HashMap::new();
    for d in DIRS {
        for p in paths.iter().filter(|p| p.starts_with(root.join(d))) {
            by_stem
                .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
                .or_insert_with(|| std::fs::read_to_string(p).unwrap());
        }
    }
    by_stem
}

fn usage() {
    eprintln!(
        "usage: mutate <page.mimas> [--lines A-B] [--before-first-check] [--max N] \\\n         [--ops PER-CHECK,TOTAL] [--operators a,b] [--json PATH] [--equivalent IDS] [--list] [--raw]"
    );
}

fn parse_lines(s: &str) -> Option<(usize, usize)> {
    let (a, b) = s.split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(page) = args.first().cloned() else {
        usage();
        return ExitCode::from(2);
    };
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
    };
    let mut scan_spec = ScanSpec::default();
    scan_spec.before_first_check = flag("--before-first-check");
    if let Some(v) = value("--lines") {
        let Some(lines) = parse_lines(v) else {
            eprintln!("--lines wants A-B, 1-based and inclusive");
            return ExitCode::from(2);
        };
        scan_spec.lines = Some(lines);
    }
    if let Some(v) = value("--max") {
        scan_spec.max_mutants = v.parse().ok();
    }
    if let Some(v) = value("--operators") {
        let mut ops = Vec::new();
        for name in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let Some(op) = MutationOperator::parse(name) else {
                eprintln!("unknown mutation operator `{name}`");
                return ExitCode::from(2);
            };
            if !ops.contains(&op) {
                ops.push(op);
            }
        }
        scan_spec.operators = ops;
    }
    let mut oracle_spec = OracleSpec::default();
    if let Some(v) = value("--ops") {
        let parts: Vec<_> = v.split(',').collect();
        if parts.len() != 2 {
            eprintln!("--ops wants PER-CHECK,TOTAL");
            return ExitCode::from(2);
        }
        let (Ok(per), Ok(total)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) else {
            eprintln!("--ops wants integer op budgets");
            return ExitCode::from(2);
        };
        oracle_spec.per_check_ops = per;
        oracle_spec.total_ops = total;
    }

    let path = if Path::new(&page).exists() {
        PathBuf::from(&page)
    } else {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web")).join(&page)
    };
    let own = match literate_eval::source_from_path(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::from(1);
        }
    };
    let mutants = match scan(&own, &scan_spec) {
        Ok(ms) => ms,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::from(1);
        }
    };
    if flag("--list") {
        for m in &mutants {
            println!(
                "#{} L{} {} {} — `{}` → `{}`",
                m.id,
                m.line,
                m.operator.name(),
                m.function,
                m.original,
                m.replacement
            );
        }
        println!("{} mutants", mutants.len());
        return ExitCode::SUCCESS;
    }

    let pages = web_pages();
    let raw = flag("--raw");
    let build = |text: &str| {
        if raw {
            Ok(text.to_string())
        } else {
            literate_eval::splice_includes(text, |n| pages.get(&n.to_lowercase()).cloned())
        }
    };
    let baseline_program = match build(&own) {
        Ok(p) => p,
        Err(missing) => {
            eprintln!("{}: no page for include {missing:?}", path.display());
            return ExitCode::from(1);
        }
    };
    let baseline = evaluate_oracle(&baseline_program, &oracle_spec);
    let equivalent: Vec<usize> = value("--equivalent")
        .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_default();
    let mut outcomes = Vec::new();
    for m in mutants {
        let program = match build(&m.text) {
            Ok(p) => p,
            Err(missing) => {
                eprintln!("{}: mutant splice missed {missing:?}", path.display());
                return ExitCode::from(1);
            }
        };
        let mut outcome = evaluate_mutant(m, &program, &oracle_spec);
        if equivalent.contains(&outcome.mutant.id) {
            outcome.status = MutantStatus::Equivalent;
        }
        outcomes.push(outcome);
    }
    let report = summarize(
        &own,
        scan_spec.operators,
        oracle_spec.seed,
        baseline,
        outcomes,
    );
    if let Some(path) = value("--json") {
        match serde_json::to_string_pretty(&report) {
            Ok(json) => {
                if let Err(e) = std::fs::write(path, json) {
                    eprintln!("{path}: {e}");
                    return ExitCode::from(1);
                }
            }
            Err(e) => {
                eprintln!("json: {e}");
                return ExitCode::from(1);
            }
        }
    }
    print!("{}", human_report(&report));
    if report.baseline.passes() {
        ExitCode::SUCCESS
    } else {
        eprintln!("baseline oracle failed; mutation results are not meaningful");
        ExitCode::from(2)
    }
}
