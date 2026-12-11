// build.rs — pack ../stages/*.nu into the MIND container at
// $OUT_DIR/mind.bin. Same wire format as gen.nu's pack:
//   magic "MIND", u8 count, then per chunk u32be len + bytes.
use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let stages = ["stage1.nu", "stage2.nu", "stage3.nu"];
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../stages");
    let mut out = Vec::new();
    out.extend_from_slice(b"MIND");
    out.push(stages.len() as u8);
    for s in stages {
        let body = fs::read(dir.join(s)).expect("stage file");
        println!("cargo:rerun-if-changed={}", dir.join(s).display());
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
    }
    let dst = PathBuf::from(env::var("OUT_DIR").unwrap()).join("mind.bin");
    fs::File::create(&dst).unwrap().write_all(&out).unwrap();
    println!("cargo:warning=MIND container: {} bytes, {} stages", out.len(), stages.len());
}
