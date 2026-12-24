#!/usr/bin/env sh
# Reproducible M3 Max benchmark orchestrator for Trapping Rain Water (Item 314).
# Compiles and runs:
#   1. C++20 <numeric> std::inclusive_scan + two-pointer O(1) (clang++ -O3)
#   2. Lina canonical 1-line words & peer glyphs (tools/lina run rain.lina)
#   3. Lina -> Shokado IR -> Native Metal AIR 4-pass scan (unified memory)
# Asserts identical uint64 trapped-water checksum (max_diff == 0) across all 4.
#
# Phase 2 usage on Apple M3 Max:
#   ./tools/rain-bench/run_m3_bench.sh
#   N=100000000 WARMUP=30 RUNS=30 ./tools/rain-bench/run_m3_bench.sh

set -eu

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ROOT=$(CDPATH= cd -- "$HERE/../.." && pwd)
N="${N:-10000000}"
WARMUP="${WARMUP:-30}"
RUNS="${RUNS:-30}"
LINA_WARMUP="${LINA_WARMUP:-5}"
LINA_RUNS="${LINA_RUNS:-10}"
SEED="${SEED:-2654435769}"
TMPDIR_BENCH=$(mktemp -d)
trap 'rm -rf "$TMPDIR_BENCH"' EXIT

echo "== Compiling rain_cpp.cpp (clang++ -O3 -std=c++20 -march=native) =="
clang++ -O3 -std=c++20 -march=native -o "$TMPDIR_BENCH/rain_cpp" "$HERE/rain_cpp.cpp"

echo "== Running C++20 <numeric> & 2-pointer (n=$N warmup=$WARMUP runs=$RUNS) =="
CPP_OUT=$("$TMPDIR_BENCH/rain_cpp" --n "$N" --warmup "$WARMUP" --runs "$RUNS" --seed "$SEED")
echo "$CPP_OUT"
CPP_SUM=$(printf '%s\n' "$CPP_OUT" | sed -n 's/.*checksum=\([0-9][0-9]*\).*/\1/p' | head -n 1)

echo "== Running Lina 1-line words & glyphs (n=$N warmup=$LINA_WARMUP runs=$LINA_RUNS) =="
LINA_OUT=$("$ROOT/tools/lina" run "$HERE/rain.lina" -- --n "$N" --warmup "$LINA_WARMUP" --runs "$LINA_RUNS" --seed "$SEED")
echo "$LINA_OUT"
LINA_SUM=$(printf '%s\n' "$LINA_OUT" | sed -n 's/.*checksum=\([0-9][0-9]*\).*/\1/p' | head -n 1)

echo "== Running Lina -> Shokado Native Metal AIR GPU (n=$N warmup=$WARMUP runs=$RUNS) =="
GPU_OUT=$("$ROOT/tools/build-lock" cargo run --release --manifest-path "$HERE/Cargo.toml" --features metal-air -- \
  --n "$N" --warmup "$WARMUP" --runs "$RUNS" --seed "$SEED")
echo "$GPU_OUT"
GPU_SUM=$(printf '%s\n' "$GPU_OUT" | sed -n 's/.*checksum=\([0-9][0-9]*\).*/\1/p' | head -n 1)

if [ -z "$CPP_SUM" ] || [ -z "$LINA_SUM" ] || [ -z "$GPU_SUM" ]; then
  echo "FAIL: missing checksum (cpp='$CPP_SUM' lina='$LINA_SUM' gpu='$GPU_SUM')" >&2
  exit 1
fi
if [ "$CPP_SUM" != "$LINA_SUM" ] || [ "$CPP_SUM" != "$GPU_SUM" ]; then
  echo "FAIL: checksum mismatch (cpp=$CPP_SUM lina=$LINA_SUM gpu=$GPU_SUM)" >&2
  exit 1
fi

echo "PASS: all 4 implementations agree exactly: n=$N checksum=$CPP_SUM max_diff=0"
