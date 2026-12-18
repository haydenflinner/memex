//! A byte-budgeted LRU cache of laid-out text that pins the visible set.
//!
//! Ported from the layout cache of Makepad `draw/src/text/layouter.rs` (MIT
//! License, Copyright (c) 2023 Makepad B.V.). `host/web/memex/slug-feather-kit.lina`
//! holds the same contracts in Lina.
//!
//! A plain LRU cache with a byte budget thrashes when one frame draws more
//! text than the budget holds: each layout evicts one that the same frame
//! needs. This cache never evicts an entry used in the current frame. It
//! goes over budget for that frame and gives the excess back at the first
//! frame boundary that no longer draws those entries.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

/// Makepad's default budget: 16 MiB of laid-out text.
pub const LAYOUT_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
/// The estimated bytes of one laid-out glyph.
pub const GLYPH_BYTES: usize = 64;
/// The estimated bytes of one laid-out row.
pub const ROW_BYTES: usize = 48;
/// The estimated bytes of an entry apart from its text, rows and glyphs.
pub const ENTRY_BYTES: usize = 256;

/// The estimated weight of a layout. It leaves out allocator overhead: the
/// budget is a soft target.
// r[impl render.layout-cache.weight]
pub fn layout_weight(text_bytes: usize, rows: usize, glyphs: usize) -> usize {
    text_bytes + ENTRY_BYTES + rows * ROW_BYTES + glyphs * GLYPH_BYTES
}

#[derive(Debug)]
struct Entry<V> {
    value: V,
    bytes: usize,
    frame: u64,
    stamp: u64,
}

/// The cache. `order` maps a use stamp to its key, oldest first.
#[derive(Debug)]
pub struct LayoutCache<K, V> {
    budget: usize,
    max_entries: usize,
    pin_visible: bool,
    bytes: usize,
    frame: u64,
    next_stamp: u64,
    entries: HashMap<K, Entry<V>>,
    order: BTreeMap<u64, K>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl<K: Clone + Eq + Hash, V> LayoutCache<K, V> {
    /// A cache of at most `budget` bytes and `max_entries` entries outside
    /// the visible set. With `pin_visible` off it is a plain LRU cache.
    pub fn new(budget: usize, max_entries: usize, pin_visible: bool) -> Self {
        Self {
            budget,
            max_entries,
            pin_visible,
            bytes: 0,
            frame: 0,
            next_stamp: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// (hits, misses, evictions).
    pub fn stats(&self) -> (u64, u64, u64) {
        (self.hits, self.misses, self.evictions)
    }

    /// The keys oldest first.
    pub fn keys_oldest_first(&self) -> Vec<K> {
        self.order.values().cloned().collect()
    }

    /// The sum of the entries' weights, counted again.
    pub fn counted_bytes(&self) -> usize {
        self.entries.values().map(|e| e.bytes).sum()
    }

    fn stamp(&mut self) -> u64 {
        self.next_stamp += 1;
        self.next_stamp
    }

    /// The layout of `key`, from the cache or from `layout`, which returns
    /// the value and its weight. A hit moves the entry to the newest end,
    /// once per frame.
    // r[impl render.layout-cache.lru]
    pub fn get_or_insert_with(&mut self, key: K, layout: impl FnOnce() -> (V, usize)) -> &V {
        if self.entries.contains_key(&key) {
            self.hits += 1;
            let frame = self.frame;
            let stamp = self.stamp();
            let entry = self.entries.get_mut(&key).expect("checked above");
            if entry.frame != frame {
                self.order.remove(&entry.stamp);
                entry.stamp = stamp;
                entry.frame = frame;
                self.order.insert(stamp, key.clone());
            }
            return &self.entries[&key].value;
        }
        self.misses += 1;
        let (value, bytes) = layout();
        self.insert(key.clone(), value, bytes);
        &self.entries[&key].value
    }

    /// Insert or replace `key` with weight `bytes`, then evict.
    // r[impl render.layout-cache.bytes]
    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        let stamp = self.stamp();
        let entry = Entry {
            value,
            bytes,
            frame: self.frame,
            stamp,
        };
        if let Some(old) = self.entries.insert(key.clone(), entry) {
            self.order.remove(&old.stamp);
            self.bytes -= old.bytes;
        }
        self.order.insert(stamp, key);
        self.bytes += bytes;
        self.evict();
    }

    /// Remove the oldest entries until the cache is inside its limits. An
    /// entry used in this frame is never removed: once the oldest entry is
    /// from this frame, so is every newer one. One entry always stays.
    // r[impl render.layout-cache.pin]
    fn evict(&mut self) {
        while self.entries.len() > 1
            && (self.entries.len() > self.max_entries || self.bytes > self.budget)
        {
            let Some((&stamp, key)) = self.order.iter().next() else {
                break;
            };
            let frame = self.entries.get(key).map_or(u64::MAX, |e| e.frame);
            if self.pin_visible && frame == self.frame {
                break;
            }
            let key = key.clone();
            self.order.remove(&stamp);
            if let Some(e) = self.entries.remove(&key) {
                self.bytes -= e.bytes;
                self.evictions += 1;
            }
        }
    }

    /// The frame boundary: evict while the finished frame is still pinned,
    /// then start the next frame, which unpins it.
    pub fn end_frame(&mut self) {
        self.evict();
        self.frame += 1;
    }
}
