#!/bin/sh
# OpenMLS group-messaging module into mls-wasm/pkg/.
#
#   sh scripts/wasm-mls.sh            dev build (`npm run wasm:mls`)
#   sh scripts/wasm-mls.sh release    shipping build (`npm run wasm:mls:release`)
#
# The dev build uses the devwasm profile; like the other dev modules,
# names/DWARF are stripped before bindgen and the .gz sidecar is
# refreshed for wasmload. bindgen's --debug writes a `name` section, so
# the wasm guard refuses a dev build in a shipped bundle. The release
# build uses the release profile, bindgen without --debug and with
# --remove-name-section, then `wasm-opt -O`.
set -e
cd "$(dirname "$0")/../../mls-wasm"
# The crate closure's digest before the build: what pkg/SOURCES claims
# (wasm-stamp.mjs --crate-digest, the side-package stamp).
SRC_DIGEST="$(node ../web/scripts/wasm-stamp.mjs --crate-digest .)"
BG_VER="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/"/, "", $3); print $3; exit }' ../../Cargo.lock)"
BG_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/.wasm-pack"
[ "$(uname -s)" = "Darwin" ] && BG_CACHE="$HOME/Library/Caches/.wasm-pack"
BG="$BG_CACHE/wasm-bindgen-cargo-install-$BG_VER/wasm-bindgen"
[ -x "$BG" ] || BG=wasm-bindgen

# Vite watches pkg while it serves the app. Writing bindgen's files one at a
# time lets a running or newly started server bind a half-written package; the
# failure then survives the rebuild because no later file change arrives.
# Generate into a sibling directory and swap only after every sidecar exists.
STAGE=".pkg-stage-$$"
OLD=".pkg-old-$$"
cleanup() {
    rm -rf "$STAGE"
    if [ -d "$OLD" ]; then
        if [ -d pkg ]; then rm -rf "$OLD"; else mv "$OLD" pkg; fi
    fi
}
trap cleanup EXIT
rm -rf "$STAGE" "$OLD"
mkdir "$STAGE"

finish_pkg() {
    if [ -d pkg ]; then mv pkg "$OLD"; fi
    mv "$STAGE" pkg
    rm -rf "$OLD"
    trap - EXIT
}

if [ "$1" = release ]; then
    OPT="$(command -v wasm-opt || ls "$BG_CACHE"/wasm-opt-*/bin/wasm-opt 2>/dev/null | head -1)"
    cargo build --locked --target wasm32-unknown-unknown -p literate-mls-wasm --release
    IN=../target/wasm32-unknown-unknown/release/literate_mls_wasm.wasm
    cp "$IN" "${IN%.wasm}.stripped.wasm"
    sh ../web/scripts/wasm-strip.sh "${IN%.wasm}.stripped.wasm"
    "$BG" --target web --remove-name-section --out-dir "$STAGE" --out-name literate_mls_wasm "${IN%.wasm}.stripped.wasm"
    [ -n "$OPT" ] && "$OPT" -O "$STAGE/literate_mls_wasm_bg.wasm" -o "$STAGE/literate_mls_wasm_bg.wasm"
    gzip -9kf "$STAGE"/*.wasm
    echo "$SRC_DIGEST" > "$STAGE/SOURCES"
    finish_pkg
    exit 0
fi
cargo build --locked --target wasm32-unknown-unknown -p literate-mls-wasm --profile devwasm
IN=../target/wasm32-unknown-unknown/devwasm/literate_mls_wasm.wasm
if [ -z "$LIT_WASM_NAMES" ]; then
    cp "$IN" "${IN%.wasm}.stripped.wasm"
    sh ../web/scripts/wasm-strip.sh "${IN%.wasm}.stripped.wasm"
    IN="${IN%.wasm}.stripped.wasm"
fi
"$BG" --target web --debug --out-dir "$STAGE" --out-name literate_mls_wasm "$IN"
gzip -9kf "$STAGE"/*.wasm
echo "$SRC_DIGEST" > "$STAGE/SOURCES"
echo devwasm > "$STAGE/PROFILE"
finish_pkg
