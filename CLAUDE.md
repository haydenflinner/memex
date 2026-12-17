# Lina is the lingua franca

Read [AGENTS.md](AGENTS.md) before you edit. The same rules apply to Claude.

Read the [capabilities map](docs/capabilities.memex) before you design or propose a new language, GPU, std or host capability. Build on the primitives it lists. Do not make a second copy of one.

Keep apps, lessons, and docs in `.memex` pages. Write all new logic, scripts, tools, probes, and tests in Lina. Use `.lina` kits for shared code and `host/web/memex/*.lina` with `tsgen` for browser modules. Ratchet 7 (`no-new-js-ts`) forbids new hand-written JavaScript and TypeScript. Never track `.gen.*` files or generated shims.

Use `tools/memex` for repo tasks and `tools/lina` for standalone Lina. Always use `tools/build-lock` for heavy work. Never pass `--no-lock`.

All Lina subcommands accept `--json`. Use `tools/lina check --json` for diagnostics and `tools/lina run --json` to stream JSONL with print templates and typed values.
