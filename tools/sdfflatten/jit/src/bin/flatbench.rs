//! `flatbench <flatten.mim> <out-dir>`: time each step of flatten-on-edit
//! natively, for several shapes, and write each shape's flattened source,
//! module and manifest to `<out-dir>` for the node/browser runs.
//!
//! Steps: the flattener's call in the interpreter (`*_src`), the compile
//! of its output against `library::scalar`, and wasmgen's emit. The same
//! source compiled against full std is timed too, for the prelude's share.

use std::time::Instant;

use sdfflatten::{Kit, Natives, codegen, compile};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn main() {
    let mut a = std::env::args().skip(1);
    let kit_path = a.next().expect("usage: flatbench <flatten.mim> <out-dir>");
    let out = a.next().expect("usage: flatbench <flatten.mim> <out-dir>");
    std::fs::create_dir_all(&out).unwrap();
    let kit_src = std::fs::read_to_string(&kit_path).unwrap();
    let t = Instant::now();
    let mut kit = Kit::load(&kit_src).unwrap();
    println!("kit load (compile + run, std): {:.1} ms", ms(t));
    let t = Instant::now();
    let natives = Natives::new();
    println!("natives table (scalar): {:.2} ms", ms(t));
    let std_natives = Natives::std();

    let reps = 7;
    let shapes: Vec<(String, Box<dyn Fn(&mut Kit) -> String>, i64)> = vec![
        ("demo".into(), Box::new(|k: &mut Kit| k.call::<String>("demo_src", ()).unwrap()), 7),
        ("demo_k".into(), Box::new(|k: &mut Kit| k.call::<String>("demo_k_src", (0.12f64,)).unwrap()), 7),
        ("ring8".into(), Box::new(|k: &mut Kit| k.call::<String>("ring_src", (8i64,)).unwrap()), 8),
        ("ring32".into(), Box::new(|k: &mut Kit| k.call::<String>("ring_src", (32i64,)).unwrap()), 32),
        ("ring128".into(), Box::new(|k: &mut Kit| k.call::<String>("ring_src", (128i64,)).unwrap()), 128),
        ("ring512".into(), Box::new(|k: &mut Kit| k.call::<String>("ring_src", (512i64,)).unwrap()), 512),
    ];
    println!("| shape | nodes | lines | flatten ms | compile ms | emit ms | total ms | wasm bytes | std compile ms | std emit ms | std bytes |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|");
    for (label, f, m) in &shapes {
        let nodes = if label.starts_with("demo") {
            7
        } else {
            kit.call::<i64>("ring_nodes", (*m,)).unwrap()
        };
        let (mut bf, mut bc, mut be) = (f64::MAX, f64::MAX, f64::MAX);
        let mut src = String::new();
        let mut emitted = None;
        for _ in 0..reps {
            let t = Instant::now();
            src = f(&mut kit);
            bf = bf.min(ms(t));
            let t = Instant::now();
            let c = compile(&src).unwrap();
            bc = bc.min(ms(t));
            let t = Instant::now();
            let e = codegen(&c, &natives).unwrap();
            be = be.min(ms(t));
            emitted = Some(e);
        }
        let e = emitted.unwrap();
        // the same source against full std: what the prelude costs
        let (mut sc, mut se, mut sb) = (f64::MAX, f64::MAX, 0);
        for _ in 0..3 {
            let t = Instant::now();
            let (program, ir, _) =
                lina::Vm::compile_parts_ir(&[("flat", src.as_str())], library::std).unwrap();
            sc = sc.min(ms(t));
            let t = Instant::now();
            let w = lina_wasmgen::wfull::emit_waffle_ir(
                &ir,
                &program.strs,
                &Default::default(),
                None,
                Some(&std_natives.math),
                0,
                0,
            )
            .unwrap();
            se = se.min(ms(t));
            sb = w.bytes.len();
        }
        println!(
            "| {label} | {nodes} | {} | {bf:.2} | {bc:.2} | {be:.2} | {:.2} | {} | {sc:.1} | {se:.1} | {sb} |",
            src.lines().count(),
            bf + bc + be,
            e.bytes.len()
        );
        if !e.skipped.is_empty() {
            println!("  skipped: {:?}", e.skipped);
        }
        std::fs::write(format!("{out}/{label}.mim"), &src).unwrap();
        std::fs::write(format!("{out}/{label}.wasm"), &e.bytes).unwrap();
        std::fs::write(format!("{out}/{label}.json"), e.manifest(&natives)).unwrap();
    }
}
