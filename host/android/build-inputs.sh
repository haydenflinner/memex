#!/bin/sh
# Build the Rust JNI core and the selected web bundle.
# Gradle calls this before packaging; Android Gradle Plugin owns only Android packaging.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
HOSTDIR="$REPO/host"
OUT="$HERE/out"
LIT_BRAND=${LIT_BRAND-nina}
case "$LIT_BRAND" in
    nina|vannevar) export LIT_BRAND ;;
    *) echo "build-inputs.sh: LIT_BRAND must be nina or vannevar" >&2; exit 2 ;;
esac
ASSETS="$OUT/$LIT_BRAND/assets"
LOCK="$REPO/tools/build-lock"
[ -x "$LOCK" ] || LOCK=/Users/wow/orca/workspaces/dsa/periwinkle/tools/build-lock
SDK=${ANDROID_HOME:-$HOME/Library/Android/sdk}
MIN_SDK=28
skip_web=0
skip_rust=0
while [ $# -gt 0 ]; do
    case "$1" in
        --skip-web) skip_web=1 ;;
        --skip-rust) skip_rust=1 ;;
        *) echo "build-inputs.sh: unknown flag $1" >&2; exit 2 ;;
    esac
    shift
done
# ANDROID_ABIS defaults to arm64-v8a (real phones); pass ANDROID_ABIS=x86_64
# (for the big-vps KVM emulator) or arm64-v8a,x86_64 for a universal APK.
ANDROID_ABIS=${ANDROID_ABIS:-arm64-v8a}
mkdir -p "$ASSETS/reflex"
rm -rf "$OUT/jniLibs"
if [ $skip_rust = 0 ]; then
    NDK=${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}
    [ -n "$NDK" ] && [ -d "$NDK" ] || { echo "build-inputs.sh: no Android NDK found under $SDK/ndk" >&2; exit 1; }
    case "$(uname -s)" in
        Darwin) ndk_host=darwin-x86_64 ;;
        Linux) ndk_host=linux-x86_64 ;;
        *) echo "build-inputs.sh: unsupported NDK host" >&2; exit 1 ;;
    esac
    BIN="$NDK/toolchains/llvm/prebuilt/$ndk_host/bin"
fi
old_ifs=$IFS
IFS=,
for abi in $ANDROID_ABIS; do
    case "$abi" in
        arm64-v8a)
            triple=aarch64-linux-android
            cc_env=CC_aarch64_linux_android
            ar_env=AR_aarch64_linux_android
            linker_env=CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
            flags_env=CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS
            clang_prefix=aarch64-linux-android
            ;;
        x86_64)
            triple=x86_64-linux-android
            cc_env=CC_x86_64_linux_android
            ar_env=AR_x86_64_linux_android
            linker_env=CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER
            flags_env=CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS
            clang_prefix=x86_64-linux-android
            ;;
        *) echo "build-inputs.sh: unsupported ABI '$abi' (use arm64-v8a or x86_64)" >&2; exit 2 ;;
    esac
    mkdir -p "$OUT/jniLibs/$abi"
    SO="$HOSTDIR/target/$triple/android/libnina.so"
    if [ $skip_rust = 0 ]; then
        CLANG="$BIN/${clang_prefix}${MIN_SDK}-clang"
        echo "== libnina.so ($triple, profile android)"
        (cd "$HOSTDIR" &&
            env "$linker_env=$CLANG" "$cc_env=$CLANG" "$ar_env=$BIN/llvm-ar" \
                "$flags_env=-C link-arg=-Wl,-z,max-page-size=16384" \
                "$LOCK" cargo build -p nina-android --target "$triple" --profile android ${NINA_CARGO_JOBS:+-j $NINA_CARGO_JOBS})
    fi
    [ -f "$SO" ] || { echo "build-inputs.sh: no $SO" >&2; exit 1; }
    cp "$SO" "$OUT/jniLibs/$abi/libnina.so"
done
IFS=$old_ifs
WEB="$ASSETS/web"
if [ $skip_web = 0 ]; then
    echo "== web UI ($LIT_BRAND, vite build, native net)"
    rm -rf "$WEB"
    (cd "$HOSTDIR/web" && rm -rf dist &&
        LIT_NATIVE_NET=1 LIT_CSP=1 "$LOCK" npx vite build && mv dist "$WEB")
    rm -f "$WEB/vlm.html" "$WEB/sd.html"
    find "$WEB" -name '*.map' -delete
fi
[ -f "$WEB/index.html" ] && [ "$(cat "$WEB/app-brand" 2>/dev/null)" = "$LIT_BRAND" ] ||
    { echo "build-inputs.sh: no $LIT_BRAND web bundle; build without --skip-web" >&2; exit 1; }
echo "== on-device fiducial reflex detector"
(cd "$HOSTDIR/web" && node_modules/.bin/rolldown "$HERE/reflex/aruco-entry.js" \
    --format iife --platform browser --minify --file "$ASSETS/reflex/aruco.js")
[ -f "$ASSETS/reflex/aruco.js" ] || { echo "build-inputs.sh: reflex bundle missing" >&2; exit 1; }
