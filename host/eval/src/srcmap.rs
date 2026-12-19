//! Turns a native's build-time `file!()`/`CARGO_MANIFEST_DIR`/`line!()` (see
//! `lina::api::NativeSrc`) into a GitHub blob URL at the exact commit the interpreter was
//! built from. `build.rs` bakes `SRCMAP_WS_ROOTS` (workspaces `file!()` may be relative to)
//! and `SRCMAP_REPOS` (`root|url|sha` per repo); when neither git nor a known root covers a
//! file, `locate` returns `None` and the symbol menu keeps its plain "no source here" text.

use std::path::{Component, Path, PathBuf};

/// A resolved source link: `url` anchors the line on GitHub, `file`/`line` name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrcLink {
    pub url: String,
    /// Repo-relative path, for display (`host/eval/src/game.rs`).
    pub file: String,
    pub line: u32,
}

struct Repo {
    root: &'static str,
    url: &'static str,
    sha: &'static str,
}

fn repos() -> impl Iterator<Item = Repo> {
    env!("SRCMAP_REPOS").split(';').filter_map(|entry| {
        let mut parts = entry.splitn(3, '|');
        Some(Repo {
            root: parts.next()?,
            url: parts.next()?,
            sha: parts.next()?,
        })
    })
}

/// `Path::join` doesn't normalize `..` (a path-dep's `file!()` can be `../mimas/...` relative
/// to the top workspace). Fold the components ourselves.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve a `NativeSrc` `(file, manifest, line)` to a GitHub blob URL at the baked commit.
pub fn locate(file: &str, manifest: &str, line: u32) -> Option<SrcLink> {
    let abs = if Path::new(file).is_absolute() {
        normalize(Path::new(file))
    } else {
        // `file` is relative to the workspace root the defining crate compiled under, the
        // baked root that `manifest` lives inside.
        let ws = env!("SRCMAP_WS_ROOTS")
            .split(';')
            .filter(|r| Path::new(manifest).starts_with(r))
            .max_by_key(|r| r.len())?;
        normalize(&Path::new(ws).join(file))
    };
    // Roots arrive longest-first from build.rs, so a nested repo matches before the outer one.
    let repo = repos().find(|r| abs.starts_with(r.root))?;
    let rel = abs.strip_prefix(repo.root).ok()?.to_str()?.replace('\\', "/");
    Some(SrcLink {
        url: format!("{}/blob/{}/{}#L{}", repo.url, repo.sha, rel, line),
        file: rel,
        line,
    })
}
