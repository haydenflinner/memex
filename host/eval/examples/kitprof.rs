//! Where a page's check run goes: the compile with the top level, and
//! the checks. `MIMAS_COMPILE_TIMING=1` splits the compile into its phases
//! and the optimizer into its passes.
//! ⚡/check-compile scoping. Builds without `pl`:
//!     MIMAS_SOLVE_TIMING=1 cargo run -p literate-eval --no-default-features \
//!         --features gen --example kitprof -- web/lessons/wost-kit.mimas
fn main() {
    let path = std::env::args().nth(1).expect("kit path");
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
    let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()).unwrap();
    println!("{path}: {} lines spliced", src.lines().count());
    // compile + top level: every check blanked; the whole run adds the checks
    for round in 0..3 {
        let t = std::time::Instant::now();
        literate_eval::run_source_skip_checks(&src, &[(1, usize::MAX)]);
        let compile_top = t.elapsed();
        let t = std::time::Instant::now();
        let all = literate_eval::run_source(&src);
        let whole = t.elapsed();
        println!(
            "round {round}: compile + top level {compile_top:?} | {} checks {:?} ({} ops)",
            all.check_count(),
            whole.saturating_sub(compile_top),
            all.ops
        );
    }
}
