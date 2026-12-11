//! bake_emit — compile one page's Mimas to a freestanding wasm module plus
//! the manifest a JS host needs to run it (⚡/page-bake).
//!
//!   cargo run -p literate-eval --example bake_emit -- page.mim out.wasm out.json
//!
//! The manifest holds `natives` (import id → its library name, so the JS
//! glue can serve `env.n{id}_…` imports by name), `strs` (the interned
//! string table the module's string ids index), and the bodies wasmgen
//! emitted or skipped. It compiles against `lina::library::std`, the same
//! library its names come from, so ids and names agree.
use api::ApiEntry;
use lina_wasmgen::math_op;
use serde_json::{json, Map, Value};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [src, wasm_out, json_out] = args.as_slice() else {
        eprintln!("usage: bake_emit page.mim out.wasm out.json");
        std::process::exit(2);
    };
    let source = std::fs::read_to_string(src).expect("read source");

    let lib = lina::vm::Vm::new().install_library(lina::library::std);
    let mut names = Map::new();
    let mut math = lina_wasmgen::MathNatives::new();
    for (id, e) in lib.natives() {
        let name = match e {
            ApiEntry::Function(f) if f.module.is_empty() => f.name.clone(),
            ApiEntry::Function(f) => format!("{}::{}", f.module.join("::"), f.name),
            ApiEntry::Method(m) => format!("{}::{}", m.recv_ty, m.name),
            _ => continue,
        };
        let k = id.index() as u32;
        // the few natives wasmgen inlines when told which ids they are
        match name.as_str() {
            n => {
                if let Some(op) = math_op(n) {
                    math.insert(k, op);
                }
            }
        }
        names.insert(k.to_string(), Value::String(name));
    }

    let (program, ir, _srcs) =
        lina::vm::Vm::compile_parts_ir(&[("main", source.as_str())], lina::library::std)
            .unwrap_or_else(|e| {
                eprintln!("compile: {e}");
                std::process::exit(1);
            });
    let opts = lina_wasmgen::Opts::default();
    let w = lina_wasmgen::wfull::emit_waffle_ir(&ir, &program.strs, &opts, None, Some(&math), 0, 0)
        .unwrap_or_else(|e| {
            eprintln!("emit: {e:?}");
            std::process::exit(1);
        });
    std::fs::write(wasm_out, &w.bytes).expect("write wasm");
    let strs: Vec<Value> = (0..program.strs.len())
        .map(|i| Value::String(program.strs.id_at(i).unwrap_or("").to_string()))
        .collect();
    let manifest = json!({
        "bytes": w.bytes.len(),
        "natives": names,
        "strs": strs,
        "bodies": w.bodies.iter().map(|b| json!({"body": b.body, "name": b.name})).collect::<Vec<_>>(),
        "skipped": w.skipped.iter().map(|s| json!({"body": s.body, "reason": s.reason})).collect::<Vec<_>>(),
    });
    std::fs::write(json_out, serde_json::to_string_pretty(&manifest).unwrap()).expect("write manifest");
    eprintln!("bake_emit: {} bytes, {} bodies, {} skipped", w.bytes.len(), w.bodies.len(), w.skipped.len());
}
