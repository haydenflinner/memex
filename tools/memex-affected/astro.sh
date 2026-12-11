#!/bin/sh
# Build or check one Astro site for the memex build graph.
#
#   sh ../tools/memex-affected/astro.sh build       (run from vannevar/ or site/)
#   sh ../tools/memex-affected/astro.sh linkcheck   (vannevar/ only; builds dist/ if absent)
#
# The vannevar-build, vannevar-linkcheck and site-build rows in
# tools/memex-cli.memex call it. It installs node_modules with `npm ci` the
# first time, and again when package-lock.json is newer than the install.
set -e
step=${1:?usage: astro.sh build|linkcheck}
if [ ! -d node_modules ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
    npm ci --no-audit --no-fund
fi
case "$step" in
    build)
        npm run build
        ;;
    linkcheck)
        [ -f dist/index.html ] || npm run build
        node scripts/linkcheck.mjs --offline
        ;;
    *)
        echo "astro.sh: unknown step '$step'" >&2
        exit 2
        ;;
esac
