//! florilegium.mimas. The grown floral margin, ported from the florilegium
//! LuaLaTeX package (data/florilegium). The kit compiles as a `use` include;
//! `FLO_GROW=1` also grows a small sheet end to end (~1 min in dev).

fn games_dir(name: &str) -> String {
    crate::shipped(name.trim_end_matches(".lina")).unwrap()
}

fn compile(page: &str) -> lina::vm::Vm {
    let src = literate_eval::splice_includes(&games_dir(page), |inc| {
        games_dir(&format!("{inc}.lina")).into()
    })
    .unwrap();
    lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap()
}

#[test]
fn florilegium_kit_check_lines_all_pass() {
    let mut vm = compile("florilegium-kit.lina");
    vm.run().unwrap(); // top-level `set_ink(...)` populates RAMP/ACCENT
    let results = vm.run_tests();
    let fails: Vec<String> = results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| format!("{}: {}", r.name, r.error.clone().unwrap_or_default()))
        .collect();
    assert!(fails.is_empty(), "{}", fails.join("\n"));
    assert!(
        results.len() >= 8,
        "expected kit check lines, got {}",
        results.len()
    );
}

#[test]
fn florilegium_page_compiles() {
    compile("florilegium.lina");
}

#[test]
fn florilegium_warnings() {
    if std::env::var("FLO_WARN").is_err() {
        return;
    }
    let vm = compile("florilegium.lina");
    for w in literate_eval::diag::warnings_of(&vm) {
        eprintln!(
            "{}:{}:{} {}",
            w.file,
            w.line,
            w.col,
            w.text.lines().next().unwrap_or("")
        );
    }
}

/// A small sheet, end to end: stems, leaves, the greedy loop and the filler
/// must paint a nonempty deterministic scene of `path` prims inside the page.
#[test]
fn florilegium_grows_a_small_sheet() {
    if std::env::var("FLO_GROW").is_err() {
        return;
    }
    let kit = games_dir("florilegium-kit.lina");
    let probe = r#"
fn live_probe() -> [Ink] {
    grow_page(Geo { pw = 9.0, ph = 9.0, textleft = 4.0, textright = 8.5,
        ytop = 8.5, ybot = 0.6, colright = 2.6, headrule = 8.0, footy = 0.8,
        seed = 7, spill = 0, spilly = 0.0, visitors = true, marks = [], age = null })
}
"#;
    let src = format!("{kit}\n{probe}");
    let grow = || {
        let scenes = literate_eval::live_draws(&src).unwrap();
        assert_eq!(scenes.len(), 1);
        assert!(
            scenes[0].error.is_none(),
            "live_probe: {:?}",
            scenes[0].error
        );
        scenes[0].prims.clone()
    };
    let a = grow();
    let b = grow();
    assert!(
        a.len() > 200,
        "a garden should paint hundreds of prims, got {}",
        a.len()
    );
    assert_eq!(a, b, "same seed must grow the same garden");
    assert!(
        a.iter()
            .all(|p| matches!(p.prim, literate_eval::DrawPrim::Path { .. })),
        "florilegium only paints paths"
    );
}

/// Per-phase op profile of the A4 garden (`FLO_OPS=1`). `grow_stop` ends
/// grow_page after a phase so the deltas show where the 40M live budget goes.
#[test]
fn florilegium_op_profile() {
    if std::env::var("FLO_OPS").is_err() {
        return;
    }
    let kit = games_dir("florilegium-kit.lina");
    let probes = r#"
fn probe_1() -> int { grow_stop = 1; grow_page(a4_geo(7)).len() }
fn probe_2() -> int { grow_stop = 2; grow_page(a4_geo(7)).len() }
fn probe_3() -> int { grow_stop = 3; grow_page(a4_geo(7)).len() }
fn probe_9() -> int { grow_stop = 0; grow_page(a4_geo(7)).len() }
"#;
    let src = format!("{kit}\n{probes}");
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap();
    vm.run().unwrap();
    const BUDGET: u64 = 1 << 60;
    for name in ["probe_1", "probe_2", "probe_3", "probe_9"] {
        vm.set_op_budget(BUDGET);
        match vm.call_fn_result(name) {
            Ok(_) => eprintln!("{name}: {} ops", BUDGET - vm.ops_left()),
            Err(e) => eprintln!("{name}: fault {e}"),
        }
    }
}

/// Op cost of single primitives (`FLO_MICRO=1`): calibrates ops per
/// loop-iteration and per motif, to size the live-budget garden.
#[test]
fn florilegium_micro_profile() {
    if std::env::var("FLO_MICRO").is_err() {
        return;
    }
    let kit = games_dir("florilegium-kit.lina");
    let probes = r#"
fn pm_loop() -> int { let x = 0; for i in 1000000 { x = x + i }; x }
fn pm_leaf() -> int {
    set_transform([78.740157, 0.0, 0.0, -78.740157, 0.0, 29.7 * 78.740157])
    scale(2.0)
    leaf(flo_rng(7))
    flush().len()
}
fn pm_leaflet() -> int {
    set_transform([78.740157, 0.0, 0.0, -78.740157, 0.0, 29.7 * 78.740157])
    scale(1.0)
    leaflet(flo_rng(8))
    flush().len()
}
fn pm_flower() -> int {
    set_transform([78.740157, 0.0, 0.0, -78.740157, 0.0, 29.7 * 78.740157])
    flower(flo_rng(9), 1.75)
    flush().len()
}
fn pm_stem() -> int {
    set_transform([78.740157, 0.0, 0.0, -78.740157, 0.0, 29.7 * 78.740157])
    let pts: [[float]] = []
    let y = 0.0
    while y <= 25.0 { pts.push([2.0 + 0.3 * (y / 5.0).sin(), y]); y = y + 0.25 }
    stem(pts, 0.085, 0.028)
    flush().len()
}
"#;
    let src = format!("{kit}\n{probes}");
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap();
    vm.run().unwrap();
    const BUDGET: u64 = 1 << 60;
    for name in ["pm_loop", "pm_stem", "pm_leaflet", "pm_leaf", "pm_flower"] {
        vm.set_op_budget(BUDGET);
        match vm.call_fn_result(name) {
            Ok(_) => eprintln!("{name}: {} ops", BUDGET - vm.ops_left()),
            Err(e) => eprintln!("{name}: fault {e}"),
        }
    }
}
