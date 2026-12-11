#!/bin/sh
# Strip the wasm `name` section. Rustc emits function names into every
# profile (~50MB release, ~530MB dev on this dep tree) and they only
# serve stack traces. Uses the wasm-pack-cached wasm-opt; a no-op if
# absent. Kept out of `wasm`/`wasm:darkly` (the --dev builds): names are
# the point of a debug module.
set -e
BG_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/.wasm-pack"
[ "$(uname -s)" = "Darwin" ] && BG_CACHE="$HOME/Library/Caches/.wasm-pack"
OPT="$(command -v wasm-opt || ls "$BG_CACHE"/wasm-opt-*/bin/wasm-opt 2>/dev/null | head -1)"
if [ -n "$OPT" ]; then
    # Binaryen 133+ `--all-features` emits compact-imports (0x7E) which
    # wasm-bindgen's wasmparser rejects; disable compact-imports when supported.
    if "$OPT" --help 2>&1 | grep -q -- '--disable-compact-imports'; then
        "$OPT" --all-features --disable-compact-imports --strip-debug "$1" -o "$1"
    else
        "$OPT" --all-features --strip-debug "$1" -o "$1"
    fi
fi
