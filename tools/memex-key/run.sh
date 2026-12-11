#!/bin/sh
# Splice keycards-kit.lina in front of key.lina and run it: the same
# include a page gets from `use "keycards-kit";`. Called by
# `tools/memex key` as `sh tools/memex-key/run.sh $LINA <args...>`.
set -e
LINA="$1"
shift
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
KIT="$ROOT/host/web/lessons/keycards-kit.lina"
SRC="$HERE/key.lina"
CACHE_DIR="$ROOT/host/web/.devnet"
CACHE="$CACHE_DIR/memex-key.assembled.lina"
if [ ! -f "$CACHE" ] || [ "$KIT" -nt "$CACHE" ] || [ "$SRC" -nt "$CACHE" ]; then
    mkdir -p "$CACHE_DIR"
    TMP="$CACHE.tmp.$$"
    {
        # The kit's leading ``` prose block is page prose, not code.
        awk 'NR==1 && /^```/ {skip=1; next} skip && /^```/ {skip=0; next} !skip' "$KIT"
        printf '\n// --- tools/memex-key/key.lina ---\n'
        grep -v '^use "keycards-kit";$' "$SRC"
    } > "$TMP"
    mv "$TMP" "$CACHE"
fi
MEMEX_KEY_LINA="$LINA" exec "$LINA" run "$CACHE" -- "$@"
