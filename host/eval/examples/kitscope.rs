//! Compile every `use "x"` target standalone (splicing its own `use`s)
//! and print compile errors — undefined names here are names the kit
//! expects the includer to provide.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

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

fn main() {
    let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web"));
    let mut paths = Vec::new();
    for dir in ["games", "lessons", "story", "mel", "evalworld"] {
        let d = root.join(dir);
        if d.is_dir() {
            walk(&d, &mut paths);
        }
    }
    let mut by_stem: HashMap<String, (String, PathBuf)> = HashMap::new();
    for p in &paths {
        by_stem
            .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
            .or_insert_with(|| (std::fs::read_to_string(p).unwrap(), p.clone()));
    }
    // every name that appears as a `use "x"` target
    let mut targets: Vec<String> = Vec::new();
    for (_, (src, _)) in &by_stem {
        for l in src.lines() {
            let t = l.trim();
            if let Some(rest) = t.strip_prefix("use \"").and_then(|r| r.strip_suffix("\";")) {
                targets.push(rest.to_lowercase());
            }
        }
    }
    targets.sort();
    targets.dedup();
    for name in &targets {
        let Some((src, p)) = by_stem.get(name) else {
            println!("{name:22} MISSING TARGET");
            continue;
        };
        let spliced = match literate_eval::splice_includes(src, |n| {
            by_stem.get(&n.to_lowercase()).map(|(s, _)| s.clone())
        }) {
            Ok(s) => s,
            Err(m) => {
                println!("{name:22} SPLICE-FAIL {m:?}");
                continue;
            }
        };
        let rep = literate_eval::run_source(&spliced);
        if let Some(e) = rep.compile_error {
            let rel = p.strip_prefix(&root).unwrap();
            println!("{name:22} FAIL {}\n    {}", rel.display(), e.lines().take(6).collect::<Vec<_>>().join("\n    "));
        }
    }
}
