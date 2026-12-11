//! Probe the real seed.wasm through the file resolver: loads
//! `mindvirus/seed/target/…/mindseed.wasm` and typesets a doc that
//! calls `manifest()`/`chunk()`. `cargo run -p literate-typeset
//! --example seed_probe` after `cargo build` in mindvirus/seed.

use literate_typeset::Typesetter;
use std::collections::HashMap;

fn main() {
    let wasm = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../mindvirus/seed/target/wasm32-unknown-unknown/release/mindseed.wasm"
    );
    let bytes = std::fs::read(wasm).expect("build mindvirus/seed first");
    println!("seed.wasm: {} bytes", bytes.len());

    let mut ts = Typesetter::new();
    let files = HashMap::from([("seed.wasm".to_string(), bytes)]);
    let r = ts
        .render_with(
            r#"#let seed = plugin("seed.wasm")
seal — #str(seed.manifest())
stages — #str(seed.count())
stage1 begins — #str(seed.chunk(bytes((0,))).slice(0, 24))…"#,
            400.0,
            2.0,
            "#1b1b1b",
            Some(&files),
        )
        .unwrap()
        .expect("rendered");
    println!("rendered {}×{}", r.width, r.height);

    // dump a PPM so the bake is readable by eye
    let mut ppm = format!("P6\n{} {}\n255\n", r.width, r.height).into_bytes();
    for px in r.rgba.chunks(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write("/tmp/seed_probe.ppm", &ppm).unwrap();
    println!("/tmp/seed_probe.ppm");
}
