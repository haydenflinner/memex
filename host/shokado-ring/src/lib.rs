#![forbid(unsafe_code)]
//! Fenced kernel output slots for Bento and Goose.
//!
//! A kernel output lives in a ring of slots between the job that writes it
//! and the frames that draw it ([`ring`]). A slot is `Free`, `Writing`,
//! `Published` (the slot the draw uses, and no submitted frame reads it) or
//! `InFlight` (a submitted frame reads it). A slot that a newer publish
//! replaced goes back to `Free` only when the fence of the last frame that
//! read it completes. A writer only gets a `Free` slot, so a write never
//! touches memory that a frame in flight reads.
//!
//! A layout change (a shader edit) bumps the layout generation. The drawn
//! slot keeps drawing until a job under the new generation publishes. A job
//! that started under an old generation cannot publish ([`RingError::StaleGeneration`]).
//!
//! Every publish runs [`draw::validate_draw`] first: the buffer set, the
//! byte spans, the index bounds and the draw range. A failed publish keeps
//! the drawn slot.
//!
//! [`pool`] keeps named persistent buffers at their high-water size.
//! [`graph`] checks a pass graph of named buffers, with Goose's ping-pong
//! feedback pairs, before any pass runs.
//!
//! The design follows Makepad `libs/render_kernels` (MIT, Copyright (c)
//! 2023 Makepad B.V.; see `NOTICE.md`). The Lina twin is
//! `host/web/memex/slotring-kit.lina`. Both give the same fault codes for
//! the same calls ([`RingError::code`]).

// r[impl bento.ring.parity]

pub mod draw;
pub mod graph;
pub mod pool;
pub mod ring;

pub use draw::{
    validate_draw, DrawDesc, DrawSpan, PublishError, Topology, INDEX_BUFFER, INDEX_BYTES,
};
pub use graph::{
    frame_binds, persistent_buffers, phys_name, BufDecl, BufKind, GraphCheck, GraphEdge,
    GraphError, PassDecl, PassGraph, PhysBind,
};
pub use pool::{BufPool, PoolEntry, PoolError};
pub use ring::{Frame, Lease, Ring, RingError, RingLayout, RingStats, Slot, SlotState};

/// Slot arenas and pool buffers grow in steps of this many bytes.
pub const ALIGN: u64 = 256;

/// `n` rounded up to a whole number of [`ALIGN`] steps.
pub fn round_up(n: u64) -> u64 {
    n.div_ceil(ALIGN).saturating_mul(ALIGN)
}
