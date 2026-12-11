//! carp-kit.mimas. Run every `check` on the page after the datalog solver port.
#[test]
fn carp_kit_checks_pass() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons/carp-kit.lina");
    let src = std::fs::read_to_string(path).unwrap();
    let report = literate_eval::run_source(&src);
    if let Some(e) = &report.compile_error {
        panic!("compile error: {e}");
    }
    let mut failures = vec![];
    for r in &report.results {
        if !r.ok {
            failures.push(format!("L{} {}: {}", r.check.line, r.check.name, r.message));
        }
    }
    assert!(
        failures.is_empty(),
        "failing checks:\n{}",
        failures.join("\n")
    );
    println!("{} checks passed", report.results.len());
}
