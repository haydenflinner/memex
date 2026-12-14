#!/usr/bin/env bash
# pass.sh: one pass of the loop over the vannevar book.
#
# It pushes every leaf that `sync.mjs stale` names, checks every leaf,
# pulls (every leaf, or only the stale ones), then runs `links` and
# `stale` and builds the site. It needs the bridge and scripts/tab.lina
# (see tab.lina's header). Each step prints JSON lines.
#
#   scripts/pass.sh                          # push the stale leaves, pull every leaf
#   PULL=stale scripts/pass.sh               # pull only the stale leaves
#   NEW="shed log" scripts/pass.sh           # leaves that are not built-in pages in this tab's store
#
# A leaf goes in NEW when the app does not ship it yet, or when this
# store made it with `push --new` before the app shipped it. The pass
# compares the tab's page list before and after the pushes and prints
# every page that was added or removed.
#
# The pass stops when a push or a pull fails. A failed check is
# reported and the pass goes on, so the pull still records the check
# results in env.json.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
HB=$(dirname "$HERE")
BRIDGE=${BRIDGE:-4471}
LIVE=${LIVE:-7471}
NEW=${NEW:-}
PULL=${PULL:-all}
export BRIDGE LIVE
cd "$HB" || exit 2
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
is_new() { case " $NEW " in *" $1 "*) return 0 ;; esac; return 1; }
snapshot() { curl -s -m 30 "localhost:$LIVE/eval" -d 'JSON.stringify(__lit.pages.map(p => [p.id, p.name]))' | python3 -c 'import json,sys; print(json.load(sys.stdin)["value"])' > "$1"; }

LINA=${LINA:-$([ -x "$HB/../tools/lina" ] && echo "$HB/../tools/lina" || echo lina)}
ALL=$(cd pages && ls -d */ | tr -d / | sort | tr '\n' ' ')
STALE=$("$LINA" run scripts/sync.lina -- stale 2>/dev/null | python3 -c '
import json, sys
for l in sys.stdin:
    j = json.loads(l)
    if not j.get("fresh"):
        print("vannevar" if j["page"] == "guide/vannevar" else j["page"].split("/")[-1])' | tr '\n' ' ')
echo "{\"stale\": \"$STALE\", \"new\": \"$NEW\"}"

snapshot "$TMP/before.json"
# 1. push the stale built-in leaves one at a time (the ledger first, on a fresh tab), then the new leaves
OLD=""; for l in $STALE; do is_new "$l" || OLD="$OLD $l"; done
ORDERED=$( (echo "$OLD" | tr ' ' '\n' | grep -x ledger; echo "$OLD" | tr ' ' '\n' | grep -v -x ledger) | grep . | tr '\n' ' ')
if [ -n "${ORDERED// /}" ]; then "$HERE/loop.sh" push $ORDERED || { echo '{"pass": "stopped at push"}'; exit 1; }; fi
for l in $NEW; do "$LINA" run scripts/sync.lina -- push --new "$l" --bridge "$BRIDGE" || { echo "{\"pass\": \"stopped at push --new $l\"}"; exit 1; }; done
snapshot "$TMP/after.json"
python3 - "$TMP/before.json" "$TMP/after.json" <<'EOF'
import json, sys
a = dict(json.load(open(sys.argv[1])))
b = dict(json.load(open(sys.argv[2])))
print(json.dumps({"pages_before": len(a), "pages_after": len(b),
                  "added": [[i, n] for i, n in b.items() if i not in a],
                  "gone": [[i, n] for i, n in a.items() if i not in b]}))
EOF
# 2. check every leaf (push checked the stale ones; this covers them all)
CHECKFAIL=0
BUILT=""; for l in $ALL; do is_new "$l" || BUILT="$BUILT $l"; done
"$HERE/loop.sh" check $BUILT || CHECKFAIL=1
for l in $NEW; do "$LINA" run scripts/sync.lina -- check --new "$l" --bridge "$BRIDGE" || CHECKFAIL=1; done
# 3. pull every leaf (or only the stale ones): .loro, card files, env.json
PULLED="$BUILT"; [ "$PULL" = stale ] && PULLED="$OLD"
if [ -n "${PULLED// /}" ]; then "$HERE/loop.sh" pull $PULLED || { echo '{"pass": "stopped at pull"}'; exit 1; }; fi
for l in $NEW; do "$LINA" run scripts/sync.lina -- pull --new "$l" --bridge "$BRIDGE" || { echo "{\"pass\": \"stopped at pull --new $l\"}"; exit 1; }; done
# 4. links and stale, then the site
"$LINA" run scripts/sync.lina -- links --bridge "$BRIDGE"; LINKS=$?
"$LINA" run scripts/sync.lina -- stale; STALEX=$?
npm run eject 2>&1 | tail -1; EJECT=${PIPESTATUS[0]}
npm run build 2>&1 | tail -2; BUILD=${PIPESTATUS[0]}
echo "{\"pass\": \"done\", \"checks_failed\": $CHECKFAIL, \"links_exit\": $LINKS, \"stale_exit\": $STALEX, \"eject_exit\": $EJECT, \"build_exit\": $BUILD}"
