#!/bin/sh
# Build the selected Android app. Gradle orchestrates the Android side:
# it first runs build-inputs.sh for the repo-owned Rust core and web bundle,
# then compiles the Java shell and Kotlin glasses peripheral, merges the DAT
# AAR graph, packages and signs out/<brand>-debug.apk.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
LIT_BRAND=${LIT_BRAND-nina}
case "$LIT_BRAND" in
    nina|vannevar) export LIT_BRAND ;;
    *) echo "build.sh: LIT_BRAND must be nina or vannevar" >&2; exit 2 ;;
esac
library=""
skip_web=0
skip_rust=0
while [ $# -gt 0 ]; do
    case "$1" in
        --skip-web) skip_web=1 ;;
        --skip-rust) skip_rust=1 ;;
        --library) library="$2"; shift ;;
        *) echo "build.sh: unknown flag $1" >&2; exit 2 ;;
    esac
    shift
done
set -- assembleDebug
[ -n "$library" ] && set -- "$@" "-PninaLibrary=$library"
[ $skip_web = 1 ] && set -- "$@" -PninaSkipWeb=1
[ $skip_rust = 1 ] && set -- "$@" -PninaSkipRust=1
studio_java="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
if [ -n "${GRADLE_JAVA_HOME:-}" ]; then
    export JAVA_HOME="$GRADLE_JAVA_HOME"
elif [ -z "${JAVA_HOME:-}" ] && [ -d "$studio_java" ]; then
    export JAVA_HOME="$studio_java"
fi
(cd "$HERE" && ./gradlew "$@")
cp "$HERE/app/build/outputs/apk/debug/app-debug.apk" "$HERE/out/$LIT_BRAND-debug.apk"
echo "built $HERE/out/$LIT_BRAND-debug.apk"
