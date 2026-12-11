//! Sequential stand-in for `rayon-core` on `wasm32-unknown-unknown`.
//!
//! The work-stealing pool can never spawn on wasm32, so every operation
//! the real pool would have serialized anyway just runs inline here.
//! On other targets this re-exports the vendored rayon-core.

#[cfg(not(target_arch = "wasm32"))]
pub use rayon_core_real::*;

#[cfg(target_arch = "wasm32")]
mod imp;

#[cfg(target_arch = "wasm32")]
pub use imp::*;
