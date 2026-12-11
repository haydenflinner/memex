//! C++ → mimas transpiler as a wasm-bindgen module. The C tree-sitter
//! parser needs a libc wasm32-unknown-unknown doesn't have; arborium's
//! vendored runtime + `arborium-sysroot` shims close that gap, so this
//! is an ordinary wasm-pack crate now. (Was: a wasip1 reactor with a
//! hand-rolled WASI shim and packed-pointer ABI, see git history.)

use serde::Serialize;
use wasm_bindgen::prelude::*;

#[cfg(target_family = "wasm")]
#[allow(unused_imports)]
pub use arborium_sysroot::malloc;

#[derive(Serialize)]
struct Diag<'a> {
    line: u32,
    col: u32,
    kind: &'a str,
    msg: &'a str,
}

#[derive(Serialize)]
struct Out<'a> {
    source: String,
    diags: Vec<Diag<'a>>,
    line_map: Vec<(u32, u32)>,
}

/// Transpile UTF-8 C++ → JSON `{source, diags, line_map}`; on a hard
/// parse failure the payload is `{"error": "…"}` instead.
#[wasm_bindgen]
pub fn lina_cpp_transpile(src: &str) -> String {
    mimas_cpp_transpile(src)
}

#[wasm_bindgen]
pub fn mimas_cpp_transpile(src: &str) -> String {
    match cpp::transpile(src) {
        Ok(out) => {
            let diags = out
                .diagnostics
                .iter()
                .map(|d| Diag {
                    line: d.line,
                    col: d.col,
                    kind: match d.kind {
                        cpp::DiagKind::Unsupported => "unsupported",
                        cpp::DiagKind::Approximate => "approximate",
                        cpp::DiagKind::Note => "note",
                    },
                    msg: d.message.as_str(),
                })
                .collect();
            serde_json::to_string(&Out {
                source: out.source,
                diags,
                line_map: out.line_map,
            })
            .unwrap()
        }
        Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
    }
}
