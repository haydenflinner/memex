//! store-kit.mimas. Three stores — `SoA` (a `gone` column beside the
//! rows), `Packed` (a tombstone bitfield beside the payload) and
//! `Linked` (no tombstone at all: the node unlinks on the spot) —
//! share one projected-place contract: `s[i].remove()` erases the
//! i-th live element, `s.live()` iterates the living, `s.pack()`
//! sweeps. The kit's `check` lines run the same program on all three
//! shapes and compare traces: iteration and packing after an erasure
//! read as if the element was never there (swap invariance).

fn games_dir(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

// r[verify lina.sub.remove]
#[test]
fn store_kit_check_lines_all_pass() {
    let src = literate_eval::splice_includes(&games_dir("store-kit.lina"), |inc| {
        crate::shipped(inc)
    })
    .unwrap();
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap_or_else(|e| panic!("store-kit: {e:?}"));
    let results = vm.run_tests();
    let fails: Vec<String> = results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| format!("{}: {}", r.name, r.error.clone().unwrap_or_default()))
        .collect();
    assert!(
        fails.is_empty(),
        "store-kit:\n{}",
        fails.join("\n")
    );
    assert!(
        results.len() > 5,
        "store-kit: expected check lines, got {}",
        results.len()
    );
}
