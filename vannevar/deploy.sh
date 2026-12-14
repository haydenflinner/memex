#!/usr/bin/env bash

# Deploy script for vannevar.tech.
# Builds the Astro site (npm run build, ./dist) into ./deploy/.
#
#   ./deploy.sh          assemble ./deploy only
#   ./deploy.sh stage    staging.vannevar.tech  (wrangler deploy --env staging)
#   ./deploy.sh promote  vannevar.tech          (wrangler deploy)
#   NO_CI=1 ./deploy.sh  assemble with the node_modules you have
#
# The site's words and tables come from src/data/book.json, which
# `npm run eject` writes from the Nina pages in ./pages. This script
# does not run the eject: publish what was reviewed.
#
# Network: `npm ci` reads the npm registry (or its cache), and only
# stage and promote talk to Cloudflare. NO_CI=1 skips `npm ci`, so an
# assemble then stays on this machine. The checks before the copy are
# local too: the files Cloudflare reads must be in dist/, and every
# internal link, fragment and app page name must resolve
# (`scripts/linkcheck.mjs --offline`), and every page must pass
# `scripts/pagecheck.mjs` (lang, one h1, alt text, main, skip link).
# Promote also runs `linkcheck.mjs --deployed`: no app link may name a
# page the deployed app does not have. Stage runs it and only reports.
# Before the build, `scripts/sync.mjs stale` must find every page's
# env.json newer than its cards.

set -e

MODE="${1:-assemble}"
case "$MODE" in
  assemble|stage|promote) ;;
  *) echo "usage: ./deploy.sh [assemble|stage|promote]"; exit 1 ;;
esac

if [ "$MODE" = promote ]; then
  ../tools/lina run scripts/guestbook.lina -- env
fi

rm -rf ./deploy
mkdir -p ./deploy

if [ -z "$NO_CI" ]; then npm ci --silent; fi
# The counts and check results the site prints come from env.json, which
# Nina wrote at the last pull. A page whose cards changed after that pull
# would print stale numbers, so the deploy stops (sync.lina stale exits 1
# and names the page). Run the Nina loop, then eject, then deploy.
../tools/lina run scripts/sync.lina -- stale >/dev/null || { ../tools/lina run scripts/sync.lina -- stale | grep '"fresh":false'; echo "a page changed after its last Nina pull: push and pull it first"; exit 1; }
npm run build
if [ "$MODE" = promote ]; then
  ../tools/lina run scripts/guestbook.lina -- built
fi

# Cloudflare reads _headers and serves 404.html for an unknown address
# (wrangler.jsonc), and crawlers read robots.txt and the sitemap.
for f in _headers 404.html robots.txt sitemap-index.xml site.webmanifest; do
  [ -f "./dist/$f" ] || { echo "dist/$f is missing"; exit 1; }
done
node scripts/linkcheck.mjs --offline
../tools/lina run scripts/pagecheck.lina
# A page that goes out to the world must not link to an app page that
# the deployed app does not serve yet. Promote needs the network, so it
# also reads the deployed app and fails on such a link. Stage runs the
# same check but only reports it: staging is where the site is reviewed
# before the app at APP is deployed.
case "$MODE" in
  promote) node scripts/linkcheck.mjs --deployed ;;
  stage) node scripts/linkcheck.mjs --deployed || echo "staging: some app links do not work yet (see above); promote will refuse them" ;;
esac

cp -R ./dist/. ./deploy/
find ./deploy -name '.DS_Store' -delete

case "$MODE" in
  stage)
    echo "Publishing to staging.vannevar.tech (vannevar-tech-staging)"
    npx wrangler deploy --env staging
    ;;
  promote)
    echo "Publishing to vannevar.tech (vannevar-tech)"
    npx wrangler deploy
    ;;
esac

echo "Assembled ./deploy:"
du -sh ./deploy
