#!/usr/bin/env bash
# loop.sh VERB [leaf ...]
#
# Run `sync.mjs VERB` (push, pull, check or links) one leaf at a time.
# Before each leaf, reload the tab when its renderer holds more than
# $MAXMB MB: opening the ledger page adds about 2 GB, and earlyoom
# stops a big Chrome under memory pressure. The tab is the one that
# scripts/tab.lina serves; its API answers on $LIVE.
#
#   scripts/loop.sh push                 # every leaf
#   scripts/loop.sh pull ledger room     # some leaves
#   BRIDGE=4471 LIVE=7471 MAXMB=2500 scripts/loop.sh check
#
# It stops, with the leaves still to do, when the tab goes away.
set -u
VERB=${1:?usage: loop.sh push|pull|check|links [leaf ...]}
shift
HERE=$(cd "$(dirname "$0")" && pwd)
HB=$(dirname "$HERE")
BRIDGE=${BRIDGE:-4471}
LIVE=${LIVE:-7471}
MAXMB=${MAXMB:-2500}
if [ $# -gt 0 ]; then LEAVES="$*"; else LEAVES=$(cd "$HB/pages" && ls -d */ | tr -d / | sort | tr '\n' ' '); fi

renderer_mb() {
    curl -s -m 20 "localhost:$LIVE/mem" | python3 -c 'import json,sys; print(json.load(sys.stdin)["mb"])' 2>/dev/null || echo 0
}
attached() {
    curl -s -m 5 "127.0.0.1:$BRIDGE/agent/health" | python3 -c 'import json,sys; j=json.load(sys.stdin); print(1 if j["connected"] and (j["pollAgeMs"] or 99999) < 3000 else 0)' 2>/dev/null
}
# Open the app again in a new renderer process: a plain reload keeps the
# process, and its footprint stays high for minutes.
reload() {
    curl -s -m 330 "localhost:$LIVE/fresh" >/dev/null
    # The app dials the bridge only once it has booted. Wait for that: a
    # status op would need a key for the whole account, and a keycard
    # scoped to the book is refused at once.
    for _ in $(seq 1 120); do
        [ "$(attached)" = 1 ] && return 0
        sleep 0.5
    done
}

LINA=${LINA:-$([ -x "$HB/../tools/lina" ] && echo "$HB/../tools/lina" || echo lina)}
fail=0
cd "$HB" || exit 2
for leaf in $LEAVES; do
    mb=$(renderer_mb)
    if [ "${mb:-0}" -gt "$MAXMB" ]; then
        echo "{\"reload\": \"renderer at ${mb} MB\"}"
        reload
    fi
    "$LINA" run scripts/sync.lina -- "$VERB" "$leaf" --bridge "$BRIDGE" || fail=1
    if [ "$(attached)" != 1 ] && ! curl -s -m 5 "127.0.0.1:$BRIDGE/agent/health" | grep -q '"connected":true'; then
        echo "{\"stopped\": \"the tab is gone after $leaf: restart scripts/tab.lina with the same --profile, then run the leaves from $leaf on\"}"
        exit 1
    fi
done
exit $fail
