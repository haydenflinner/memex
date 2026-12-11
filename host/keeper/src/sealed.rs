//! A page's sealed log, as the host keeps it.
//!
//! The host can't merge ciphertext, so a page's history is its envelope
//! log served verbatim (`sealedlog.rs` holds the rows). This is the
//! in-memory bookkeeping beside it: where the log starts after a wipe,
//! how long it is, its generation, and the per-person write meter.
//! Who may read or write is the page roster's question, not this file's.

use std::collections::HashMap;

/// One page's log cap (bytes).
pub const MAX_PAGE_BYTES: u64 = 256 << 20;
/// Envelopes one person may write to one page per minute. This matches
/// the per-transport bound: a collaborative agent streaming small but real
/// edits is legitimate traffic, and the transport meter still bounds the
/// host-wide cost when several of the person's devices write at once.
pub const WRITES_PER_MIN: u32 = 600;

pub struct Log {
    /// The person charged for the log's bytes — the page's creator.
    pub owner: String,
    /// Bytes held (past the wiped prefix).
    pub bytes: u64,
    /// The wiped prefix's length — the log's absolute first position.
    pub base: u64,
    /// Frames held past `base`.
    pub count: u64,
    /// Moves when a ban purge renumbers the log, so a client's stored
    /// position is never read against different frames.
    pub gen: u64,
    /// person → (window start ms, writes in it).
    pub rate: HashMap<String, (i64, u32)>,
}

impl Log {
    pub fn new(owner: String) -> Self {
        Log {
            owner,
            bytes: 0,
            base: 0,
            count: 0,
            gen: next_gen(0),
            rate: HashMap::new(),
        }
    }

    /// The person meter and the page byte cap, checked before a write
    /// is stored.
    pub fn admit(&mut self, person: &str, len: usize, now_ms: i64) -> Result<(), &'static str> {
        let win = self.rate.entry(person.to_string()).or_insert((now_ms, 0));
        if now_ms - win.0 >= 60_000 {
            *win = (now_ms, 0);
        }
        win.1 += 1;
        if win.1 > WRITES_PER_MIN {
            return Err("rate");
        }
        if self.bytes + len as u64 > MAX_PAGE_BYTES {
            return Err("full");
        }
        Ok(())
    }

    /// A frame landed in `sealed_log` at `end()`.
    pub fn stored(&mut self, len: usize) {
        self.bytes += len as u64;
        self.count += 1;
    }

    /// Absolute end position, the frontier a sub tracks.
    pub fn end(&self) -> u64 {
        self.base + self.count
    }
}

/// A generation past `cur`. The clock in ms when it's ahead, else
/// `cur + 1`: monotonic per page, and fresh for a re-created key.
pub fn next_gen(cur: u64) -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    now.max(cur + 1)
}

/// The sealed frontier a sub tracks: `sub.vv` for a sealed key is the
/// 8-byte little-endian absolute seq served so far (also `wrote`'s tip).
pub fn frontier(n: u64) -> Vec<u8> {
    n.to_le_bytes().to_vec()
}

/// Decode a sealed sub's frontier. `None` on any other shape.
pub fn frontier_at(vv: &[u8]) -> Option<u64> {
    let b: [u8; 8] = vv.try_into().ok()?;
    Some(u64::from_le_bytes(b))
}

/// A chunk's tip: `u64le(position) ‖ u64le(gen) ‖ u64le(serve)`,
/// where the client stands after this chunk, in which generation of the
/// log, and which of its `sub`s this serve answers. A client drops a
/// chunk of any serve but its latest, so a resub never has to reason
/// about chunks still in flight from the one before.
pub fn tip(n: u64, gen: u64, serve: u64) -> Vec<u8> {
    let mut out = n.to_le_bytes().to_vec();
    out.extend_from_slice(&gen.to_le_bytes());
    out.extend_from_slice(&serve.to_le_bytes());
    out
}

/// A sub's claim. The same shape as [`tip`]: `(position, serve)`. The
/// position is honored exactly within `base..=end` under the current
/// generation (a ciphertext log reveals nothing past what any admitted
/// reader can already fetch); anything else (empty, zero, another
/// generation, past the end, behind a wipe) serves from `base`.
pub fn claim(claim: &[u8], ep: Option<&Log>) -> (u64, u64) {
    let word = |i: usize| {
        claim
            .get(i * 8..i * 8 + 8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes)
    };
    let serve = word(2).unwrap_or(0);
    let Some(ep) = ep else { return (0, serve) };
    match (word(0), word(1)) {
        (Some(at), Some(gen)) if gen == ep.gen && at >= ep.base && at <= ep.end() => (at, serve),
        _ => (ep.base, serve),
    }
}
