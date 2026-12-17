# Vannevar Memex

Vannevar Memex is a local-first, live-evaluated programmable canvas for code, prose, data, and ink — powered by [Lina](https://github.com/haydenflinner/lina).

- **Website:** [vannevar.tech](https://vannevar.tech)
- **Live app:** [app.vannevar.tech](https://app.vannevar.tech)
- **Language:** [haydenflinner/lina](https://github.com/haydenflinner/lina)
- **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) (0 AGPL)

## Two ways to start

- **Build pages, apps, tools, or games *in* Memex (default for users and external agents):** Audit this repository first if you want to check how it works. Then open [https://app.vannevar.tech/](https://app.vannevar.tech/), create a user, and build or playtest on a private page. Share a `#t=link...` write link to playtest multiplayer with a friend or a second browser, and export `.memex` back to git when ready. **Do not compile Rust, WASM, Vite, or a local keeper just to write or test a `.memex` page.** For MCP-driven agent edits against a live `https://app.vannevar.tech/?agent` tab, follow [vannevar/skill/SKILL.md](vannevar/skill/SKILL.md), which needs only one `literate-agent-mcp` binary and zero WASM, Vite, or keeper builds.
- **Change the Memex host or compiler itself (Rust, WASM, Svelte, Lina):** Only then follow [docs/building.memex](docs/building.memex) (`./setup-worktree.sh`, `tools/doctor`, and local or remote builds).

## How it works

A **page** (`.memex`) is an infinite canvas combining Typst prose, data tables, ink drawings, and live Lina code cells.

- **Local-first storage:** A [Loro](https://loro.dev/) CRDT stores every page locally in the browser and merges concurrent edits. Shared pages relay sealed updates through a keeper.
- **Live evaluation:** Code cells assemble into a statically typed [Lina](https://github.com/haydenflinner/lina) program evaluated in WebAssembly (`host/wasm`, `host/eval`).
- **Paint engine:** WebGPU/WebGL2 and native painting (`host/web/memex/paint`, `host/paint-core`) built on shared Shokado/Bento shaders (`MIT OR Apache-2.0`).
- **Ejection:** Pages can eject to standalone static sites (`vannevar/`) or TypeScript/Svelte modules (`host/tsgen`).
- **Agent-native:** Edit and verify live pages from the CLI (`tools/memex`, `tools/lina`), headless client (`host/thin`), or MCP (`host/agent-mcp`).

## Quickstart

Try it directly in a WebGPU browser at [app.vannevar.tech](https://app.vannevar.tech): create a user, open a private page, share a `#t=link...` write link for multiplayer playtesting, and export `.memex` back to git when ready.

### Build from source (host contributors)

Follow [docs/building.memex](docs/building.memex) only when changing the Rust host, WASM runtime, Svelte app, or Lina compiler:

```sh
git clone --recurse-submodules https://github.com/haydenflinner/memex.git
cd memex
./setup-worktree.sh
cargo build --manifest-path lina/Cargo.toml -p lina-cli
```

Save a page as `first.memex`:

````text
= My first page

The answer is #m.answer.

```lina
let answer = 6 * 7
check answer == 42
```
````

Run live checks from the terminal:

```sh
tools/memex page check first.memex
tools/memex page typeset first.memex --card 0
tools/lina run path/to/script.lina
```

## Repository layout

- `lina/` — [Lina](https://github.com/haydenflinner/lina) compiler, type checker, VM, and standard library (git submodule)
- `host/` — Rust evaluator (`eval`), CRDT page model (`page`), WASM bindings (`wasm`), native paint engine (`paint-core`), `tsgen`, keeper, headless client, and Svelte web app (`host/web`)
- `vannevar/` — The [vannevar.tech](https://vannevar.tech) Astro site, ejected from `.memex` pages
- `tools/` — Pure-Lina task runner (`tools/memex`), content-addressed build graph (`tools/build-graph.lina`), and developer tools (`tools/memex-*`)
- `spec/` — Formal specification chapters (`spec/chapters/*.memex`)
- `docs/` — Architecture, build guides, and feature inventory (`docs/features/000-index.memex`)

## Credits and License

Dual-licensed under your choice of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) (see [LICENSE](LICENSE)).

Lina began as a fork of [Mimas](https://github.com/imlazyeye/mimas) ([mim.as](https://mim.as)) by Gabe Weiner (`MIT OR Apache-2.0`). Vannevar Memex also builds on [Loro](https://loro.dev/), [Typst](https://typst.app/), [Polars](https://pola.rs/), [Shokado and Bento](https://github.com/shokado/shokado), migration ideas from [Django](https://www.djangoproject.com/) (BSD-3-Clause), ideas from [Plan 9 from Bell Labs](https://9p.io/plan9/), and open-source libraries listed in [Credits](host/web/lessons/credits.memex) and [License inventory](docs/open-source/LICENCES.memex).
