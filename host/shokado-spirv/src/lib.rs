//! shokado-spirv: a dependency-free SPIR-V 1.3 module builder and a
//! backend from a Shokado-aligned IR to Vulkan SPIR-V.
//!
//! Why this crate exists: Android, Linux and Quest drivers take SPIR-V
//! directly. A C++ toolchain (glslang, SPIRV-Tools, a SPIR-V cross
//! compiler) adds megabytes to the app and a second compiler whose rules
//! can drift from ours. This crate writes the words itself with `std`
//! only, and it uses no `unsafe` code.
//!
//! - [`spirv`]: the binary builder. It keeps the logical sections of a
//!   module, interns types, constants and strings, and checks a word
//!   stream ([`spirv::validate`]).
//! - [`disasm`]: a readable listing of a word stream, for tests and the
//!   workbench page.
//! - [`ir`]: the input IR. Its scalar tags and operator tags have the
//!   numbers of the `SKD_IRB_*` constants of `host/shokado-wasm`, so the
//!   Shokado IR builder can feed it without a table.
//! - [`lower`]: one SPIR-V module for each entry point, with only the
//!   functions and globals that the entry point reaches.
//! - [`uniform_packing`]: Vulkan std140 and std430 layouts.
//! - [`pick`]: the 24-bit pick-ID fragment variant.
//!
//! # Credits
//!
//! The design follows `platform/shader/src/spirv.rs`,
//! `shader_ir_spirv.rs`, `shader_ir_pick.rs` and `uniform_packing.rs` of
//! Makepad (MIT License, Copyright (c) 2023 Makepad B.V.). Makepad takes
//! its safe lowering rules from the SPIR-V backend of naga (gfx-rs, MIT OR
//! Apache-2.0). This crate uses these naga rules: integer division and
//! remainder that never trap (`write_wrapped_binary_op`), clamped float to
//! integer conversion (`write_as`), `Flat` integer fragment inputs
//! (`write_varying`) and `Block` globals (`write_global_variable`). See
//! `NOTICE.md` for the licence texts.

// r[impl shokado.spirv.self-contained]
#![forbid(unsafe_code)]

pub mod disasm;
pub mod ir;
pub mod lower;
pub mod pick;
pub mod spirv;
pub mod uniform_packing;

pub use lower::{lower_entry, lower_module, LowerError, Lowered};
