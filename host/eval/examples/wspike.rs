//! waffle spike on real game sources, `cargo run -p literate-eval --example wspike [game]`
//! Compiles the game like wgprobe, then runs `wfull::emit_waffle_ir` and
//! prints which bodies emit vs skip. `WF_IR_DUMP=<body>` dumps a body's IR.

use lina_wasmgen::Opts;

fn read_game(name: &str) -> Option<String> {
    for dir in ["games", "lessons", "story", "mel"] {
        let p = format!("{}/../web/{dir}/{name}.lina", env!("CARGO_MANIFEST_DIR"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            return Some(s);
        }
    }
    None
}

fn splice(name: &str) -> String {
    let own = read_game(name).unwrap_or_else(|| panic!("read {name}.lina"));
    literate_eval::splice_includes(&own, |inc| read_game(inc))
        .unwrap_or_else(|missing| panic!("{name}: missing includes {missing:?}"))
}

fn body_names(program: &lina::vm::Program) -> std::collections::HashMap<usize, String> {
    let mut names = std::collections::HashMap::new();
    fn walk(
        m: &lina::vm::Module,
        prefix: &str,
        names: &mut std::collections::HashMap<usize, String>,
    ) {
        for (n, f) in &m.functions {
            names.insert(f.body.index(), format!("{prefix}{n}"));
        }
        for (n, sub) in &m.modules {
            walk(sub, &format!("{prefix}{n}::"), names);
        }
    }
    walk(&program.root, "", &mut names);
    names.insert(program.entry.index(), "<top-level>".into());
    names
}

fn main() {
    let mut args = std::env::args().skip(1);
    let cov = args.next().is_some_and(|a| a == "--cov");
    let (game, src) = if cov {
        let game = std::env::args()
            .nth(2)
            .unwrap_or_else(|| "asteroids".into());
        let plan = literate_eval::coverage::instrument(&splice(&game), None).expect("instrument");
        (game.clone(), plan.text)
    } else {
        let game = std::env::args()
            .nth(1)
            .unwrap_or_else(|| "asteroids".into());
        let src = splice(&game);
        (game, src)
    };
    let (program, ir, _sources) = lina::vm::Vm::compile_parts_ir(&[("<compile>", &src)], |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
        literate_eval::coverage::install(api);
    })
    .unwrap_or_else(|e| panic!("compile: {e}"));
    let names = body_names(&program);
    let label = |b: usize| names.get(&b).cloned().unwrap_or_else(|| format!("<{b}>"));

    println!("=== {game}: {} bodies ===", ir.bodies.len());

    if let Ok(dump) = std::env::var("WF_IR_DUMP") {
        let b: usize = dump.parse().unwrap();
        let (_, body) = ir.bodies.iter().nth(b).unwrap();
        for (bkid, block) in body.blocks.iter() {
            println!("  block {}:", bkid.index());
            for &iid in &block.stream {
                println!("    i{} {:?}", iid.index(), body.instructions[iid]);
            }
        }
    }

    // full lane: real inst semantics through waffle's backend.
    let v = lina_wasmgen::wfull::emit_waffle_ir(
        &ir,
        &program.strs,
        &Opts::default(),
        None,
        None,
        0,
        0,
    )
    .expect("emit_waffle_ir");
    println!(
        "wfull: {} emitted, {} skipped, {} bytes",
        v.bodies.len(),
        v.skipped.len(),
        v.bytes.len()
    );
    for s in &v.skipped {
        println!("wfull skip b{} {} : {}", s.body, label(s.body), s.reason);
    }
    if std::env::var("WF_NAMES").is_ok() {
        for b in &v.bodies {
            println!("b{} {}", b.body, label(b.body));
        }
    }
    std::fs::write(format!("/tmp/wspike_{game}.wasm"), &v.bytes).expect("write");
}
