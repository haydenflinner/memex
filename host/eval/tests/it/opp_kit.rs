//! opp-kit.mimas. The `Opp` pact (`!x` is the other end;
//! `involutive` checks flip-twice-is-back through the pact) and `Dial`,
//! a reading between two ends kept as weights: `!` swaps them exactly,
//! evidence multiplies them, `snap` rounds to a `bool`. The kit's and the
//! `opps` page's `check` lines are the laws.

fn games_dir(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn checks_pass(page: &str) {
    let src = literate_eval::splice_includes(&games_dir(page), |inc| {
        games_dir(&format!("{inc}.lina")).into()
    })
    .unwrap();
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap_or_else(|e| panic!("{page}: {e:?}"));
    let results = vm.run_tests();
    let fails: Vec<String> = results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| format!("{}: {}", r.name, r.error.clone().unwrap_or_default()))
        .collect();
    assert!(fails.is_empty(), "{page}:\n{}", fails.join("\n"));
    assert!(
        results.len() > 5,
        "{page}: expected check lines, got {}",
        results.len()
    );
}

#[test]
fn opp_kit_check_lines_all_pass() {
    checks_pass("opp-kit.lina");
}

/// The page's checks read its top-level `let`s, so it runs the way the
/// app runs a page: top level first, then the checks (`run_source`).
#[test]
fn dichotomies_page_check_lines_all_pass() {
    let src = literate_eval::splice_includes(&games_dir("opps.lina"), |inc| {
        games_dir(&format!("{inc}.lina")).into()
    })
    .unwrap();
    let r = literate_eval::run_source(&src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(r.top_level_error.is_none(), "{:?}", r.top_level_error);
    let fails: Vec<&str> = r
        .results
        .iter()
        .filter(|c| !c.ok)
        .map(|c| c.message.as_str())
        .collect();
    assert!(fails.is_empty(), "{fails:?}");
    assert!(
        r.results.len() > 10,
        "expected check lines, got {}",
        r.results.len()
    );
}
