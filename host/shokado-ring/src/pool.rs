//! Named buffers that persist across frames and edits, like Goose's page
//! buffers. A buffer's allocation grows to its high-water mark in
//! [`ALIGN`](crate::ALIGN) steps and never shrinks, so a frame that asks
//! for less does not reallocate.

use crate::round_up;
use std::fmt;

/// One named persistent buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolEntry {
    pub name: String,
    pub elem_bytes: u64,
    /// Elements the last request asked for.
    pub len: u64,
    /// The most elements asked for in the current element size.
    pub high_water_elems: u64,
    /// The most bytes ever asked for.
    pub high_water_bytes: u64,
    /// The allocation. It never shrinks.
    pub alloc_bytes: u64,
    pub grows: u64,
}

impl PoolEntry {
    /// Elements of the current size that fit the allocation.
    pub fn capacity(&self) -> u64 {
        self.alloc_bytes.checked_div(self.elem_bytes).unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolError {
    /// An empty name, a zero element size, or a size past `u64`.
    BadRequest { name: String },
}

impl PoolError {
    pub fn code(&self) -> &'static str {
        match self {
            PoolError::BadRequest { .. } => "bad_request",
        }
    }
}

impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PoolError::BadRequest { name } => {
                write!(f, "buffer `{}`: bad element size or length", name)
            }
        }
    }
}

impl std::error::Error for PoolError {}

#[derive(Clone, Debug, Default)]
pub struct BufPool {
    entries: Vec<PoolEntry>,
    grows: u64,
}

impl BufPool {
    pub fn new() -> BufPool {
        BufPool::default()
    }

    pub fn get(&self, name: &str) -> Option<&PoolEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn entries(&self) -> &[PoolEntry] {
        &self.entries
    }

    /// Allocations grown, over every buffer.
    pub fn grows(&self) -> u64 {
        self.grows
    }

    // r[impl bento.ring.high-water]
    /// Reserves `len` elements of `elem_bytes` for buffer `name`.
    pub fn reserve(
        &mut self,
        name: &str,
        elem_bytes: u64,
        len: u64,
    ) -> Result<&PoolEntry, PoolError> {
        let bytes = match len.checked_mul(elem_bytes) {
            Some(bytes) if elem_bytes > 0 && !name.is_empty() => bytes,
            _ => {
                return Err(PoolError::BadRequest {
                    name: name.to_string(),
                })
            }
        };
        let k = match self.entries.iter().position(|e| e.name == name) {
            Some(k) => k,
            None => {
                self.entries.push(PoolEntry {
                    name: name.to_string(),
                    elem_bytes,
                    len: 0,
                    high_water_elems: 0,
                    high_water_bytes: 0,
                    alloc_bytes: 0,
                    grows: 0,
                });
                self.entries.len() - 1
            }
        };
        let e = &mut self.entries[k];
        if e.elem_bytes != elem_bytes {
            e.elem_bytes = elem_bytes;
            e.high_water_elems = 0;
        }
        e.len = len;
        e.high_water_elems = e.high_water_elems.max(len);
        e.high_water_bytes = e.high_water_bytes.max(bytes);
        let want = round_up(e.high_water_bytes);
        if want > e.alloc_bytes {
            e.alloc_bytes = want;
            e.grows += 1;
            self.grows += 1;
        }
        Ok(&self.entries[k])
    }
}
