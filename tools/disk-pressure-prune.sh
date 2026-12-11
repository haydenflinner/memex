#!/bin/sh
# Launcher for tools/disk-pressure-prune.lina (the hourly launchd job and
# build-lock's disk gate call this). It runs the script with this
# worktree's `lina` through tools/lina and sets NINA_REPO_ROOT, so the
# script finds tools/build-lock wherever the caller's cwd is. The old
# `mimas` binary is stale: it has no `sys::env`.
set -eu
DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$DIR/.." && pwd)"
export NINA_REPO_ROOT="${NINA_REPO_ROOT:-$ROOT}"
# The prune frees disk: its own build-lock calls must not wait on the
# disk gate that called it, or each one prunes again inside the last.
export DSA_LOCK_DISKFREE_GB=0
LINA_QUIET=1 exec "$DIR/lina" run "$DIR/disk-pressure-prune.lina" -- "$@"
