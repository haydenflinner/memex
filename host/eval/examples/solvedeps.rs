//! Dependency-closure coverage for incremental solving on an assembled page.

fn main() {
    let path = std::env::args().nth(1).expect("usage: solvedeps <assembled>");
    let spliced = std::fs::read_to_string(path).expect("source reads");
    let sliced = literate_eval::imports::slice(&spliced);
    let src = literate_eval::manifest::with_host_marks(&sliced);
    let library = lina::vm::Vm::new().install_library(|api| {
        literate_eval::runtime::install(api, literate_eval::runtime::Runtime::Notebook)
    });
    let loaded = solve::load_files([("<compile>", src.as_ref())], &library);
    if !loaded.errors.is_empty() {
        for e in &loaded.errors { eprintln!("{e}"); }
        std::process::exit(1);
    }
    let asts: Vec<_> = loaded.asts.iter().collect();
    let report = loaded.solver.dependency_report(&asts);
    println!(
        "functions {} foreign {} own {} frozen-closure-own {} ({:.1}% of own)",
        report.functions.len(),
        report.foreign_functions,
        report.own_functions,
        report.frozen_closure_own_functions,
        100.0 * report.frozen_closure_own_functions as f64 / report.own_functions.max(1) as f64,
    );
    println!(
        "std-only-closure-own {} ({:.1}% of own)",
        report.std_closure_own_functions,
        100.0 * report.std_closure_own_functions as f64 / report.own_functions.max(1) as f64,
    );
    let unresolved: usize = report.functions.iter().map(|f| f.unresolved_idents).sum();
    let missing_root = report.functions.iter().filter(|f| f.dec.is_none()).count();
    println!("unresolved idents {unresolved}, functions without root dec {missing_root}");
    let foreign_touching_own = report.functions.iter().filter(|f| f.foreign && !f.own_dependents.is_empty()).count();
    let foreign_direct_own = report.functions.iter().filter(|f| {
        f.foreign && f.direct.iter().any(|d| f.own_dependents.contains(d))
    }).count();
    println!("foreign functions transitively touching own {foreign_touching_own}/{}; direct-own-edge rows about {foreign_direct_own}", report.foreign_functions);
    let mut own: Vec<_> = report.functions.iter().filter(|f| !f.foreign).collect();
    own.sort_by_key(|f| f.own_dependents.len());
    println!("least own-dependent own functions:");
    for f in own.iter().take(12) {
        println!("  {} direct {} transitive {} own-deps {} unresolved {}", f.name, f.direct.len(), f.transitive.len(), f.own_dependents.len(), f.unresolved_idents);
    }
    println!("most own-dependent own functions:");
    for f in own.iter().rev().take(8) {
        println!("  {} direct {} transitive {} own-deps {} unresolved {}", f.name, f.direct.len(), f.transitive.len(), f.own_dependents.len(), f.unresolved_idents);
    }
}
