#!/bin/sh
# The release build of the main module (`npm run wasm:release`).
#
# wasm-pack hands wasm-bindgen the whole release module, names and DWARF
# included (about 115 MB). On 2026-12-04 bindgen grew to 7.4 GB and
# earlyoom killed it. So this strips the module first, as scripts/wasm.sh
# does for dev builds, then runs bindgen and `wasm-opt -O`, the steps
# wasm-pack runs for a release. The guard (tools/memex-wasm/wasm-guard.lina) wants
# no name or debug sections in a shipped module, so stripping first loses
# nothing.
set -e
cd "$(dirname "$0")/../../wasm"
BG_VER="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/"/, "", $3); print $3; exit }' ../../Cargo.lock)"
BG_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/.wasm-pack"
[ "$(uname -s)" = "Darwin" ] && BG_CACHE="$HOME/Library/Caches/.wasm-pack"
BG="$BG_CACHE/wasm-bindgen-cargo-install-$BG_VER/wasm-bindgen"
[ -x "$BG" ] || BG=wasm-bindgen
OPT="$(command -v wasm-opt || ls "$BG_CACHE"/wasm-opt-*/bin/wasm-opt 2>/dev/null | head -1)"
SRC_DIGEST="$(node ../web/scripts/wasm-stamp.mjs --digest)"
cargo build --locked --target wasm32-unknown-unknown -p literate-wasm --release
IN=../target/wasm32-unknown-unknown/release/literate_wasm.wasm
STRIPPED="${IN%.wasm}.stripped.wasm"
cp "$IN" "$STRIPPED"
sh ../web/scripts/wasm-strip.sh "$STRIPPED"
"$BG" --target web --out-dir pkg --out-name literate_wasm "$STRIPPED"
[ -n "$OPT" ] && "$OPT" -O pkg/literate_wasm_bg.wasm -o pkg/literate_wasm_bg.wasm
rm -f pkg/PROFILE
gzip -9kf pkg/*.wasm
echo "$SRC_DIGEST" > pkg/SOURCES
