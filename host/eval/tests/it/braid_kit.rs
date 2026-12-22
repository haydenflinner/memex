//! braid-kit.mimas. Values that remember the path: `Spin` (a `Move` that
//! counts its winding) and `Braid` (a permutation that keeps its
//! crossings). The `check` lines are the laws. Forgetting respects
//! composition, the braid relation holds, σ₁σ₁ and Δ² are not trivial
//! though their permutations are, and the word problem behind
//! `Braid.same` is Artin's free-group action.

fn compile(page: &str) -> lina::vm::Vm {
    let src = crate::spliced(page);
    lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap()
}

#[test]
fn braid_kit_check_lines_all_pass() {
    let mut vm = compile("braid-kit");
    let results = vm.run_tests();
    let fails: Vec<String> = results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| format!("{}: {}", r.name, r.error.clone().unwrap_or_default()))
        .collect();
    assert!(fails.is_empty(), "{}", fails.join("\n"));
    assert!(
        results.len() > 20,
        "expected kit check lines, got {}",
        results.len()
    );
}

#[test]
fn braids_page_compiles() {
    compile("braids");
}
