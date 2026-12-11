#!/bin/sh
# build.sh OUTDIR — project clipboard.memex into OUTDIR and compile clipwatch.
# The page is the source; OUTDIR holds only generated files.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?usage: build.sh OUTDIR}
python3 "$here/tangle.py" "$here/clipboard.memex" "$out"
swiftc -O -o "$out/clipwatch" "$out/clipwatch.swift"
echo "built $out/clipwatch"
