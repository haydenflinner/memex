#!/bin/sh
# Build the C++->mimas transpiler wasm module. wasm32-unknown-unknown +
# wasm-bindgen. Arborium-sysroot supplies the libc layer the C
# tree-sitter parser needs, so no wasip1 reactor or zig/wasi-sdk anymore.
set -eu
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "$SCRIPT_DIR/../../cppwasm"
# The crate closure's digest before the build: what pkg/SOURCES claims
# (wasm-stamp.mjs --crate-digest, the side-package stamp).
SRC_DIGEST="$(node ../web/scripts/wasm-stamp.mjs --crate-digest .)"
cargo metadata --locked --format-version 1 >/dev/null
wasm-pack build --release --target web --out-dir pkg -- --locked
gzip -9kf pkg/*.wasm
echo "$SRC_DIGEST" > pkg/SOURCES
ls -la pkg/
