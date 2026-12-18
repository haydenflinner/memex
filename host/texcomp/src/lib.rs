//! Texture compression: the block codecs and the container every texture
//! travels in.
//!
//! No dependencies and no `unsafe`. A texture arrives from outside the
//! process — a converted model, a published asset, a file someone dropped in
//! — so every length and offset in here is untrusted input and is checked
//! before it is used.
//!
//! Adapted from Makepad `libs/texcomp`, Copyright (c) 2023 Makepad B.V.,
//! used under the MIT License or the Apache License 2.0, at your option.
//! See `host/texcomp/NOTICE.md` and `host/web/lessons/credits.memex`.
//! This copy adds a side limit and checked sizes on every image entry
//! point, a level-count rule in the KTX2 reader, shift-safe mip extents and
//! the [`Executor`] trait.

// r[impl texcomp.rust.safe]
#![forbid(unsafe_code)]

pub mod astc;
pub mod basis;
#[expect(
    clippy::needless_range_loop,
    reason = "Keep the codec indices aligned with the block format"
)]
pub mod bc1;
#[expect(
    clippy::needless_range_loop,
    reason = "Keep the codec indices aligned with the block format"
)]
pub mod bc7;
pub mod bc7_tables;
#[expect(
    clippy::needless_range_loop,
    reason = "Keep the codec indices aligned with the block format"
)]
pub mod etc;
pub mod ktx2;
pub mod rgtc;
#[expect(
    clippy::needless_range_loop,
    reason = "Keep the codec indices aligned with the block format"
)]
pub mod transcode;
#[expect(
    clippy::needless_range_loop,
    reason = "Keep the codec indices aligned with the block format"
)]
pub mod uastc;
pub mod uastc_tables;

/// A synchronous callback that dispatches indexed chunks to an executor.
pub type RunChunks<'a> = dyn Fn(usize, &(dyn Fn(usize) + Sync)) + 'a;

/// Run every chunk on the calling thread. Image encoders accept an executor
/// with this signature: it must call `work` exactly once for every index in
/// `0..chunks`, in any order, and return only after all calls have finished.
pub fn run_inline(chunks: usize, work: &(dyn Fn(usize) + Sync)) {
    for index in 0..chunks {
        work(index);
    }
}

// r[impl texcomp.rust.executor]
/// A pluggable way to run encoder chunks. `run` must call `work` exactly once
/// for every index in `0..chunks`, in any order, and return only after all
/// calls have finished. The encoders write disjoint block bands, so the
/// output bytes do not depend on the executor.
pub trait Executor {
    fn run(&self, chunks: usize, work: &(dyn Fn(usize) + Sync));
}

/// Every chunk on the calling thread, in index order. The wasm build uses
/// this one: it has no threads.
pub struct Inline;

impl Executor for Inline {
    fn run(&self, chunks: usize, work: &(dyn Fn(usize) + Sync)) {
        run_inline(chunks, work);
    }
}

/// Chunks shared out to scoped `std` threads that pull the next index from
/// one counter. Native targets only.
pub struct ScopedThreads {
    pub workers: usize,
}

impl Executor for ScopedThreads {
    fn run(&self, chunks: usize, work: &(dyn Fn(usize) + Sync)) {
        let workers = self.workers.max(1).min(chunks);
        if workers <= 1 {
            run_inline(chunks, work);
            return;
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if index >= chunks {
                        break;
                    }
                    work(index);
                });
            }
        });
    }
}

/// The `run` argument the image encoders take, backed by an [`Executor`]:
/// `bc7::encode_image(&rgba, w, h, &run_on(&ScopedThreads { workers: 4 }))`.
pub fn run_on(executor: &dyn Executor) -> impl Fn(usize, &(dyn Fn(usize) + Sync)) + '_ {
    move |chunks: usize, work: &(dyn Fn(usize) + Sync)| executor.run(chunks, work)
}

/// Largest texture side, in texels, that the image entry points accept.
/// 16384 is the common GPU limit, and 16384 x 16384 RGBA8 is 2^30 bytes, so
/// every size below it fits a 32-bit `usize` (wasm32).
pub const MAX_DIMENSION: u32 = 16_384;

/// `Err` when a side is past [`MAX_DIMENSION`].
pub fn check_extent(width: u32, height: u32) -> Result<(), String> {
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(format!(
            "{width}x{height} exceeds the {MAX_DIMENSION}-texel side limit"
        ));
    }
    Ok(())
}

/// Bytes of a `width x height` image with `channels` bytes per texel, after
/// [`check_extent`]. Checked arithmetic: no size can wrap.
pub fn texel_bytes(width: u32, height: u32, channels: usize) -> Result<usize, String> {
    check_extent(width, height)?;
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(channels))
        .ok_or_else(|| format!("{width}x{height}x{channels} bytes overflow usize"))
}

/// Keep whole block-row bands and BC7's existing 512-block hand-off grain,
/// independent of the executor's worker count. Each block occupies 16 bytes.
fn encode_row_chunks(
    out: &mut [u8],
    blocks_x: usize,
    run: &crate::RunChunks<'_>,
    encode: impl Fn(usize, &mut [u8]) + Sync,
) {
    let rows_per = 512usize.div_ceil(blocks_x);
    // One metadata allocation; no chunk buffers or copies. The locks only
    // transfer disjoint exclusive borrows, never surround compression work.
    let slots: Vec<_> = out
        .chunks_mut(rows_per * blocks_x * 16)
        .map(|rows| std::sync::Mutex::new(Some(rows)))
        .collect();
    run(slots.len(), &|index| {
        let rows = slots[index]
            .lock()
            .unwrap()
            .take()
            .expect("chunk run more than once");
        encode(index * rows_per, rows);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_chunk_order_preserves_encoded_bytes() {
        // Two bands, a short final band, and partial tiles on both edges.
        // Distinct solid tiles keep this small while exposing misplaced bands.
        let (w, h) = (7u32, 1025u32);
        let rgba: Vec<u8> = (0..h)
            .flat_map(|y| {
                (0..w).flat_map(move |x| {
                    let tile = (y / 4) * 2 + x / 4;
                    [tile as u8, (tile >> 8) as u8, (tile * 47) as u8, 255]
                })
            })
            .collect();
        let reverse = |chunks: usize, work: &(dyn Fn(usize) + Sync)| {
            assert!(chunks > 1, "exercise chunk ordering");
            for index in (0..chunks).rev() {
                work(index);
            }
        };
        assert_eq!(
            rgtc::encode_bc5_image(&rgba, w, h, &reverse).unwrap(),
            rgtc::encode_bc5_image(&rgba, w, h, &run_inline).unwrap(),
            "BC5"
        );
        assert_eq!(
            uastc::encode_image(&rgba, w, h, uastc::Quality::Fast, &reverse).unwrap(),
            uastc::encode_image(&rgba, w, h, uastc::Quality::Fast, &run_inline).unwrap(),
            "UASTC"
        );
        let bc7 = bc7::encode_image(&rgba, w, h, &run_inline).unwrap();
        assert_eq!(
            bc7::encode_image(&rgba, w, h, &reverse).unwrap(),
            bc7,
            "BC7 RGBA"
        );
        let bgra: Vec<u32> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                ((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32
            })
            .collect();
        assert_eq!(
            bc7::encode_bgra_u32_image(&bgra, w, h, &reverse).unwrap(),
            bc7,
            "BC7 BGRA"
        );
    }
}
