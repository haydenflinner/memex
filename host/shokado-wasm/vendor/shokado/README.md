# Vendored Shokado + Bento

- Upstream: https://github.com/shokado/shokado (https://shokado.org/)
- Version: `0.1.1-alpha`
- Pinned commit: `6eceee0bb121da408050d79a5162bf80756bf925`
- License: MIT (see `COPYRIGHT` — Copyright © 2026 Dale Weiler, with musl math library and Berkeley SoftFloat attributions)
- Generated via `make unified` (`bento.h`) + `std/std.bento`

## Minimal wasm32 portability guards in `bento.h`
1. Guard the four 64-bit struct size `SKD_STATIC_ASSERT`s (`SKDTypeParam`, `SKDTypeField`, `SKDTypeSig`, `SKDTypeStruct`) with `#if defined(__LP64__) || defined(_WIN64)` so 32-bit `wasm32-unknown-unknown` compiles cleanly.
2. Guard `#if __has_attribute(musttail) && !defined(SKD_ARCH_WASM)` so `skd_vm` uses its built-in trampoline loop on WebAssembly without requiring the `tail-call` proposal.
3. Guard `GLSL`, `BTO`, `AIR`, and `DXIL` entries in `SKD_GEN_TARGETS` with `#ifndef SKD_WASM_SLIM` so WASM builds link only SPIR-V + Checked VM while native builds retain all backends.
