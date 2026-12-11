//! The differential test: a flattened shape, compiled to wasm, must give
//! the tree walk's grid sum. The oracle is `sdf` in `flatten.mim`, run by
//! the Mimas interpreter; the candidate is `flat`'s output for the same
//! shape, compiled by Mimas + wasmgen and run under wasmtime.
//!
//! `flat` repeats `sdf`'s arithmetic in the same order, so the two agree
//! to the bit, not only to rounding. The test asserts bit equality.

use sdfflatten::{Kit, Natives, codegen, compile};
use wasmtime::{Engine, Func, Instance, Module, Store, Val};

const KIT: &str = include_str!("../../flatten.lina");

/// Run `grid_sum(n)` from the emitted module. Every import traps: the
/// flattened program must need none.
fn run_grid(bytes: &[u8], export: &str, n: i64) -> f64 {
    let engine = Engine::default();
    let module = Module::new(&engine, bytes).expect("module validates");
    let mut store = Store::new(&engine, ());
    let mut imports = Vec::new();
    for imp in module.imports() {
        let ty = imp.ty().func().cloned().unwrap_or_else(|| panic!("non-fn import {}", imp.name()));
        let name = imp.name().to_string();
        imports.push(
            Func::new(&mut store, ty, move |_, _, _| panic!("flattened code called import {name}"))
                .into(),
        );
    }
    let inst = Instance::new(&mut store, &module, &imports).expect("instantiate");
    let f = inst.get_func(&mut store, export).expect("export");
    let mut out = [Val::F64(0)];
    f.call(&mut store, &[Val::I64(n)], &mut out).expect("call");
    out[0].unwrap_f64()
}

fn check(natives: &Natives, label: &str, src: String, oracle: f64, n: i64) {
    let c = compile(&src).unwrap_or_else(|e| panic!("{label}: flattened source does not compile: {e}\n{src}"));
    let e = codegen(&c, natives).unwrap();
    assert!(e.skipped.is_empty(), "{label}: skipped {:?}", e.skipped);
    let got = run_grid(&e.bytes, e.export("grid_sum").expect("grid_sum export"), n);
    eprintln!("{label}: n={n} tree {oracle:.10} flat {got:.10}");
    assert_eq!(got.to_bits(), oracle.to_bits(), "{label}: tree {oracle} flat {got}");
}

#[test]
fn flattened_shapes_match_the_tree_walk() {
    let mut kit = Kit::load(KIT).unwrap();
    let natives = Natives::new();

    // the spike's figure: 4831.2931 at 256^2
    let oracle = kit.call::<f64>("demo_grid", (256i64,)).unwrap();
    assert!((oracle - 4831.2931).abs() < 1e-4, "{oracle}");
    let src = kit.call::<String>("demo_src", ()).unwrap();
    check(&natives, "demo", src, oracle, 256);

    for k in [0.05f64, 0.1, 0.3] {
        let oracle = kit.call::<f64>("demo_k_grid", (k, 128i64)).unwrap();
        let src = kit.call::<String>("demo_k_src", (k,)).unwrap();
        check(&natives, &format!("demo_k({k})"), src, oracle, 128);
    }
    for m in [1i64, 3, 10, 40] {
        let oracle = kit.call::<f64>("ring_grid", (m, 64i64)).unwrap();
        let src = kit.call::<String>("ring_src", (m,)).unwrap();
        check(&natives, &format!("ring({m})"), src, oracle, 64);
    }
}
