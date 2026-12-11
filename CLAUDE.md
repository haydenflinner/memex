# CLAUDE.md

## Lina is the lingua franca

> **Lina is the lingua franca of this repo.** Write ALL new scripts, tools, tests, E2E checks, probes, and app logic in **Lina (`.lina` / `.memex`)**. NEVER write new `.js`, `.mjs`, `.cjs`, or `.ts` scripts or tests (use `tools/lib/cdp.lina` for Chrome E2E, `#[test]`/`check` in `.lina` for unit tests, and `host/web/memex/*.lina` + `tsgen` for browser code).

- Browser E2E: include the driver with a path relative to your suite, `use "drive";` from `host/web/e2e/` (it includes `tools/lib/cdp.lina`), and run the suite with `tools/lina run host/web/e2e/<suite>.lina`. `host/web/e2e/boot_smoke.lina` is the worked example; `host/web/e2e/cdp_selftest.lina` runs the whole stack with no Node.js at all. The stack is `std::ws` (CDP over WebSocket), `std::http::serve_dir` (fixture server), `std::process` and `std::parse`.
- `lina run` and `lina check` resolve `use "./path";` to a file relative to the including file (`spec lina.use.file`), so a script shares a library without a splice.
- tracey reads `// r[verify id]` in `.lina` files through `spec/build/generated-lina/` (`tools/memex spec extract` stages it), so a test that moves from `.js` to `.lina` keeps its spec coverage.
- Ratchet 7 (`no-new-js-ts`, `tools/memex bg ratchets`, also run by `tools/memex self-check` and `tools/memex bg test`) fails on any hand-written `.js`/`.mjs`/`.cjs`/`.ts`/`.tsx` file that is not in `tools/js-ts-ceiling.txt`. The ceiling only shrinks: delete or port a file, then run `tools/memex bg ratchets --tighten-js-ts`. Never add a line to it by hand. `.d.ts`, `vendor/`, `*stub-pkg/` and 2-line `// Generated from Nina` shims do not count.
- A missing Lina feature is a reason to add it to Lina (`lina/crates/library`), not to fall back to JS.

Everything else an agent needs is in [AGENTS.md](AGENTS.md): read it before you start. Its rules apply to Claude sessions exactly as written there.
