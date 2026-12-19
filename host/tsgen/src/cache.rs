//! Per-function emitted TypeScript chunk cache keyed on
//! `solve::query::CodegenKey::hex()` (`Tier::Tsgen`).
//!
//! Preserves deterministic whole-module output: callers iterate items in
//! source declaration order and only skip re-emitting unchanged function
//! bodies, replaying their recorded `used_imports` buckets so module headers
//! stay exact.
//!
//! Zero new crate dependencies: callers backed by `QueryDb` pass its
//! `CodegenKey::hex()`, while syntax-directed callers can derive a
//! deterministic 128-bit FNV-1a key with [`cache_key_from_parts`].
//!
//! Set `LINA_TSGEN_CACHE=0` to disable cache reads and writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// One serialized import bucket referenced by a cached function chunk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CachedImport {
    pub spec: String,
    pub default_name: Option<String>,
    pub namespace_name: Option<String>,
    pub types: BTreeSet<String>,
    pub vals: BTreeSet<String>,
}

/// Cached emission output for one function definition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CachedFn {
    pub code: String,
    pub imports: Vec<CachedImport>,
    pub hooks: Vec<String>,
}

/// Cache statistics for one emitter or sync run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: usize,
    pub misses: usize,
    pub entries: usize,
}

/// In-memory per-function chunk cache with optional atomic disk persistence.
#[derive(Clone, Debug, Default)]
pub struct ChunkCache {
    entries: BTreeMap<String, CachedFn>,
    dirty: BTreeSet<String>,
    disk_dir: Option<PathBuf>,
    hits: usize,
    misses: usize,
}

/// Returns `false` when `LINA_TSGEN_CACHE` disables caching.
pub fn enabled() -> bool {
    !std::env::var("LINA_TSGEN_CACHE")
        .is_ok_and(|v| matches!(v.as_str(), "0" | "false" | "off" | "no"))
}

fn fnv1a_64(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Deterministic 128-bit fallback key for syntax-directed callers without a
/// `QueryDb::codegen_key(name, Tier::Tsgen)`.
pub fn cache_key_from_parts(nameless_sig: &str, body_src: &str, callee_sigs: &[&str]) -> String {
    let mut a = fnv1a_64(0xcbf2_9ce4_8422_2325, b"tsgen-fn-v1\0");
    let mut b = fnv1a_64(0x9e37_79b9_7f4a_7c15, b"tsgen-fn-v1\0");
    for part in [nameless_sig, body_src] {
        a = fnv1a_64(a, part.as_bytes());
        a = fnv1a_64(a, &[0]);
        b = fnv1a_64(b, part.as_bytes());
        b = fnv1a_64(b, &[0xff]);
    }
    for sig in callee_sigs {
        a = fnv1a_64(a, sig.as_bytes());
        a = fnv1a_64(a, &[1]);
        b = fnv1a_64(b, sig.as_bytes());
        b = fnv1a_64(b, &[2]);
    }
    format!("{a:016x}{b:016x}")
}

/// Combine a `CodegenKey::hex()` with emitter flags that change function output.
pub fn keyed_with_flags(base_key: &str, exported: bool, is_async: bool) -> String {
    format!("{base_key}:e{}:a{}", u8::from(exported), u8::from(is_async))
}

/// Combine a `CodegenKey::hex()` with emitter flags including live-hook wrapping.
pub fn keyed_with_flags_live(
    base_key: &str,
    exported: bool,
    is_async: bool,
    live_hooks: bool,
) -> String {
    format!(
        "{base_key}:e{}:a{}:h{}",
        u8::from(exported),
        u8::from(is_async),
        u8::from(live_hooks)
    )
}

impl ChunkCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_disk_dir(dir: PathBuf) -> Self {
        Self {
            disk_dir: Some(dir),
            ..Self::default()
        }
    }

    // r[impl capillary.codegen-key.tsgen]
    pub fn get(&mut self, key: &str) -> Option<&CachedFn> {
        if !enabled() {
            return None;
        }
        if self.entries.contains_key(key) {
            self.hits += 1;
            return self.entries.get(key);
        }
        if let Some(dir) = self.disk_dir.as_deref()
            && is_safe_file_key(key)
        {
            let path = dir.join(disk_file_name(key));
            if let Ok(raw) = fs::read_to_string(path)
                && let Some(parsed) = decode_entry(&raw)
            {
                self.entries.insert(key.to_owned(), parsed);
                self.hits += 1;
                return self.entries.get(key);
            }
        }
        self.misses += 1;
        None
    }

    pub fn put(&mut self, key: String, value: CachedFn) {
        if !enabled() {
            return;
        }
        self.dirty.insert(key.clone());
        self.entries.insert(key, value);
    }

    /// Persist only newly added entries to `disk_dir`, if configured.
    pub fn save_dirty(&mut self) -> std::io::Result<()> {
        if !enabled() || self.dirty.is_empty() {
            return Ok(());
        }
        let Some(dir) = self.disk_dir.clone() else {
            return Ok(());
        };
        fs::create_dir_all(&dir)?;
        let keys: Vec<String> = std::mem::take(&mut self.dirty).into_iter().collect();
        for key in keys {
            if !is_safe_file_key(&key) {
                continue;
            }
            let Some(entry) = self.entries.get(&key) else {
                continue;
            };
            let fname = disk_file_name(&key);
            let path = dir.join(&fname);
            let tmp = dir.join(format!("{fname}.tmp.{}", std::process::id()));
            let body = encode_entry(entry);
            fs::write(&tmp, body)?;
            fs::rename(&tmp, &path)?;
        }
        Ok(())
    }

    pub fn get_or_emit<F: FnOnce() -> CachedFn>(&mut self, key: &str, emit: F) -> CachedFn {
        if let Some(hit) = self.get(key) {
            return hit.clone();
        }
        let fresh = emit();
        self.put(key.to_owned(), fresh.clone());
        fresh
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            hits: self.hits,
            misses: self.misses,
            entries: self.entries.len(),
        }
    }

    /// Persist cache entries into `dir` using atomic temp-and-rename writes.
    /// Format is plain line-oriented text so zero extra serde deps are needed.
    pub fn save_to_dir(&self, dir: &Path) -> std::io::Result<()> {
        if !enabled() {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        for (key, entry) in &self.entries {
            if !is_safe_file_key(key) {
                continue;
            }
            let fname = disk_file_name(key);
            let path = dir.join(&fname);
            let tmp = dir.join(format!("{fname}.tmp.{}", std::process::id()));
            let body = encode_entry(entry);
            fs::write(&tmp, body)?;
            fs::rename(&tmp, &path)?;
        }
        Ok(())
    }

    /// Load a single entry from `dir` on demand when not already in memory.
    pub fn load_key_from_dir(&mut self, dir: &Path, key: &str) -> Option<&CachedFn> {
        if !enabled() || !is_safe_file_key(key) {
            return None;
        }
        if self.entries.contains_key(key) {
            self.hits += 1;
            return self.entries.get(key);
        }
        let path = dir.join(disk_file_name(key));
        let raw = fs::read_to_string(path).ok()?;
        let parsed = decode_entry(&raw)?;
        self.entries.insert(key.to_owned(), parsed);
        self.hits += 1;
        self.entries.get(key)
    }
}

