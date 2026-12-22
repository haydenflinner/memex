//! logic-kit.mimas, `nand`/`nor` as first-class gates (word `a nand b`
//! or glyph `a ⍲ b`), the lazy/eager fork (`&&`/`||` walk points,
//! `&`/`|`/`⍲`/`⍱` read the whole extent), quantifier laws, De Morgan
//! duality as a higher-order fn, sheffer completeness from both bases,
//! and `Tri` three-valued overloads. Every `check` line must pass.

#[test]
fn logic_kit_check_lines_all_pass() {
    let src = crate::spliced("logic-kit");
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
