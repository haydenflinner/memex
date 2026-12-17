#!/bin/sh
# Full eval module (all features) into wasm/pkg/ — the dev default.
# Drives cargo + wasm-bindgen directly because wasm-pack can't build a
# custom profile: this uses `devwasm` (inherits dev, opt-level=1), which
# keeps the ~1min non-LTO build but avoids the ~600MB opt-level=0 module
# every client would otherwise download. `npm run wasm:release|fast`
# (wasm-pack --release) is the shipping build.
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
# The sources' digest before the build: what pkg/SOURCES claims (wasm-stamp.mjs).
SRC_DIGEST="$(node ../web/scripts/wasm-stamp.mjs --digest)"
cargo build --locked --target wasm32-unknown-unknown -p literate-wasm --profile devwasm
IN=../target/wasm32-unknown-unknown/devwasm/literate_wasm.wasm
# The `name` section and the DWARF are most of a dev module (~700MB of
# ~820MB) and only serve stack traces. Strip them from a copy BEFORE
# wasm-bindgen: bindgen on the full module peaks near 7GB and earlyoom
# kills it on a busy machine ("wasm-bindgen: exited with signal: 15");
# on the stripped ~120MB copy it takes ~30s. Set LIT_WASM_NAMES=1 to keep
# the names (bindgen then reads the full module).
if [ -z "$LIT_WASM_NAMES" ]; then
    cp "$IN" "${IN%.wasm}.stripped.wasm"
    sh ../web/scripts/wasm-strip.sh "${IN%.wasm}.stripped.wasm"
    IN="${IN%.wasm}.stripped.wasm"
fi
"$BG" --target web --debug --out-dir pkg --out-name literate_wasm "$IN"
gzip -9kf pkg/*.wasm
echo devwasm > pkg/PROFILE
echo "$SRC_DIGEST" > pkg/SOURCES
echo "*** pkg is a devwasm build (opt-level=1, no LTO) — 'npm run wasm:release' for shipping." >&2
