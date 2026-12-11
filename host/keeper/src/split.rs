//! Outbound frame splitting (audit K-5). The transport refuses any
//! frame over `MAX_FRAME` in both directions, so every frame whose size
//! grows with stored data is packed under `FRAME_BUDGET`. Sizes are
//! measured on the encoded JSON (base64 included), never on raw bytes.
//!
//! - `roster`: whole ops per frame, in order (`roster_frames`); the
//!   client appends each frame as it lands.
//! - sealed `chunk`: whole envelopes per frame, each with its own `tip`
//!   (`chunk_batch`). The client applies each chunk as it lands, so no
//!   assembly is needed; `more: true` marks all but the last.

use crate::proto::{b64, Frame, Op};

/// Encoded length of `n` raw bytes as padded base64.
pub fn b64_len(n: usize) -> usize {
    n.div_ceil(3) * 4
}

fn enc_len<T: serde::Serialize>(v: &T) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX, |b| b.len())
}

/// Greedy-pack items (encoded sizes `sizes`) into runs whose total,
/// plus `overhead` and one separator per item, stays within `budget`.
/// Returns the run boundaries as index ranges. An item that can't fit
/// even alone is skipped (logged), it could never be sent.
fn pack(sizes: &[usize], overhead: usize, budget: usize, what: &str) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut used = overhead;
    for (i, &n) in sizes.iter().enumerate() {
        let add = n.saturating_add(1);
        if overhead.saturating_add(add) > budget {
            eprintln!(
                "keeper: {what} item {i} is {n} bytes encoded — over the frame budget, not sent"
            );
            continue;
        }
        if used + add > budget && !cur.is_empty() {
            runs.push(std::mem::take(&mut cur));
            used = overhead;
        }
        cur.push(i);
        used += add;
    }
    if !cur.is_empty() || runs.is_empty() {
        runs.push(cur);
    }
    runs
}

/// A roster's ops from `from` as `roster` frames under `budget`. Whole
/// ops per frame, in order, `more` on all but the last. The client
/// appends each frame's ops as it lands, so nothing is reassembled.
pub fn roster_frames(id: &str, ops: &[Op], budget: usize) -> Vec<Frame> {
    let overhead = enc_len(&Frame::Roster {
        id: id.to_string(),
        ops: vec![],
        more: Some(true),
        missing: None,
        wipe: None,
        capability: None,
            push: false,
    });
    let sizes: Vec<usize> = ops.iter().map(enc_len).collect();
    let runs = pack(&sizes, overhead, budget, "roster");
    let n = runs.len();
    runs.into_iter()
        .enumerate()
        .map(|(i, run)| Frame::Roster {
            id: id.to_string(),
            ops: run.into_iter().map(|j| ops[j].clone()).collect(),
            more: (i + 1 < n).then_some(true),
            missing: None,
            wipe: None,
            capability: None,
            push: false,
        })
        .collect()
}

/// How many of `frames` (sealed envelopes, each served as a
/// `[u32 LE len][bytes]` blob) fit one `chunk` for `key` under
/// `budget`. Zero means the first frame alone is too big to serve.
pub fn chunk_batch(frames: &[Vec<u8>], key: &str, budget: usize) -> usize {
    let fit = chunk_fit(key, budget);
    let mut raw = 0usize;
    let mut n = 0usize;
    for f in frames {
        let next = raw + 4 + f.len();
        if !fit(next) {
            break;
        }
        raw = next;
        n += 1;
    }
    n
}

/// Does a `chunk` frame carrying `raw` blob bytes for `key` fit
/// `budget` once encoded? The streaming form of [`chunk_batch`]. The
/// sealed serve reads frames off disk until this says stop.
pub fn chunk_fit(key: &str, budget: usize) -> impl Fn(usize) -> bool {
    let overhead = enc_len(&Frame::Chunk {
        key: key.to_string(),
        bytes: String::new(),
        tip: b64(&u64::MAX.to_le_bytes()),
        more: Some(true),
    });
    let room = budget.saturating_sub(overhead);
    move |raw| b64_len(raw) <= room
}

/// Encoded size of a chunk carrying `raw` blob bytes, what the link's
/// queue will hold for it.
pub fn chunk_len(key: &str, raw: usize) -> usize {
    b64_len(raw) + key.len() + 96
}
