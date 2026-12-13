# CLAUDE.md

## Lina is the lingua franca

> **Write all new scripts, tools, tests, E2E checks, probes, and app logic in Lina (`.lina` or `.memex`).** Never write new `.js`, `.mjs`, `.cjs`, `.ts`, or `.tsx` files. Use `tools/lib/cdp.lina` for Chrome E2E, `#[test]` or `check` in `.lina` for unit tests, and `host/web/memex/*.lina` plus `tsgen` for browser code.

- Browser E2E: include the Chrome DevTools helper with `use "drive";` from `host/web/e2e/` (wrapping `tools/lib/cdp.lina`), and run suites with `tools/lina run host/web/e2e/<suite>.lina`. Worked examples: [boot_smoke.lina](host/web/e2e/boot_smoke.lina) and [cdp_selftest.lina](host/web/e2e/cdp_selftest.lina) (built on `std::ws`, `std::http::serve_dir`, `std::process`, and `std::parse`, with no Node.js).
- Relative imports: `lina run` and `lina check` resolve `use "./path";` relative to the including file (`spec lina.use.file`), so scripts share libraries without splicing.
- Spec tracing: `tools/memex spec extract` stages `// r[verify id]` markers from `.lina` files into `spec/build/generated-lina/` so ported tests keep tracey coverage.
- Ratchet 7 (`no-new-js-ts`, run by `tools/memex bg ratchets`, `tools/memex self-check`, and `tools/memex bg test`): fails on any hand-written `.js`, `.mjs`, `.cjs`, `.ts`, or `.tsx` file not listed in [tools/js-ts-ceiling.txt](tools/js-ts-ceiling.txt). The ceiling only shrinks via `tools/memex bg ratchets --tighten-js-ts`. Never add a line by hand. `.d.ts`, `vendor/`, `*stub-pkg/`, and 2-line `// Generated from Nina` shims are exempt.
- Missing Lina feature: add it to `lina/crates/library` instead of falling back to JS or TS.

Everything else an agent needs is in [AGENTS.md](AGENTS.md): read it before you start. Its rules apply to Claude sessions exactly as written there.
