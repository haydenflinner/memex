#!/bin/sh
# Thin compatibility shim; canonical tool is `tools/memex spec` (tools/memex-spec/spec-tool.lina).
exec "$(cd "$(dirname "$0")/.." && pwd)/tools/memex" --no-lock spec "$@"
