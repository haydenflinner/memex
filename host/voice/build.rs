//! Builds the vendored libopus 1.5.2 (opus/, float, no DNN) with cc. On
//! wasm32 it compiles freestanding against wasm-libc/, a header-only shim
//! whose symbols lib.rs and Rust's compiler-builtins provide; that needs
//! a clang with the WebAssembly backend (Apple's has none). Set
//! CC_wasm32_unknown_unknown, or Homebrew's llvm is picked up.

use std::path::Path;

fn sources(mk: &str, var: &str) -> Vec<String> {
    let text = std::fs::read_to_string(Path::new("opus").join(mk)).expect(mk);
    let mut out = Vec::new();
    let mut on = false;
    for line in text.lines() {
        let l = line.trim();
        if !on {
            on = l.starts_with(var) && l[var.len()..].trim_start().starts_with('=');
            continue;
        }
        let f = l.trim_end_matches('\\').trim();
        if !f.is_empty() {
            out.push(format!("opus/{f}"));
        }
        if !l.ends_with('\\') {
            break;
        }
    }
    assert!(!out.is_empty(), "{var} empty in {mk}");
    out
}

fn main() {
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    let mut b = cc::Build::new();
    if wasm && std::env::var_os("CC_wasm32_unknown_unknown").is_none() && std::env::var_os("CC").is_none() {
        for llvm in ["/opt/homebrew/opt/llvm/bin", "/usr/local/opt/llvm/bin"] {
            if Path::new(llvm).join("clang").exists() {
                b.compiler(format!("{llvm}/clang")).archiver(format!("{llvm}/llvm-ar"));
                break;
            }
        }
    }
    for (mk, var) in [
        ("celt_sources.mk", "CELT_SOURCES"),
        ("silk_sources.mk", "SILK_SOURCES"),
        ("silk_sources.mk", "SILK_SOURCES_FLOAT"),
        ("opus_sources.mk", "OPUS_SOURCES"),
        ("opus_sources.mk", "OPUS_SOURCES_FLOAT"),
    ] {
        b.files(sources(mk, var));
    }
    for inc in ["opus/include", "opus/celt", "opus/silk", "opus/silk/float", "opus/src", "opus/dnn"] {
        b.include(inc);
    }
    if wasm {
        b.include("wasm-libc").flag("-ffreestanding").flag("-nostdlib");
    }
    b.define("OPUS_BUILD", None)
        .define("VAR_ARRAYS", None)
        .define("HAVE_LRINTF", None)
        .define("HAVE_LRINT", None)
        .define("PACKAGE_VERSION", "\"1.5.2\"")
        .opt_level(3)
        .warnings(false)
        .compile("opus");
    println!("cargo:rerun-if-changed=opus");
    println!("cargo:rerun-if-changed=wasm-libc");
    println!("cargo:rerun-if-changed=build.rs");
}
