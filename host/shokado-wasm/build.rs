use std::env;
use std::path::PathBuf;

fn find_wasm_clang() -> Option<PathBuf> {
    for var in ["CC_wasm32_unknown_unknown", "WASM_CLANG", "CLANG"] {
        if let Ok(v) = env::var(var) {
            let p = PathBuf::from(v);
            if p.exists() {
                return Some(p);
            }
        }
    }
    for candidate in [
        "/opt/homebrew/opt/llvm/bin/clang",
        "/usr/local/opt/llvm/bin/clang",
        "/usr/bin/clang",
    ] {
        let p = PathBuf::from(candidate);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=csrc/shokado_shim.c");
    println!("cargo:rerun-if-changed=csrc/shokado_shim.h");
    println!("cargo:rerun-if-changed=vendor/shokado/bento.h");
    println!("cargo:rerun-if-changed=vendor/shokado/std.bento");

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let mut build = cc::Build::new();
    build
        .file("csrc/shokado_shim.c")
        .include("csrc")
        .include("vendor/shokado")
        .flag("-std=c11")
        .flag("-O2")
        .define("NDEBUG", None)
        .flag("-ffunction-sections")
        .flag("-fdata-sections")
        .warnings(false);

    if target_arch == "wasm32" {
        if let Some(clang) = find_wasm_clang() {
            build.compiler(clang);
        }
        build.define("SKD_WASM_SLIM", None);
        // Keep llvm-ar matched when compiling wasm32 on macOS
        if env::var_os("AR_wasm32_unknown_unknown").is_none() {
            for candidate in [
                "/opt/homebrew/opt/llvm/bin/llvm-ar",
                "/usr/local/opt/llvm/bin/llvm-ar",
            ] {
                let p = PathBuf::from(candidate);
                if p.exists() {
                    build.archiver(p);
                    break;
                }
            }
        }
    }

    build.compile("shokado_shim");
}
