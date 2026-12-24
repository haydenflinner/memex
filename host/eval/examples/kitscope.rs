//! Compile every `use "x"` target standalone (splicing its own `use`s)
//! and print compile errors — undefined names here are names the kit
//! expects the includer to provide.
use literate_eval::shipped;

fn main() {
    let root = shipped::root();
    let (pages, _) = shipped::pages();
    let by_stem = shipped::sources();
    // every name that appears as a `use "x"` target
    let mut targets: Vec<String> = Vec::new();
    for src in by_stem.values() {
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
        let (Some(src), Some(p)) = (by_stem.get(name), pages.get(name)) else {
            println!("{name:22} MISSING TARGET");
            continue;
        };
        let spliced = match literate_eval::splice_includes(src, shipped::resolver_from(p)) {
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
