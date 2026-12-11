//! Fast deterministic repository walker, language classifier, and subsystem mapper.

use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone)]
pub struct WalkedFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub lang: String,
    pub subsystem: String,
    pub mtime: i64,
    pub size: u64,
}

/// Directory names skipped anywhere in the tree.
const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".svelte-kit",
    ".devnet",
    ".cache",
    ".next",
    "dist",
    "build",
    "pkg",
    "pkg-lite",
    "__pycache__",
    ".venv",
    ".direnv",
    ".turbo",
    "storybook-static",
];

/// Top-level or path-prefix directories that hold third-party vendored trees
/// (outside `dsa` + `mimas/`).
const SKIP_PREFIXES: &[&str] = &[
    "LittleJS",
    "vortex",
    "loro",
    "darkly",
    "gpui-kit",
    "node-diff3",
    "deps",
    "host/vendor",
    "host/web/vendor",
    "host/web/static",
    "host/web/public",
    "host/web/iowaplume",
    "host/android/app/build",
    "host/glasses-android/build",
    "lina/target",
    "lina/vendor",
];

/// Maximum single file size to read & index (2 MiB — skips huge binary/minified blobs).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub fn classify_lang(rel_path: &str) -> Option<&'static str> {
    let lower = rel_path.to_ascii_lowercase();
    if lower.ends_with(".min.js") || lower.ends_with(".min.css") || lower.ends_with(".bundle.js") {
        return None;
    }
    if lower.ends_with(".rs") {
        Some("rust")
    } else if lower.ends_with(".lina") || lower.ends_with(".mimas") || lower.ends_with(".mim") {
        Some("lina")
    } else if lower.ends_with(".memex") || lower.ends_with(".memex") {
        Some("memex")
    } else if lower.ends_with(".svelte") {
        Some("svelte")
    } else if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        Some("ts")
    } else if lower.ends_with(".tsx") {
        Some("tsx")
    } else if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
        Some("js")
    } else if lower.ends_with(".typ") {
        Some("typst")
    } else if lower.ends_with(".md") {
        Some("markdown")
    } else if lower.ends_with(".py") {
        Some("python")
    } else if lower.ends_with(".sh") || lower.ends_with(".bash") {
        Some("shell")
    } else if lower.ends_with(".toml") {
        Some("toml")
    } else if lower.ends_with(".css") {
        Some("css")
    } else {
        None
    }
}

pub fn is_corpus_path(rel_path: &str) -> bool {
    rel_path.starts_with("host/web/lessons/py1000/")
        || rel_path == "host/web/src/py1000-generated.gen.ts"
        || rel_path == "host/web/memex/py1000-generated.lina"
}

pub fn classify_subsystem(rel_path: &str) -> String {
    if is_corpus_path(rel_path) {
        return "web/py1000".to_string();
    }
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() <= 1 {
        return "root".to_string();
    }
    match parts[0] {
        "host" => {
            if parts.len() >= 3 && parts[1] == "web" {
                match parts[2] {
                    "src" | "nina" | "lessons" | "e2e" | "test" | "scripts" | "components" => {
                        format!("web/{}", parts[2])
                    }
                    _ => "web/other".to_string(),
                }
            } else if parts.len() >= 2 {
                format!("host/{}", parts[1])
            } else {
                "host".to_string()
            }
        }
        "mimas" => {
            if parts.len() >= 3 && parts[1] == "crates" {
                format!("mimas/{}", parts[2])
            } else if parts.len() >= 2 && !parts[1].contains('.') {
                format!("mimas/{}", parts[1])
            } else {
                "mimas".to_string()
            }
        }
        "docs" => {
            if parts.len() >= 2 && parts[1] == "features" {
                "docs/features".to_string()
            } else if parts.len() >= 2 && parts[1] == "devlog" {
                "docs/devlog".to_string()
            } else {
                "docs".to_string()
            }
        }
        "spec" => "spec".to_string(),
        "tools" => "tools".to_string(),
        other => other.to_string(),
    }
}

pub fn is_test_path(rel_path: &str) -> bool {
    let p = rel_path.to_ascii_lowercase();
    p.contains("/tests/")
        || p.contains("/test/")
        || p.contains("/e2e/")
        || p.ends_with("_test.rs")
        || p.ends_with(".test.ts")
        || p.ends_with(".test.js")
        || p.ends_with(".test.mjs")
        || p.ends_with(".spec.ts")
        || p.ends_with("_try.js")
}

pub fn walk_repo(repo_root: &Path) -> std::io::Result<Vec<WalkedFile>> {
    let mut out = Vec::with_capacity(4096);
    let skip_dirs: HashSet<&str> = SKIP_DIRS.iter().copied().collect();
    walk_dir(repo_root, repo_root, &skip_dirs, &mut out)?;
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    skip_dirs: &HashSet<&str>,
    out: &mut Vec<WalkedFile>,
) -> std::io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_symlink() {
            continue;
        }
        let rel = match path.strip_prefix(root) {
            Ok(r) => normalize_rel(r),
            Err(_) => continue,
        };
        if ft.is_dir() {
            if skip_dirs.contains(name.as_ref()) {
                continue;
            }
            if SKIP_PREFIXES.iter().any(|p| rel == *p || rel.starts_with(&format!("{p}/"))) {
                continue;
            }
            walk_dir(root, &path, skip_dirs, out)?;
        } else if ft.is_file() {
            let Some(lang) = classify_lang(&rel) else {
                continue;
            };
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            let size = meta.len();
            if size > MAX_FILE_BYTES {
                continue;
            }
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let subsystem = classify_subsystem(&rel);
            out.push(WalkedFile {
                rel_path: rel,
                abs_path: path,
                lang: lang.to_string(),
                subsystem,
                mtime,
                size,
            });
        }
    }
    Ok(())
}

pub fn normalize_rel(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}
