//! Sequential `rayon` on wasm32.
//!
//! The pool API (`join`, `scope`, `spawn`, `ThreadPool`, …) lives in
//! `rayon-core` upstream, so it comes through the rayon-core shim's
//! single-threaded stand-ins. Re-exported wholesale so `rayon::X` and
//! `rayon_core::X` stay the same type, as they are in real rayon.

pub mod iter;
pub mod prelude;
pub mod slice;
pub mod str;
pub mod vec;

pub use rayon_core::*;
