#!/bin/zsh
# Build tracey from git main (the release on crates.io can lag, e.g.
# 1.3.0 reads markdown requirement markers only). Installs into
# .scratch/tracey-root so the system cargo bin stays untouched; run
# that binary or put the root on PATH to try a newer tracey.
cd "$(dirname "$0")/../.." || exit 1
mkdir -p .scratch
tools/build-lock env \
  CARGO_TARGET_DIR="$PWD/.scratch/tracey-target" cargo install --locked --jobs 6 \
  --root "$PWD/.scratch/tracey-root" --git https://github.com/bearcove/tracey \
  --branch main tracey > "$PWD/.scratch/tracey-build.log" 2>&1
echo "exit $?" >> "$PWD/.scratch/tracey-build.log"
