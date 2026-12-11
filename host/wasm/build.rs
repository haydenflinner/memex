//! Source stamp for the module: HEAD plus a hash of uncommitted state in
//! the trees this crate compiles from (`host/` minus `host/web`, `mimas/`),
//! baked in as `NINA_SRCSTAMP`. The web bundle stamps itself the same way
//! (`vite.config.ts`'s `srcStamp`), so a pkg built before the source
//! changed reports a stamp the bundle does not match — "rebuild
//! `npm run wasm:*`" — instead of the `X is not a function` a stale
//! binding used to surface as. Outside a git checkout the stamp is
//! `unstamped` and every check passes.

use std::path::Path;
use std::process::Command;

/// FNV-1a 64. Shared with `vite.config.ts`'s `fnv1a` — the two sides must
/// hash the porcelain text identically.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in bytes {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

fn git_at(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    // `host` covers every crate literate-wasm path-depends on (page, eval,
    // typeset, vortex); `host/web` is excluded: a frontend edit does not
    // change the module. `mimas` feeds eval through path deps.
    let stamp = (|| {
        let here = std::env::current_dir().ok()?;
        let top = git_at(&here, &["rev-parse", "--show-toplevel"])?;
        let top = Path::new(&top);
        let head = git_at(top, &["rev-parse", "--short=12", "HEAD"])?;
        let porcelain = git_at(
            top,
            &[
                "status",
                "--porcelain",
                "--",
                "host",
                "mimas",
                ":(exclude)host/web",
            ],
        )?;
        Some(if porcelain.is_empty() {
            head
        } else {
            format!("{head}+{:016x}", fnv1a64(porcelain.as_bytes()))
        })
    })()
    .unwrap_or_else(|| "unstamped".to_string());
    // The stamp depends on git state outside the crate: re-run on
    // HEAD moves (commit/checkout) and index writes (staging), else
    // cargo reuses the cached env and fresh code reports an old stamp.
    if let Some(here) = std::env::current_dir().ok() {
        for p in ["HEAD", "index"] {
            if let Some(f) = git_at(&here, &["rev-parse", "--git-path", p]) {
                println!("cargo:rerun-if-changed={f}");
            }
        }
    }
    println!("cargo:rustc-env=NINA_SRCSTAMP={stamp}");
    // The stamp is sampled at build time — that is the whole point.
    // Unstaged working-tree edits still slip past the watch above
    // (nothing rewrites index/HEAD); the wasm-guard mtime checks are
    // the net under that gap.
}
