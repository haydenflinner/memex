#!/bin/sh
# Build the literate-pad staticlib the Xcode app links against.
#
# Standalone:   ./build-rust.sh -iphonesimulator Debug
#               ./build-rust.sh -iphoneos Release
# From Xcode:   a Run Script phase passes "$EFFECTIVE_PLATFORM_NAME"
#               "$CONFIGURATION"; the .a lands in ios/lib/<platform>/ so
#               LIBRARY_SEARCH_PATHS can stay fixed across configs.
#
# Heavy builds serialize on the shared lock (36GB box — see AGENTS.md).
set -e
cd "$(dirname "$0")"

PLAT="${1:--iphonesimulator}"
CONF="${2:-Debug}"

case "$PLAT" in
    *simulator*|*Simulator*) TARGET=aarch64-apple-ios-sim; OUT=ios/lib/iphonesimulator ;;
    *)                       TARGET=aarch64-apple-ios;     OUT=ios/lib/iphoneos ;;
esac

FLAGS=""
SUB=debug
if [ "$CONF" = "Release" ]; then
    FLAGS="--release"
    SUB=release
fi

../../tools/build-lock cargo build -p literate-pad --target "$TARGET" $FLAGS

mkdir -p "$OUT"
cp "../target/$TARGET/$SUB/libliterate_pad.a" "$OUT/libliterate_pad.a"
echo "literate-pad: $OUT/libliterate_pad.a ($TARGET, $SUB)"
