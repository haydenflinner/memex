//! Builds the `lina-natrt` companion runtime in the lina workspace and
//! exports its archive path for the link step in `main.rs`.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // The nested `cargo build -p lina-natrt` recompiles only when *cargo*
    // sees the change — but its inputs live outside this package, so without
    // these directives cargo caches this build script forever and
    // `liblina_natrt.a` goes stale while `bc.rs`/`natrt` move on (an actual
    // debugging trap hit repeatedly: the archive lagged the VM source and
    // the generated `.o` disagreed with the runtime's compiled layouts).
    // Watching the whole crates/ tree is a little broad, but the nested
    // build itself is incremental and no-ops in ~100ms.
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lina/crates");
    println!("cargo:rerun-if-changed={}", crates.display());
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lina/Cargo.toml");
    let manifest = manifest.canonicalize().expect("lina workspace");
    let release = std::env::var("PROFILE").unwrap() == "release";
    let target = manifest.parent().unwrap().join("target");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap());
    cmd.arg("build")
        // The nested build must not rewrite lina/Cargo.lock (cluster.locked-cargo).
        .arg("--locked")
        .arg("-p")
        .arg("lina-natrt")
        .arg("--manifest-path")
        .arg(&manifest)
        // lina is a foreign workspace inside this repository, but cargo
        // still discovers the repo-root config from the build script's cwd.
        // Pin the nested output explicitly or the archive moves to
        // host/target while the link step below looks in lina/target.
        .arg("--target-dir")
        .arg(&target)
        .arg("--features")
        .arg("dataframe")
        .arg("--quiet");
    if release {
        cmd.arg("--release");
    }
    let st = cmd.status().expect("spawn cargo build -p lina-natrt");
    assert!(st.success(), "cargo build -p lina-natrt failed");
    let dir = target.join(if release { "release" } else { "debug" });
    let a: PathBuf = dir.join("liblina_natrt.a");
    assert!(a.exists(), "expected {}", a.display());
    // The archive path is inside the nested workspace's target dir, outside
    // this package. Watch it directly as well as the source tree so a runtime
    // rebuild refreshes the fingerprint embedded below even when the source
    // tree's mtime did not teach cargo about the change.
    println!("cargo:rerun-if-changed={}", a.display());

    // Hash the exact archive once here, not in every artifact open. Debug
    // polars-enabled archives are multi-GB; rereading them in `--aot-run`
    // would dominate measured load time and can exhaust memory. Streaming
    // keeps this build-time pass small, and blake3's kernels keep it short.
    let mut file = std::fs::File::open(&a).expect("open lina-natrt archive");
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buf).expect("read lina-natrt archive");
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    println!("cargo:rustc-env=NATRT_A={}", a.display());
    println!("cargo:rustc-env=NATRT_B3={}", hasher.finalize().to_hex());
}