fn is_safe_file_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':')
}

fn disk_file_name(key: &str) -> String {
    format!("{}.tschunk", key.replace(':', "-"))
}

fn encode_entry(entry: &CachedFn) -> String {
    let mut out = String::from("tschunk-v2\n");
    for imp in &entry.imports {
        let def = imp.default_name.as_deref().unwrap_or("");
        let ns = imp.namespace_name.as_deref().unwrap_or("");
        let types: Vec<&str> = imp.types.iter().map(String::as_str).collect();
        let vals: Vec<&str> = imp.vals.iter().map(String::as_str).collect();
        out.push_str(&format!(
            "IMP\t{}\t{}\t{}\t{}\t{}\n",
            imp.spec,
            def,
            ns,
            types.join(","),
            vals.join(",")
        ));
    }
    for hook in &entry.hooks {
        out.push_str(&format!("HOOK\t{hook}\n"));
    }
    out.push_str("---\n");
    out.push_str(&entry.code);
    out
}

fn decode_entry(raw: &str) -> Option<CachedFn> {
    let rest = raw.strip_prefix("tschunk-v2\n")?;
    let (head, code) = rest.split_once("---\n")?;
    let mut imports = Vec::new();
    let mut hooks = Vec::new();
    for line in head.lines() {
        if let Some(hook) = line.strip_prefix("HOOK\t") {
            hooks.push(hook.to_owned());
            continue;
        }
        let body = line.strip_prefix("IMP\t")?;
        let parts: Vec<&str> = body.split('\t').collect();
        if parts.len() != 5 {
            return None;
        }
        let types = parts[3]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let vals = parts[4]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        imports.push(CachedImport {
            spec: parts[0].to_owned(),
            default_name: (!parts[1].is_empty()).then(|| parts[1].to_owned()),
            namespace_name: (!parts[2].is_empty()).then(|| parts[2].to_owned()),
            types,
            vals,
        });
    }
    Some(CachedFn {
        code: code.to_owned(),
        imports,
        hooks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify capillary.codegen-key.tsgen]
    #[test]
    fn get_or_emit_skips_second_emit_and_roundtrips_disk() {
        let mut cache = ChunkCache::new();
        let key = keyed_with_flags(
            &cache_key_from_parts("(int)->int", "x + 1", &[]),
            true,
            false,
        );
        let mut calls = 0usize;
        let first = cache.get_or_emit(&key, || {
            calls += 1;
            CachedFn {
                code: "export function inc(x: number): number { return x + 1; }".into(),
                imports: vec![CachedImport {
                    spec: "./math".into(),
                    default_name: None,
                    namespace_name: None,
                    types: BTreeSet::new(),
                    vals: BTreeSet::from(["add".to_owned()]),
                }],
                hooks: vec!["inc".to_owned()],
            }
        });
        let second = cache.get_or_emit(&key, || {
            calls += 1;
            CachedFn::default()
        });
        assert_eq!(first, second);
        if enabled() {
            assert_eq!(calls, 1);
            assert_eq!(cache.stats().hits, 1);
            assert_eq!(cache.stats().misses, 1);
        }
        let dir = std::env::temp_dir().join(format!("tsgen-cache-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        cache.save_to_dir(&dir).unwrap();
        let mut reloaded = ChunkCache::new();
        if enabled() {
            let loaded = reloaded.load_key_from_dir(&dir, &key).unwrap();
            assert_eq!(loaded, &first);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fallback_keys_separate_flags_and_callees() {
        let a = cache_key_from_parts("(int)->int", "f(x)", &["(int)->int"]);
        let b = cache_key_from_parts("(int)->int", "f(x)", &["(str)->int"]);
        assert_ne!(a, b);
        assert_ne!(
            keyed_with_flags(&a, true, false),
            keyed_with_flags(&a, false, false)
        );
        assert_ne!(
            keyed_with_flags(&a, true, false),
            keyed_with_flags(&a, true, true)
        );
    }
}
