//! cue-kit.mimas. CUE-style value unification on a `CVal` ADT, riding
//! operator overloading (`&` ⇒ `meet`, `|` ⇒ `join`). The `check` lines are
//! the lattice laws (identity, annihilation, struct merges, bounds, disj
//! distribution, default resolution) and every one must pass.

fn games_dir(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn cue_kit_check_lines_all_pass() {
    let src = games_dir("cue-kit.lina");
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
    })
    .unwrap();
    let results = vm.run_tests();
    let fails: Vec<String> = results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| format!("{}: {}", r.name, r.error.clone().unwrap_or_default()))
        .collect();
    assert!(fails.is_empty(), "{}", fails.join("\n"));
    assert!(!results.is_empty(), "expected kit check lines");
}
