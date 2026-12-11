//! Handles and page names live in the `literate-names` crate. One copy
//! shared with the browser (through seal-wasm). This module re-exports
//! it so the keeper's call sites keep their `names::` paths; the keeper
//! owns only persistence and transport around these pure rules.
pub use literate_names::*;
