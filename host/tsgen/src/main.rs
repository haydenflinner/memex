//! `tsgen [--svelte|--store|--tests-only] [--check] <in.mimas> <out> [--tests <out.gen.test.ts>]`
//! `tsgen sync`       — discover and eject every `.mimas` under `host/web/{rules,components,stores}`
//! `tsgen check-all`  — check freshness of every discovered `.mimas` output

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;
use tsgen::{Paths, batch, eject, eject_store, eject_svelte, eject_tests_in};

const USAGE: &str = "usage:\n  tsgen [--svelte|--store|--tests-only] [--check] <in.mimas> <out> [--tests <out.gen.test.ts>]\n  tsgen sync\n  tsgen check-all";

fn main() -> ExitCode {
    let mut args_vec: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args_vec.first().map(String::as_str) {
        if first == "sync" || first == "check-all" {
            let check_only = first == "check-all";
            let t0 = Instant::now();
            let rep = batch::run_all(Path::new("."), check_only);
            for err in &rep.errors {
                eprintln!("tsgen: {err}");
            }
            for s in &rep.stale {
                eprintln!("tsgen: {s}");
            }
            let ms = t0.elapsed().as_millis();
            if !rep.errors.is_empty() || !rep.stale.is_empty() {
                eprintln!(
                    "tsgen: {} module(s), {} error(s), {} stale ({ms}ms)",
                    rep.total,
                    rep.errors.len(),
                    rep.stale.len()
                );
                return ExitCode::from(1);
            }
            if std::env::var("LINA_TSGEN_CACHE_STATS").is_ok_and(|v| v == "1") {
                eprintln!(
                    "tsgen: chunk cache hits={} misses={} entries={}",
                    rep.cache_hits, rep.cache_misses, rep.cache_entries
                );
            }
            if check_only {
                println!("tsgen: {} module(s) fresh ({ms}ms)", rep.total);
            } else if rep.removed > 0 {
                println!(
                    "tsgen: synced {} module(s) ({} written, {} unchanged, {} removed) in {ms}ms",
                    rep.total, rep.written, rep.unchanged, rep.removed
                );
            } else {
                println!(
                    "tsgen: synced {} module(s) ({} written, {} unchanged) in {ms}ms",
                    rep.total, rep.written, rep.unchanged
                );
            }
            return ExitCode::SUCCESS;
        }
    }

    let mut check = false;
    let mut svelte = false;
    let mut tests_only = false;
    let mut store = false;
    let mut tests: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut args = args_vec.drain(..);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--check" => check = true,
            "--svelte" => svelte = true,
            "--store" => store = true,
            "--tests-only" => tests_only = true,
            "--tests" => match args.next() {
                Some(path) => tests = Some(path),
                None => return usage("--tests needs a path"),
            },
            flag if flag.starts_with("--") => return usage(&format!("unknown flag {flag}")),
            _ => positional.push(arg),
        }
    }
    let [source, module] = positional.as_slice() else {
        return usage("give the source file and the output file");
    };

    let src = match std::fs::read_to_string(source) {
        Ok(src) => src,
        Err(e) => {
            eprintln!("tsgen: {source}: {e}");
            return ExitCode::from(2);
        }
    };
    let paths = Paths { source, module, tests: tests.as_deref() };
    let res = if svelte {
        eject_svelte(&src, &paths)
    } else if store {
        eject_store(&src, &paths)
    } else if tests_only {
        eject_tests_in(Path::new("."), &src, &paths)
    } else {
        eject(&src, &paths)
    };
    let ejected = match res {
        Ok(ejected) => ejected,
        Err(refusals) => {
            for r in &refusals {
                eprintln!("{source}:{r}");
            }
            eprintln!("tsgen: {source}: {} construct(s) outside the subset; nothing written", refusals.len());
            return ExitCode::from(1);
        }
    };

    let outputs = [(Some(module.as_str()), Some(&ejected.module)), (tests.as_deref(), ejected.tests.as_ref())];
    let outputs = outputs.into_iter().filter_map(|(path, text)| Some((path?, text?)));
    if check {
        let mut stale = 0;
        for (path, text) in outputs {
            match std::fs::read_to_string(path) {
                Ok(on_disk) if on_disk == *text => {}
                Ok(_) => {
                    eprintln!("tsgen: {path} is stale: {source} no longer ejects to it");
                    stale += 1;
                }
                Err(e) => {
                    eprintln!("tsgen: {path}: {e}");
                    stale += 1;
                }
            }
        }
        return if stale == 0 { ExitCode::SUCCESS } else { ExitCode::from(1) };
    }
    for (path, text) in outputs {
        if let Some(parent) = Path::new(path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("tsgen: {path}: {e}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn usage(problem: &str) -> ExitCode {
    eprintln!("tsgen: {problem}\n{USAGE}");
    ExitCode::from(2)
}
