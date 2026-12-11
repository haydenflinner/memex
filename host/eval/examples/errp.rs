//! Print compile diagnostics for a shipped `.mimas` page, splicing its
//! `use "kit"` includes like the corpus gate does.
//! `cargo run -p literate-eval --example errp -- ../web/games/tops.mimas`

use literate_eval::{run_source, splice_includes, source_from_path};
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "mimas") {
            out.push(p);
        }
    }
}

fn main() -> ExitCode {
    let path = env::args().nth(1).expect("usage: errp <file.mimas>");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web");
    let mut paths = Vec::new();
    for dir in ["games", "lessons", "story", "mel"] {
        let d = root.join(dir);
        if d.is_dir() {
            walk(&d, &mut paths);
        }
    }
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for p in &paths {
        by_stem
            .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
            .or_insert_with(|| std::fs::read_to_string(p).unwrap());
    }
    let own = source_from_path(&path).expect("read source");
    let src = match splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()) {
        Ok(s) => s,
        Err(missing) => {
            eprintln!("missing includes: {missing:?}");
            return ExitCode::from(2);
        }
    };
    let report = run_source(&src);
    if let Some(e) = report.compile_error {
        println!("{e}");
        return ExitCode::from(1);
    }
    for r in &report.results {
        if !r.ok {
            println!("CHECK-FAIL: {}", r.message);
        }
    }
    println!("compiled clean ({} checks)", report.check_count());
    ExitCode::SUCCESS
}
