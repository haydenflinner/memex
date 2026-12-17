#!/bin/sh
# Lite boot module: literate-wasm with no features — document ops only,
# no eval/typeset/tape, for the first paint. wasm-pack can't pass cargo
# feature flags, so this drives cargo + wasm-bindgen directly into
# wasm/pkg-lite/ (same pkg layout as wasm-pack output). Every eval
# consumer goes through the eval worker or the warmed full module via
# src/fullglue.ts; prose prims emit markup-passthrough specs that
# prosebake.ts rasterizes through the eval worker.
set -e
cd "$(dirname "$0")/../../wasm"
# wasm-bindgen's CLI must match the crate's version exactly. Use the copy
# wasm-pack cached for the version in Cargo.lock when there is one, else
# whatever is on PATH.
BG_VER="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/"/, "", $3); print $3; exit }' ../../Cargo.lock)"
BG_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/.wasm-pack"
[ "$(uname -s)" = "Darwin" ] && BG_CACHE="$HOME/Library/Caches/.wasm-pack"
BG="$BG_CACHE/wasm-bindgen-cargo-install-$BG_VER/wasm-bindgen"
[ -x "$BG" ] || BG=wasm-bindgen
# `dev` = fast non-LTO optimized profile (`fastwasm`, no wasm-opt): links in
# seconds and runs at near-release speed in Chrome. Set LIT_WASM_NAMES=1 to
# fall back to `devwasm` with debug names for stack traces.
# The sources' digest before the build: what pkg-lite/SOURCES claims (wasm-stamp.mjs).
SRC_DIGEST="$(node ../web/scripts/wasm-stamp.mjs --digest)"
if [ "$1" = "dev" ]; then
    if [ -n "$LIT_WASM_NAMES" ]; then
        cargo build --locked --target wasm32-unknown-unknown -p literate-wasm --no-default-features --profile devwasm
        "$BG" --target web --debug --out-dir pkg-lite --out-name literate_wasm \
            ../target/wasm32-unknown-unknown/devwasm/literate_wasm.wasm
        gzip -9kf pkg-lite/*.wasm
        echo dev > pkg-lite/PROFILE
        echo "$SRC_DIGEST" > pkg-lite/SOURCES
        echo "*** pkg-lite is a DEBUG build (LIT_WASM_NAMES=1) — page/live eval runs ~20x slower." >&2
        echo "*** Rebuild 'npm run wasm:lite' before perf-sensitive testing." >&2
        exit 0
    fi
    cargo build --locked --target wasm32-unknown-unknown -p literate-wasm --no-default-features --profile fastwasm
    "$BG" --target web --remove-name-section --out-dir pkg-lite --out-name literate_wasm \
        ../target/wasm32-unknown-unknown/fastwasm/literate_wasm.wasm
    gzip -9kf pkg-lite/*.wasm
    echo fastwasm > pkg-lite/PROFILE
    echo "$SRC_DIGEST" > pkg-lite/SOURCES
    echo "*** pkg-lite is a fastwasm build (opt-level=2, no LTO) — 'npm run wasm:lite' for shipping." >&2
    exit 0
fi
cargo build --locked --profile wasm-lite --target wasm32-unknown-unknown -p literate-wasm --no-default-features
"$BG" --target web --out-dir pkg-lite --out-name literate_wasm \
    ../target/wasm32-unknown-unknown/wasm-lite/literate_wasm.wasm
# wasm-pack caches a wasm-opt; reuse it when present (-Oz pairs with wasm-lite).
OPT="$(command -v wasm-opt || ls "$BG_CACHE"/wasm-opt-*/bin/wasm-opt 2>/dev/null | head -1)"
[ -n "$OPT" ] && "$OPT" -Oz -o pkg-lite/literate_wasm_bg.wasm pkg-lite/literate_wasm_bg.wasm
gzip -9kf pkg-lite/*.wasm
echo release > pkg-lite/PROFILE
echo "$SRC_DIGEST" > pkg-lite/SOURCES
