//! Bakes the source-map metadata `srcmap` needs to turn a native's `file!()`/`line!()` into a
//! GitHub blob URL at the *exact commit the interpreter was built from*:
//!
//! - `SRCMAP_WS_ROOTS`. `;`-separated absolute workspace roots a `file!()` path may be
//!   relative to (this workspace, plus the roots of any nested repos like `mimas/` that are
//!   pulled in as path dependencies).
//! - `SRCMAP_REPOS`. `;`-separated `root|url|sha` entries: every git repo found under the
//!   monorepo root, longest root first so nested repos match before the outer one.
//!
//! When a repo can't be interrogated (tarball build, no `git`), its entry is simply absent and
//! those natives degrade to the old "no source here" menu text. A release build bakes neither
//! (both are absolute paths on the build machine), with the same fallback.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `git@github.com:x/y.git` / `https://github.com/x/y.git` -> `https://github.com/x/y`.
fn github_url(remote: &str) -> Option<String> {
    let url = remote.trim_end_matches('/').trim_end_matches(".git");
    let path = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    Some(format!("https://github.com/{}", path.trim_matches('/')))
}

/// The remote our links should point at: the upstream of the checked-out branch first (that's
/// where its commits actually live), then `fork`, then `origin`.
fn remote_url(root: &Path) -> Option<String> {
    let tracked = git(root, &["branch", "--show-current"])
        .and_then(|b| git(root, &["config", "--get", &format!("branch.{b}.remote")]));
    let mut remotes: Vec<String> = tracked.into_iter().collect();
    remotes.extend(["fork".to_string(), "origin".to_string()]);
    remotes
        .iter()
        .find_map(|r| {
            git(root, &["config", "--get", &format!("remote.{r}.url")]).and_then(|u| github_url(&u))
        })
        .or_else(|| submodule_url(root))
}

/// A submodule with no GitHub remote of its own (a lane cloned from a local
/// mirror has none) still names its upstream in the superproject's
/// `.gitmodules`.
fn submodule_url(root: &Path) -> Option<String> {
    let sup = PathBuf::from(git(
        root,
        &["rev-parse", "--show-superproject-working-tree"],
    )?);
    let rel = root.strip_prefix(&sup).ok()?.to_str()?;
    let paths = git(
        &sup,
        &[
            "config",
            "-f",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.path$",
        ],
    )?;
    let key = paths.lines().find_map(|l| {
        let (key, path) = l.split_once(' ')?;
        (path == rel).then(|| key.trim_end_matches(".path").to_string())
    })?;
    git(
        &sup,
        &[
            "config",
            "-f",
            ".gitmodules",
            "--get",
            &format!("{key}.url"),
        ],
    )
    .and_then(|u| github_url(&u))
}

/// Watch HEAD + the checked-out ref so a new commit re-bakes `sha`.
fn watch_repo(root: &Path) {
    let Some(gitdir) = git(root, &["rev-parse", "--git-dir"]) else {
        return;
    };
    let gitdir = root.join(gitdir); // no-op when gitdir is absolute
    println!("cargo:rerun-if-changed={}", gitdir.join("HEAD").display());
    // Detached submodules need only HEAD. Cargo treats a missing packed-refs
    // file as a change on every invocation and relinks every example.
    let Some(branch) = git(root, &["branch", "--show-current"]) else {
        return;
    };
    let Some(common) = git(root, &["rev-parse", "--git-common-dir"]) else {
        return;
    };
    let common = root.join(common);
    let heads = common.join("refs/heads");
    let loose = heads.join(branch);
    if loose.is_file() {
        println!("cargo:rerun-if-changed={}", loose.display());
    } else {
        // Updating a packed branch can create a new loose ref.
        for path in [common.join("packed-refs"), heads] {
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=PROFILE");
    // A release build ships: its roots would be this machine's absolute paths
    // (`/Users/…`) baked into the binary everyone downloads. Bake nothing,
    // `srcmap::locate` then returns `None` and the symbol menu shows its
    // plain "no source here" text.
    if env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:rustc-env=SRCMAP_WS_ROOTS=");
        println!("cargo:rustc-env=SRCMAP_REPOS=");
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    // The host workspace root -- `file!()` paths of crates in this workspace are relative
    // here. `eval/` sits one level down from it.
    let ws_root = manifest.parent().unwrap().to_path_buf();
    // The monorepo root and every nested repo it holds (mimas, loro, ...).
    let mono = ws_root.parent().unwrap_or(&ws_root).to_path_buf();

    let mut ws_roots = vec![ws_root.clone()];
    let mut repos: Vec<(PathBuf, String, String)> = Vec::new();
    let mut candidates = vec![mono.clone()];
    if let Ok(entries) = std::fs::read_dir(&mono) {
        candidates.extend(
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && *p != mono),
        );
    }
    for dir in candidates {
        let is_repo = dir.join(".git").exists();
        let Some(root) = git(&dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from) else {
            continue;
        };
        if !is_repo || repos.iter().any(|(r, ..)| *r == root) {
            continue;
        }
        if let (Some(url), Some(sha)) = (remote_url(&root), git(&root, &["rev-parse", "HEAD"])) {
            repos.push((root, url, sha));
        }
    }
    // Nested repos can appear as path-dependency workspaces whose `file!()`s are relative to
    // their own root.
    for (root, ..) in &repos {
        if !ws_roots.contains(root) {
            ws_roots.push(root.clone());
        }
    }
    // Longest root first, so a nested repo strips before the outer one.
    repos.sort_by_key(|(r, ..)| std::cmp::Reverse(r.components().count()));

    for (root, ..) in &repos {
        watch_repo(root);
    }
    println!("cargo:rerun-if-env-changed=CARGO_MANIFEST_DIR");
    println!(
        "cargo:rustc-env=SRCMAP_WS_ROOTS={}",
        ws_roots
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(";")
    );
    println!(
        "cargo:rustc-env=SRCMAP_REPOS={}",
        repos
            .iter()
            .map(|(r, u, s)| format!("{}|{u}|{s}", r.display()))
            .collect::<Vec<_>>()
            .join(";")
    );
}
