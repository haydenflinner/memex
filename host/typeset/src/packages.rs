//! Runtime Typst `@namespace/name:version` package store.
//!
//! Packages (including LGPL packages such as `@preview/cetz:0.5.3`) are
//! NEVER compiled or embedded into the Rust or WASM binary. Instead, hosts
//! inject package files at runtime from separate, user-replaceable assets
//! (web fetch + IndexedDB CAS or native directory/CAS lookup).

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use typst::foundations::Bytes;
use typst::syntax::package::PackageSpec;

/// Normalize a package-relative path (`src/lib.typ`, `typst.toml`, etc.):
/// forward slashes, no leading `/` or `./`.
pub(crate) fn norm_rel(path: &str) -> String {
    let mut s = path.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    s.trim_start_matches('/').to_string()
}

/// Canonical package spec string: `@namespace/name:version`.
pub(crate) fn spec_key(spec: &PackageSpec) -> String {
    format!("@{}/{}:{}", spec.namespace, spec.name, spec.version)
}

/// Normalize a caller-provided spec string (`@preview/cetz:0.5.3` or
/// `preview/cetz:0.5.3` → `@preview/cetz:0.5.3`).
pub(crate) fn norm_spec(spec: &str) -> String {
    let t = spec.trim();
    if t.starts_with('@') {
        t.to_string()
    } else {
        format!("@{t}")
    }
}

/// In-memory map of loaded Typst packages: `spec -> (rel_path -> Bytes)`.
/// `Bytes` is reference-counted (`Arc`), so clones are O(1).
#[derive(Clone, Default)]
pub struct PackageStore {
    packages: HashMap<String, HashMap<String, Bytes>>,
}

impl PackageStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    pub fn has_package(&self, spec: &str) -> bool {
        self.packages.contains_key(&norm_spec(spec))
    }

    pub fn insert_file(&mut self, spec: &str, rel_path: &str, data: impl Into<Bytes>) {
        let key = norm_spec(spec);
        let rel = norm_rel(rel_path);
        self.packages
            .entry(key)
            .or_default()
            .insert(rel, data.into());
    }

    pub fn insert_files(&mut self, spec: &str, files: HashMap<String, Vec<u8>>) -> usize {
        let key = norm_spec(spec);
        let entry = self.packages.entry(key).or_default();
        let n = files.len();
        for (rel, bytes) in files {
            entry.insert(norm_rel(&rel), Bytes::new(bytes));
        }
        n
    }

    pub fn get(&self, spec: &str, rel_path: &str) -> Option<Bytes> {
        let pkg = self.packages.get(&norm_spec(spec))?;
        pkg.get(&norm_rel(rel_path)).cloned()
    }

    pub fn merge_from(&mut self, other: &PackageStore) {
        for (spec, files) in &other.packages {
            let dst = self.packages.entry(spec.clone()).or_default();
            for (rel, bytes) in files {
                dst.insert(rel.clone(), bytes.clone());
            }
        }
    }

    /// Load every `<root>/<namespace>/<name>/<version>/...` package tree from
    /// disk into this store. Returns the number of files loaded.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_dir(&mut self, root: &Path) -> Result<usize, String> {
        let mut count = 0usize;
        let ns_entries = std::fs::read_dir(root)
            .map_err(|e| format!("read package root {}: {e}", root.display()))?;
        for ns_entry in ns_entries.flatten() {
            let ns_path = ns_entry.path();
            if !ns_path.is_dir() {
                continue;
            }
            let Some(ns) = ns_entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(name_entries) = std::fs::read_dir(&ns_path) else {
                continue;
            };
            for name_entry in name_entries.flatten() {
                let name_path = name_entry.path();
                if !name_path.is_dir() {
                    continue;
                }
                let Some(name) = name_entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let Ok(ver_entries) = std::fs::read_dir(&name_path) else {
                    continue;
                };
                for ver_entry in ver_entries.flatten() {
                    let ver_path = ver_entry.path();
                    if !ver_path.is_dir() {
                        continue;
                    }
                    let Some(ver) = ver_entry.file_name().to_str().map(str::to_string) else {
                        continue;
                    };
                    if !ver_path.join("typst.toml").is_file() {
                        continue;
                    }
                    let spec = format!("@{ns}/{name}:{ver}");
                    count += load_pkg_tree(self, &spec, &ver_path, &ver_path)?;
                }
            }
        }
        Ok(count)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_pkg_tree(
    store: &mut PackageStore,
    spec: &str,
    pkg_root: &Path,
    dir: &Path,
) -> Result<usize, String> {
    let mut count = 0usize;
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("read package dir {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            count += load_pkg_tree(store, spec, pkg_root, &path)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(pkg_root)
                .map_err(|e| format!("strip prefix {}: {e}", path.display()))?
                .to_string_lossy()
                .to_string();
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("read package file {}: {e}", path.display()))?;
            store.insert_file(spec, &rel, Bytes::new(bytes));
            count += 1;
        }
    }
    Ok(count)
}

thread_local! {
    /// Host-injected Typst packages (mirroring `fonts::INJECTED`). The
    /// generation counter increments on every insertion so live `Typesetter`
    /// instances sync their snapshot and drop stale parsed sources.
    static INJECTED: RefCell<(u64, PackageStore)> = RefCell::new((0, PackageStore::new()));
}

/// Register one runtime package file (`@preview/pinit:0.2.2`, `lib.typ`, bytes).
pub fn inject_package_file(spec: &str, rel_path: &str, data: Vec<u8>) {
    INJECTED.with(|cell| {
        let mut guard = cell.borrow_mut();
        guard.1.insert_file(spec, rel_path, Bytes::new(data));
        guard.0 += 1;
    });
}

/// Register all files of a runtime package (`@preview/cetz:0.5.3`, `{rel_path: bytes}`).
/// Returns the number of files inserted.
pub fn inject_package_files(spec: &str, files: HashMap<String, Vec<u8>>) -> usize {
    if files.is_empty() {
        return 0;
    }
    INJECTED.with(|cell| {
        let mut guard = cell.borrow_mut();
        let n = guard.1.insert_files(spec, files);
        guard.0 += 1;
        n
    })
}

/// Whether the thread-local injected package store already holds `spec`.
pub fn has_injected_package(spec: &str) -> bool {
    INJECTED.with(|cell| cell.borrow().1.has_package(spec))
}

pub(crate) fn generation() -> u64 {
    INJECTED.with(|cell| cell.borrow().0)
}

pub(crate) fn snapshot() -> (PackageStore, u64) {
    INJECTED.with(|cell| {
        let guard = cell.borrow();
        (guard.1.clone(), guard.0)
    })
}
