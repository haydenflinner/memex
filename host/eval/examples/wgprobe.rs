//! wasmgen coverage probe, `cargo run -p literate-eval --release --example wgprobe [game]`
//!
//! Compiles a shipped game through the real eval path (`Game::compile_parts`,
//! includes spliced from `host/web/games/`), runs `mimas-wasmgen` over the
//! program, and prints which bodies emit vs skip with reasons. `tick`, the
//! top-level chunk, and anything reachable in a frame are what matter.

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
    let spliced = literate_eval::splice_includes(&own, |inc| read_game(inc))
        .unwrap_or_else(|missing| panic!("{name}: missing includes {missing:?}"));
    // gewatch's data() shim, the level CSV rides in as a polars frame.
    if spliced.contains("data(\"") {
        let csv = std::fs::read_to_string(format!(
            "{}/../../lina/search/mimo/level.csv",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap_or_default()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
        return format!(
            "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{csv}\")!\n}}\n{spliced}"
        );
    }
    spliced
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
    let game = std::env::args().nth(1).unwrap_or_else(|| "mimo".into());
    let src = splice(&game);
    let (program, ir, _sources) = lina::vm::Vm::compile_parts_ir(&[("<compile>", &src)], |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    })
    .unwrap_or_else(|e| panic!("compile: {e}"));
    let names = body_names(&program);
    let label = |b: usize| {
        names
            .get(&b)
            .cloned()
            .unwrap_or_else(|| format!("<anon/closure {b}>"))
    };

    println!("=== {game}: {} bodies total ===", program.chunks.len());

    let report = |tag: &str, w: lina_wasmgen::Wasmgen| {
        println!(
            "--- {tag}: {} emitted, {} skipped, {} bytes ---",
            w.bodies.len(),
            w.skipped.len(),
            w.bytes.len()
        );
        for b in &w.bodies {
            println!("  emit  b{:<4} {}", b.body, label(b.body));
        }
        for s in &w.skipped {
            println!("  skip  b{:<4} {:40} {}", s.body, label(s.body), s.reason);
        }
    };

    let irw = lina_wasmgen::wfull::emit_waffle_ir(
        &ir,
        &program.strs,
        &Opts::default(),
        None,
        None,
        0,
        0,
    )
    .unwrap_or_else(|e| panic!("emit_waffle_ir: {e}"));
    if let Ok(path) = std::env::var("WG_WASM") {
        std::fs::write(&path, &irw.bytes).unwrap_or_else(|e| panic!("write {path}: {e}"));
        eprintln!("wrote ir wasm to {path}");
    }
    report("ir", irw);

    let mut opts = Opts::default();
    opts.fuel = true;
    opts.pause = true;
    opts.coverage = true;
    let w = lina_wasmgen::wfull::emit_waffle_ir(&ir, &program.strs, &opts, None, None, 0, 0)
        .unwrap_or_else(|e| panic!("emit_waffle_ir(instr): {e}"));
    report("ir-instr", w0_dummy(&w));
    dump_imports(&w.bytes);

    // NativeId -> name table so the import list reads as real calls.
    let lib = lina::vm::Vm::new().install_library(|api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    });
    for (id, e) in lib.natives() {
        let name = match e {
            api::ApiEntry::Function(f) => {
                format!("{}::{}", f.module.join("::"), f.name)
            }
            api::ApiEntry::Method(m) => format!("{}.{}", m.name, m.recv_ty),
            _ => continue,
        };
        println!("native {:>4} {}", id.index(), name);
    }
}

fn w0_dummy(w: &lina_wasmgen::Wasmgen) -> lina_wasmgen::Wasmgen {
    lina_wasmgen::Wasmgen {
        bytes: Vec::new(),
        bodies: w.bodies.clone(),
        skipped: w.skipped.clone(),
    }
}

/// Scan the wasm import section: `env.n{id}_{sig}_{ret}` names.
fn dump_imports(bytes: &[u8]) {
    fn leb(b: &[u8], i: &mut usize) -> u64 {
        let mut v = 0u64;
        let mut s = 0;
        loop {
            let x = b[*i];
            *i += 1;
            v |= ((x & 0x7f) as u64) << s;
            if x & 0x80 == 0 {
                break;
            }
            s += 7;
        }
        v
    }
    let mut i = 8usize; // \0asm + version
    while i < bytes.len() {
        let sec = bytes[i];
        i += 1;
        let len = leb(bytes, &mut i) as usize;
        if sec == 2 {
            // import section
            let mut j = i;
            let n = leb(bytes, &mut j);
            println!("=== {} imports ===", n);
            for _ in 0..n {
                let ml = leb(bytes, &mut j) as usize;
                let module = String::from_utf8_lossy(&bytes[j..j + ml]).to_string();
                j += ml;
                let nl = leb(bytes, &mut j) as usize;
                let name = String::from_utf8_lossy(&bytes[j..j + nl]).to_string();
                j += nl;
                let kind = bytes[j];
                j += 1;
                match kind {
                    0 => {
                        let _ = leb(bytes, &mut j);
                    } // func typeidx
                    1 => {
                        j += 2;
                    } // table
                    2 => {
                        let flags = leb(bytes, &mut j);
                        let _ = leb(bytes, &mut j);
                        if flags & 1 != 0 {
                            let _ = leb(bytes, &mut j);
                        }
                    } // memory
                    3 => {
                        j += 2;
                    } // global
                    _ => {}
                }
                println!("  {module}::{name} kind={kind}");
            }
            return;
        }
        i += len;
    }
}
