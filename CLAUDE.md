# Lina is the lingua franca

## Start here: hosted app vs. host builds

- **Build pages, apps, tools, or games *in* Memex (default):** Audit the repo first if you want to check trust, then open **`https://app.vannevar.tech/`**, create a user, and build or playtest on a private page. Share a `#t=link...` write link for multiplayer with a friend or second browser, and export `.memex` back to git when ready. **Do not compile Rust, WASM, Vite, or a local keeper just to write or test a `.memex` page.** For MCP edits against a live `https://app.vannevar.tech/?agent` tab, follow [vannevar/skill/SKILL.md](vannevar/skill/SKILL.md). That path uses one `literate-agent-mcp` binary and zero WASM, Vite, or keeper builds.
- **Change the Memex host or compiler itself (Rust, WASM, Svelte, Lina):** Only then follow [docs/building.memex](docs/building.memex) (`./setup-worktree.sh`, `tools/doctor`, local or remote builds).

Read [AGENTS.md](AGENTS.md) before you edit. The same rules apply to Claude.

Read the [capabilities map](docs/capabilities.memex) before you design or propose a new language, GPU, std or host capability. Build on the primitives it lists. Do not make a second copy of one.

For scripts, import `std::cli`. Declare defaults and tags such as `@help("Input file")` and `@positional` on `struct Args`. Bind `cli::parse_or_exit` to that type for automatic `--help` and `--help-json`. Use `let back: Args = cli::parse(cli::to_args(cfg))!` to test a pipeline. See [command lines](docs/features/tyro-cli-reflection.memex).

For in-process pipelines, import `std::vm`. Use `vm::run_source` for text or `vm::run_file` with caller permission `FsRead`. Inspect `RunOutcome.ok` and `diagnostics`. Pass output to the next stage through `RunOpts.stdin`. A child starts without host access and can receive only a subset of its parent's permissions. See [the example](docs/features/in-vm-child-dispatch.memex).

For games and data pipelines, see [std::ecs](docs/features/ecs-runtime-schedule.memex). Build a `Schedule` from pure functions. Use an `inout` parameter only when a system edits a value in place. Compile the schedule once per configuration. Each step returns a new world and a run report.

Keep apps, lessons, and docs in `.memex` pages. Write all new logic, scripts, tools, probes, and tests in Lina. Use `.lina` kits for shared code and `host/web/memex/*.lina` with `tsgen` for browser modules. Ratchet 7 (`no-new-js-ts`) forbids new hand-written JavaScript and TypeScript. Never track `.gen.*` files or generated shims.

Use `tools/memex` for repo tasks and `tools/lina` for standalone Lina. Use `tools/build-lock` for heavy work. Never pass `--no-lock`.

All Lina subcommands accept `--json`. Use `tools/lina check --json` for diagnostics and `tools/lina run --json` to stream JSONL with print templates and typed values.

## Zero Sentinels / Fix the Platform Upstream

- Never smuggle invalid or error states inside a valid type (`Child { id = -1 }`, `Plan { error, ticket: "" }`, mutable `err = ""` side-channels, `Value::Null` error smuggling, or lossy-UTF8 base64 workarounds).
- Propagate failures explicitly via `T!`, error atoms, `T?`, or typed `enum` results.
- When the language, stdlib, or host API forces a sentinel or DOM workaround, fix the upstream API instead of shipping a local hack.

## Real-Data Visual & Functional QA

- Never certify a UI using only a synthetic preview or sandbox thread.
- Always verify behavior and layout against real live data (multi-turn transcripts, real tables, real code blocks) and inspect owner screenshots when available.
