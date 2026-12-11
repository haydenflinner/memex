#!/bin/sh
# Cable a physical phone into this worktree's devnet.
#
# adb reverse carries the two TCP doors the Android shell needs:
# vite's library.json and the devnet relay websocket. The keeper itself
# speaks QUIC; its ticket also carries LAN direct addresses, so a phone
# on the same network may upgrade to direct UDP, but it does not have
# to. Usage:
#   sh host/android/phone-devnet.sh [library-url]
# Default: this worktree's devnet at 127.0.0.1:5199.

set -eu

LIB="${1:-http://127.0.0.1:5199/library.json}"
ADB="${ADB:-adb}"

command -v "$ADB" >/dev/null 2>&1 || { echo "phone-devnet: adb not found" >&2; exit 1; }

python3 - "$LIB" <<'PY' >/tmp/nina-phone-devnet.$$
import json, sys, urllib.parse, urllib.request
lib = sys.argv[1]
u = urllib.parse.urlparse(lib)
if not u.port:
    raise SystemExit(f"phone-devnet: library URL needs an explicit port: {lib}")
try:
    data = json.load(urllib.request.urlopen(lib, timeout=4))
except Exception as e:
    raise SystemExit(f"phone-devnet: cannot read {lib}: {e}\nstart the devnet first: cd host/web && npm run dev -- --host")
relay = data.get("relay") or ""
r = urllib.parse.urlparse(relay)
if not r.port:
    raise SystemExit(f"phone-devnet: {lib} has no relay URL with a port: {relay!r}")
print(u.port, r.port)
PY
read VPORT RPORT < /tmp/nina-phone-devnet.$$
rm -f /tmp/nina-phone-devnet.$$

echo "phone-devnet: reverse tcp:$VPORT (library) and tcp:$RPORT (relay)"
"$ADB" reverse "tcp:$VPORT" "tcp:$VPORT"
"$ADB" reverse "tcp:$RPORT" "tcp:$RPORT"

# Persist the library choice in the shell and open it. Loopback is right
# on the phone because the reverse sockets above terminate on the host.
"$ADB" shell am start -n family.nina.app/.MainActivity --es library "http://127.0.0.1:$VPORT/library.json" >/dev/null

echo "phone-devnet: Nina is using http://127.0.0.1:$VPORT/library.json through adb reverse"
echo "phone-devnet: remove the forwards with: adb reverse --remove tcp:$VPORT; adb reverse --remove tcp:$RPORT"
