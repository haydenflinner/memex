//! `cache::`, content-addressed memoization for pure computation artifacts.
// r[impl page.cache]
//!
//! A page computes a key from every semantic input of an expensive pure
//! computation (`cache::key(recipe, input_json)`), asks for the artifact
//! (`cache::get`), and stores the JSON it computed on a miss
//! (`cache::put`). The key is a BLAKE3 hash of the recipe and inputs, so
//! a hit cannot be stale: any input that changes the result changes the
//! key. The artifact itself is data, not truth. A host may drop it at
//! any time; the program recomputes it and gets the same value.
//!
//! The in-memory map here is the synchronous surface Nina needs. The
//! host warms it from the shared persistent store before a pass and
//! drains writes after it (`seed`/`take_writes`). wasm is single-threaded
//! and native runtimes keep one VM to a thread, so the store is
//! thread-local like the jit module store.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use lina::native;
use lina::vm::{api::Api, Ctx, conversion::Raisable};

/// One artifact may occupy at most this many bytes of JSON. A mesh or a
/// raster sits far below it; larger pure data belongs in a page blob.
pub const MAX_ARTIFACT_BYTES: usize = 8 << 20;
/// The key digest's hex length (`cache::key` is BLAKE3).
const KEY_HEX: usize = 64;

thread_local! {
    static STORE: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static WRITES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    static READS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static HITS: Cell<u64> = const { Cell::new(0) };
    static MISSES: Cell<u64> = const { Cell::new(0) };
    static PUTS: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

fn key_ok(key: &str) -> bool {
    key.len() == KEY_HEX && key.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// `cache::key(recipe, input_json)`. BLAKE3 hex of the cache recipe and
/// canonical input JSON. `recipe` names the exact computation and its
/// format version; `input_json` carries every semantic input, including
/// any pseudorandom seed. Neither is optional: an input left out is the
/// one correctness bug a content key cannot catch.
#[native]
#[effects()]
#[must_use]
// r[impl page.cache.key]
fn key<'gc>(_ctx: Ctx<'gc>, recipe: &str, input_json: &str) -> String {
    let mut h = blake3::Hasher::new();
    h.update(b"nina-cache-v1\0");
    h.update(recipe.as_bytes());
    h.update(b"\0");
    h.update(input_json.as_bytes());
    h.finalize().to_hex().to_string()
}

/// `cache::get(key)`. The stored artifact JSON for `key`, or `null`.
#[native]
#[effects()]
#[must_use]
// r[impl page.cache.absent]
fn get<'gc>(_ctx: Ctx<'gc>, key: &str) -> Option<String> {
    let hit = STORE.with(|s| s.borrow().get(key).cloned());
    if hit.is_some() {
        HITS.with(|n| n.set(n.get() + 1));
        READS.with(|r| r.borrow_mut().push(key.to_string()));
    } else {
        MISSES.with(|n| n.set(n.get() + 1));
    }
    hit
}

/// `cache::put(key, json)`. Store `json` under `key` in this runtime and
/// report it to the host for the shared persistent layer. Raises when
/// the key is not a `cache::key` digest or the artifact passes the size
/// cap. Returns `true` so a `cache::put(...) && compute` idiom cannot
/// discard the computed value.
#[native]
#[effects()]
fn put<'gc>(_ctx: Ctx<'gc>, key: &str, json: &str) -> Raisable<bool> {
    if !key_ok(key) {
        return Raisable::Raised(format!("cache::put: key must be the 64 lowercase hex digits of cache::key, got {key:?}"));
    }
    if json.len() > MAX_ARTIFACT_BYTES {
        return Raisable::Raised(format!("cache::put: artifact is {} bytes, over the {} byte cap", json.len(), MAX_ARTIFACT_BYTES));
    }
    STORE.with(|s| s.borrow_mut().insert(key.to_string(), json.to_string()));
    WRITES.with(|w| w.borrow_mut().push((key.to_string(), json.to_string())));
    PUTS.with(|n| n.set(n.get() + 1));
    BYTES.with(|n| n.set(n.get() + json.len() as u64));
    Raisable::Ok(true)
}

/// `cache::stats()`: `[hits, misses, puts, bytes]` since this runtime
/// started. Measurement, not semantics: two runs differ when a host
/// prewarms one and not the other.
#[native]
#[effects(time)]
#[must_use]
fn stats<'gc>(_ctx: Ctx<'gc>) -> Vec<f64> {
    vec![
        HITS.with(Cell::get) as f64,
        MISSES.with(Cell::get) as f64,
        PUTS.with(Cell::get) as f64,
        BYTES.with(Cell::get) as f64,
    ]
}

/// Warm the runtime store. `entries` is JSON `[ [key, artifactJson], … ]`;
/// bad keys and oversized artifacts are ignored, never fatal: a cache is
/// allowed to be wrong for a run only by being absent.
pub fn seed_json(entries: &str) {
    let Ok(v) = serde_json::from_str::<Vec<(String, String)>>(entries) else { return };
    STORE.with(|s| {
        let mut s = s.borrow_mut();
        for (k, json) in v {
            if key_ok(&k) && json.len() <= MAX_ARTIFACT_BYTES {
                s.insert(k, json);
            }
        }
    });
}

/// Clear the whole runtime cache. Verification workers use this before a
/// recomputation pass; ordinary pages never do, because a dropped cache is
/// only work repeated.
pub fn reset() {
    STORE.with(|s| s.borrow_mut().clear());
    WRITES.with(|w| w.borrow_mut().clear());
    READS.with(|r| r.borrow_mut().clear());
    HITS.with(|n| n.set(0));
    MISSES.with(|n| n.set(0));
    PUTS.with(|n| n.set(0));
    BYTES.with(|n| n.set(0));
}

/// Writes since the last drain, as JSON `[ [key, artifactJson], … ]`.
pub fn take_writes_json() -> String {
    let writes = WRITES.with(|w| std::mem::take(&mut *w.borrow_mut()));
    serde_json::to_string(&writes).unwrap_or_else(|_| "[]".to_string())
}

/// Hit keys since the last drain. The persistent layer uses them as
/// use stamps for cache eviction; they carry no artifact bytes.
pub fn take_reads_json() -> String {
    let reads = READS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    serde_json::to_string(&reads).unwrap_or_else(|_| "[]".to_string())
}

/// Install `cache`. Part of every runtime's library.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("cache");
    m.add(key);
    m.add(get);
    m.add(put);
    m.add(stats);
}

#[cfg(test)]
mod tests {
    #[test]
    fn key_shape() {
        assert_eq!(super::key_ok(&"0".repeat(64)), true);
        assert_eq!(super::key_ok(&"A".repeat(64)), false);
    }
}
