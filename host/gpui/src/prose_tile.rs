//! Async Typst prose tile cache keyed by `blake3(markup, width_px, dpr)`.
//!
//! `literate-typeset` is synchronous CPU-only (~100 ms warm), so the UI
//! thread never compiles Typst. It queries this cache and displays either a
//! cached tile or a lightweight placeholder while `doc_worker` bakes.

use std::collections::{HashMap, VecDeque};

/// Stable content-addressed key for a rasterized prose tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub hash: [u8; 32],
    pub width_px: u32,
    pub dpr_milli: u32,
}

impl TileKey {
    pub fn compute(markup: &str, width_px: u32, dpr: f32) -> Self {
        let dpr_milli = (dpr.max(0.5) * 1000.0).round() as u32;
        let mut hasher = blake3::Hasher::new();
        hasher.update(markup.as_bytes());
        hasher.update(&width_px.to_le_bytes());
        hasher.update(&dpr_milli.to_le_bytes());
        Self {
            hash: *hasher.finalize().as_bytes(),
            width_px,
            dpr_milli,
        }
    }
}

/// Baked tile metadata ready for GPU atlas upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakedTile {
    pub key: TileKey,
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
}

/// Bounded LRU tile cache with in-flight request coalescing.
pub struct ProseTileCache {
    cap: usize,
    entries: HashMap<TileKey, BakedTile>,
    order: VecDeque<TileKey>,
    pending: HashMap<TileKey, bool>,
}

impl ProseTileCache {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            entries: HashMap::new(),
            order: VecDeque::new(),
            pending: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, key: &TileKey) -> Option<&BakedTile> {
        if self.entries.contains_key(key) {
            self.touch(*key);
            self.entries.get(key)
        } else {
            None
        }
    }

    /// Returns `true` if the caller should enqueue a new background bake.
    pub fn request_bake(&mut self, key: TileKey) -> bool {
        if self.entries.contains_key(&key) || self.pending.contains_key(&key) {
            return false;
        }
        self.pending.insert(key, true);
        true
    }

    pub fn insert(&mut self, tile: BakedTile) {
        let key = tile.key;
        self.pending.remove(&key);
        if self.entries.contains_key(&key) {
            self.entries.insert(key, tile);
            self.touch(key);
            return;
        }
        while self.entries.len() >= self.cap {
            if let Some(old) = self.order.pop_front() {
                self.entries.remove(&old);
            }
        }
        self.order.push_back(key);
        self.entries.insert(key, tile);
    }

    fn touch(&mut self, key: TileKey) {
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_depends_on_markup_width_and_dpr() {
        let a = TileKey::compute("= Hello", 800, 2.0);
        let b = TileKey::compute("= Hello", 800, 2.0);
        let c = TileKey::compute("= Hello", 640, 2.0);
        let d = TileKey::compute("= Hello", 800, 1.0);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
    }

    #[test]
    fn lru_eviction_and_coalescing() {
        let mut cache = ProseTileCache::new(2);
        let k1 = TileKey::compute("a", 100, 1.0);
        let k2 = TileKey::compute("b", 100, 1.0);
        let k3 = TileKey::compute("c", 100, 1.0);

        assert!(cache.request_bake(k1));
        assert!(!cache.request_bake(k1));

        cache.insert(BakedTile {
            key: k1,
            width: 100,
            height: 20,
            byte_len: 8000,
        });
        cache.insert(BakedTile {
            key: k2,
            width: 100,
            height: 20,
            byte_len: 8000,
        });
        assert!(cache.get(&k1).is_some());
        cache.insert(BakedTile {
            key: k3,
            width: 100,
            height: 20,
            byte_len: 8000,
        });
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&k2).is_none());
        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k3).is_some());
    }
}
