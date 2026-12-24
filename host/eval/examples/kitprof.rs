//! Where a page's check run goes: the compile with the top level, and
//! the checks. `MIMAS_COMPILE_TIMING=1` splits the compile into its phases
//! and the optimizer into its passes.
//! ⚡/check-compile scoping. Builds without `pl`:
//!     MIMAS_SOLVE_TIMING=1 cargo run -p literate-eval --no-default-features \
//!         --features gen --example kitprof -- web/lessons/wost-kit.lina
fn main() {
    let path = std::env::args().nth(1).expect("kit path");
    let own = std::fs::read_to_string(&path).unwrap();
    let src = literate_eval::splice_includes(&own, literate_eval::shipped::resolver_from(std::path::Path::new(&path))).unwrap();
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
