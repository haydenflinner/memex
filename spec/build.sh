#!/bin/sh
# Thin compatibility shim; canonical tool is `tools/memex spec` (tools/memex-spec/spec-tool.lina).
# The task runner takes the build lock for the PDF build (`spec` is a locked
# task) and skips it for `spec trace` and `spec check`. Inside a held lock it
# runs at once (build-lock is re-entrant), so this shim never skips the lock.
# r[impl build.lane-pool.locked]
exec "$(cd "$(dirname "$0")/.." && pwd)/tools/memex" spec "$@"
