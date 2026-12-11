//! Compile an already-assembled browser concat with the eval host library.
//! `MIMAS_COMPILE_TIMING=1` prints pipeline laps; with `old new`, prints
//! program-byte hashes for base/edit/base so incremental caches can prove
//! byte equality across a real page-shaped edit.

use std::time::Instant;

fn hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn compile(src: &str) -> (usize, u64) {
    let src = literate_eval::manifest::with_host_marks(src);
    let (program, _) = lina::vm::Vm::compile_parts(
        &[("<compile>", src.as_ref())],
        |api| literate_eval::runtime::install(api, literate_eval::runtime::Runtime::Notebook),
    )
    .unwrap_or_else(|e| panic!("compile failed: {e}"));
    (program.bytes.len(), hash(&program.bytes))
}

fn compile_bytes(src: &str) -> (Vec<u8>, usize, u64) {
    let src = literate_eval::manifest::with_host_marks(src);
    let (program, _) = lina::vm::Vm::compile_parts(
        &[("<compile>", src.as_ref())],
        |api| literate_eval::runtime::install(api, literate_eval::runtime::Runtime::Notebook),
    )
    .unwrap_or_else(|e| panic!("compile failed: {e}"));
    let len = program.bytes.len();
    let h = hash(&program.bytes);
    (program.bytes, len, h)
}

fn assert_ckpt_equal(label: &str, text: &str) {
    // Exact cache-on/cache-off equality for the foreign solve checkpoint.
    // The toggle is read at solve time, so both shapes can live in one
    // process; codegen bodycache reuse is immaterial to the byte compare.
    unsafe { std::env::set_var("MIMAS_SOLVECKPT", "0") };
    let (off, off_len, off_hash) = compile_bytes(text);
    unsafe { std::env::set_var("MIMAS_SOLVECKPT", "1") };
    let (on_prime, _, _) = compile_bytes(text);
    let (on, on_len, on_hash) = compile_bytes(text);
    assert_eq!(off, on_prime, "{label}: first checkpointed compile differs from cache-off bytes");
    assert_eq!(off, on, "{label}: warm checkpointed compile differs from cache-off bytes");
    println!("diff {label} identical cache-off {off_len} {off_hash:016x} cache-on {on_len} {on_hash:016x}");
}

fn assert_parse_equal(label: &str, text: &str) {
    unsafe { std::env::set_var("MIMAS_INCREMENTAL_PARSE", "0") };
    let (whole, whole_len, whole_hash) = compile_bytes(text);
    unsafe { std::env::set_var("MIMAS_INCREMENTAL_PARSE", "1") };
    let (split_prime, _, _) = compile_bytes(text);
    let (split, split_len, split_hash) = compile_bytes(text);
    assert_eq!(whole, split_prime, "{label}: first incremental-parse compile differs from whole-parse bytes");
    assert_eq!(whole, split, "{label}: warm incremental-parse compile differs from whole-parse bytes");
    println!("parse-diff {label} identical whole {whole_len} {whole_hash:016x} split {split_len} {split_hash:016x}");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: concatprof <assembled> [old new]");
    let spliced = std::fs::read_to_string(path).expect("source reads");
    let src = literate_eval::imports::slice(&spliced);
    println!("input {} bytes, sliced {} bytes", spliced.len(), src.len());
    if std::env::var_os("LINA_CONCAT_DIFF").or_else(|| std::env::var_os("MIMAS_CONCAT_DIFF")).is_some() {
        assert_ckpt_equal("base", &src);
        assert_parse_equal("base", &src);
    }
    if let (Some(old), Some(new)) = (args.next(), args.next()) {
        let edited = src.replacen(&old, &new, 1);
        assert_ne!(src, edited, "edit pattern must occur");
        if std::env::var_os("LINA_CONCAT_DIFF").or_else(|| std::env::var_os("MIMAS_CONCAT_DIFF")).is_some() {
            assert_ckpt_equal("edit", &edited);
            assert_parse_equal("edit", &edited);
        }
        let mut base_shape = None;
        for (label, text) in [("base_prime", &src), ("edit", &edited), ("base_again", &src)] {
            let start = Instant::now();
            let (len, hash) = compile(text);
            println!("{label} {len} {hash:016x} in {:?}", start.elapsed());
            if label == "base_prime" {
                base_shape = Some((len, hash));
            } else if label == "edit" {
                assert_ne!(Some((len, hash)), base_shape, "edit must change program bytes");
            } else {
                assert_eq!(Some((len, hash)), base_shape, "returning to base must restore bytes exactly");
            }
        }
    } else {
        for label in ["prime", "warm", "warm_again"] {
            let start = Instant::now();
            let (len, hash) = compile(&src);
            println!("{label} {len} {hash:016x} in {:?}", start.elapsed());
        }
    }
}
