//! The edit loop's compile, cold and warm: compile a page, then recompile it
//! after small edits to its own code (a line added at the top of its last
//! `fn`), the way a page is recompiled while someone types in it. Mimas
//! keeps compiled bodies across compiles in one process (`bodycache`), so
//! the warm compiles only redo what an edit touched.
//!     cargo run -p literate-eval --no-default-features --features gen \
//!         --example editprof --profile perf -- web/lessons/wost-kit.mimas [edits]
//! `MIMAS_BODYCACHE=0` for the cold baseline on every compile,
//! `MIMAS_BODYCACHE=check` to verify every hit, `MIMAS_COMPILE_TIMING=1` for
//! the phases and the hit counts.
fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("kit path");
    let edits: usize = args.next().map_or(5, |n| n.parse().expect("edits"));
    let own = std::fs::read_to_string(&path).unwrap();
    let root = std::path::PathBuf::from("web");
    let mut by_stem = std::collections::HashMap::new();
    for dir in ["games", "lessons"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|e| e == "mimas") {
                by_stem.insert(
                    p.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    std::fs::read_to_string(&p).unwrap(),
                );
            }
        }
    }
    let splice = |text: &str| {
        literate_eval::splice_includes(text, |n| by_stem.get(&n.to_lowercase()).cloned()).unwrap()
    };
    // the last line that opens a fn body: an edit goes right below it
    let lines: Vec<&str> = own.lines().collect();
    let at = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("fn ") && l.trim_end().ends_with('{'));
    let edited = |k: usize| -> String {
        let mut out = lines.clone();
        let line = format!("    let __edit = {k};");
        match at {
            Some(i) => out.insert(i + 1, &line),
            None => out.push(""),
        }
        let mut s = out.join("\n");
        if at.is_none() {
            s.push_str(&format!("let __edit = {k};\n"));
        }
        s
    };
    let src = splice(&own);
    println!(
        "{path}: {} lines spliced, edits at {}",
        src.lines().count(),
        at.map_or("the end (no fn)".to_string(), |i| format!("line {}", i + 2))
    );
    let time = |s: &str| {
        let t = std::time::Instant::now();
        literate_eval::run_source_skip_checks(s, &[(1, usize::MAX)]);
        t.elapsed()
    };
    println!("cold   compile + top level {:?}", time(&src));
    println!("same   compile + top level {:?}", time(&src));
    for k in 0..edits {
        println!("edit {k} compile + top level {:?}", time(&splice(&edited(k))));
    }
}
