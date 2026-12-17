#!/bin/sh
# Build the Shokado + Bento shader compiler & checked CPU VM wasm module
# (wasm32-unknown-unknown + wasm-bindgen, freestanding C11 + Naga SPIR-V->WGSL/GLSL).
set -eu
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "$SCRIPT_DIR/../../shokado-wasm"
SRC_DIGEST="$(node ../web/scripts/wasm-stamp.mjs --crate-digest .)"
cargo metadata --locked --format-version 1 >/dev/null
wasm-pack build --release --target web --out-dir pkg -- --locked
gzip -9kf pkg/*.wasm
echo "$SRC_DIGEST" > pkg/SOURCES
ls -lh pkg/
