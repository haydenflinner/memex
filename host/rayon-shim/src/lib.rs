//! Sequential stand-in for rayon on `wasm32-unknown-unknown`.
//!
//! Rayon compiles and *runs* on wasm32, but the work-stealing pool can
//! never spawn, so every `par_*` op already executes serially. Wrapped
//! in ~5 MB of dead scheduler code. This crate patches `rayon` to a shim
//! that keeps the API surface (trait shapes included, so consumers that
//! *implement* `ParallelIterator`/`Producer`/`Consumer` still typecheck)
//! but drives everything through plain `Iterator`s inline.
//!
//! On every other target it re-exports the real rayon.

#[cfg(not(target_arch = "wasm32"))]
pub use rayon_real::*;

#[cfg(target_arch = "wasm32")]
mod imp;

#[cfg(target_arch = "wasm32")]
pub use imp::*;
