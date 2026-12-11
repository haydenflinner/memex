#!/bin/sh
# Stage one built Android APK into a web dist's /downloads directory.
# The APK itself is a build artifact, never a git object: the owner builds
# host/android/out/<brand>-debug.apk, the web deploy calls this script, and
# the checksum + metadata beside it make the served bytes auditable.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
case ${1:-} in
    nina|vannevar) BRAND=$1 ;;
    *) echo "usage: $0 {nina|vannevar} DIST" >&2; exit 2 ;;
esac
DIST=${2:-}
[ -n "$DIST" ] || { echo "usage: $0 {nina|vannevar} DIST" >&2; exit 2; }
[ -d "$DIST" ] || { echo "install-download.sh: no dist directory $DIST" >&2; exit 1; }
APK="$HERE/out/$BRAND-debug.apk"
[ -f "$APK" ] || { echo "install-download.sh: build $APK first" >&2; exit 1; }
case "$BRAND" in
    nina) WANT_PACKAGE=family.nina.app ;;
    vannevar) WANT_PACKAGE=tech.vannevar.app ;;
esac
SDK=${ANDROID_HOME:-$HOME/Library/Android/sdk}
AAPT=$(ls -d "$SDK"/build-tools/*/aapt 2>/dev/null | sort -V | tail -1 || true)
[ -n "$AAPT" ] || { echo "install-download.sh: no aapt under $SDK/build-tools" >&2; exit 1; }
BADGING=$("$AAPT" dump badging "$APK" 2>/dev/null | sed -n '1p')
case "$BADGING" in
    package:\ name=\'"$WANT_PACKAGE"\'*) ;;
    *) echo "install-download.sh: $APK is not package $WANT_PACKAGE: $BADGING" >&2; exit 1 ;;
esac
VERSION_CODE=$(printf '%s\n' "$BADGING" | sed -n "s/.*versionCode='\([^']*\)'.*/\1/p")
VERSION_NAME=$(printf '%s\n' "$BADGING" | sed -n "s/.*versionName='\([^']*\)'.*/\1/p")
SHA=$(shasum -a 256 "$APK" | awk '{print $1}')
SIZE=$(wc -c < "$APK" | tr -d "[:space:]")
SIGNER=''
APKSIGNER=$(ls -d "$SDK"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1 || true)
if [ -n "$APKSIGNER" ]; then
    SIGNER=$("$APKSIGNER" verify --print-certs "$APK" 2>/dev/null | sed -n "s/.*SHA-256 digest: \([0-9a-f]*\).*/\1/p" | head -1)
fi
OUT="$DIST/downloads"
mkdir -p "$OUT"
cp "$APK" "$OUT/$BRAND-debug.apk"
printf '%s  %s\n' "$SHA" "$BRAND-debug.apk" > "$OUT/$BRAND-debug.apk.sha256"
python3 - "$OUT/$BRAND-debug.apk.json" "$BRAND" "$WANT_PACKAGE" "$VERSION_CODE" "$VERSION_NAME" "$SIZE" "$SHA" "$SIGNER" <<'PY'
import json
import sys
path, brand, package, code, name, size, sha, signer = sys.argv[1:]
row = {
    "brand": brand,
    "package": package,
    "versionCode": int(code or 0),
    "versionName": name,
    "sizeBytes": int(size),
    "sha256": sha,
    "debugSigned": True,
}
if signer:
    row["signerSha256"] = signer
with open(path, "w", encoding="utf8") as f:
    json.dump(row, f, indent=2)
    f.write("\n")
PY
printf 'staged %s/downloads/%s-debug.apk (%s bytes, sha256 %s)\n' "$DIST" "$BRAND" "$SIZE" "$SHA"
