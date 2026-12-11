#!/bin/sh
# Compatibility wrapper; implementation is pure Mimas so JSON, deploy
# verification, and lifecycle handling never pass customer text through a shell.
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
ROOT="$(CDPATH= cd -- "$DIR/.." && pwd)"
if [ -x "$ROOT/host/target/debug/mimas" ]; then
    MIMAS="$ROOT/host/target/debug/mimas"
elif [ -x "$ROOT/mimas/target/debug/mimas" ]; then
    MIMAS="$ROOT/mimas/target/debug/mimas"
else
    MIMAS="mimas"
fi
exec "$MIMAS" run "$DIR/swfactory-direct-dispatch.lina" -- "$@"
