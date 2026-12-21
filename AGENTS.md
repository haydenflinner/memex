# Lina is the lingua franca

## Start here: hosted app vs. host builds

- **Build pages, apps, tools, or games *in* Memex (default for users and external agents):** Audit the repo first if you want to check trust, then open **`https://app.vannevar.tech/`**, create a user, and build or playtest on a private page. Share a `#t=link...` write link to playtest multiplayer with a friend or a second browser, and export `.memex` back to git when ready. **Do not compile Rust, WASM, Vite, or a local keeper just to write or test a `.memex` page.** For MCP-driven agent edits against a live `https://app.vannevar.tech/?agent` tab, follow [vannevar/skill/SKILL.md](vannevar/skill/SKILL.md). That path uses one `literate-agent-mcp` binary with zero WASM, Vite, or keeper builds.
- **Change the Memex host or compiler itself (Rust, WASM, Svelte, Lina):** Only then follow [docs/building.memex](docs/building.memex) (`./setup-worktree.sh`, `tools/doctor`, and local or remote builds).

A `.memex` page is the unit of work for apps, lessons, and docs. Keep the data, code, checks, and explanation together. Put reusable code in `.lina` kits. Write all new scripts, tools, probes, tests, browser checks, and app logic in Lina. If a library feature is missing, add it in `lina/crates/library`.

Read the [capabilities map](docs/capabilities.memex) before you design or propose a new language, GPU, std or host capability. Build on the primitives it lists. Do not make a second copy of one.

Ratchet 7 (`no-new-js-ts`) forbids new hand-written `.js`, `.mjs`, `.cjs`, `.ts`, and `.tsx` files. Never add to the [ceiling](tools/js-ts-ceiling.txt). After a port or deletion, run `tools/memex bg ratchets --tighten-js-ts`. Check all ratchets with `tools/memex bg ratchets`.

## Run a child program

Import `std::vm` for an in-process pipeline. Call `vm::run_source(source)` or `vm::run_file(path, opts)`. The caller needs `FsRead` to load a file. Each child starts with no host access and can request only permissions its caller holds.

Check `RunOutcome.ok` before you pass `stdout` to the next stage as `RunOpts.stdin`. See [the pipeline recipe](docs/features/in-vm-child-dispatch.memex).

## Write a page

Find a nearby example in [lessons](host/web/lessons). Search by type with `tools/memex corpus query --involving TypeName` or by topic with `tools/memex corpus query --topic 'search words'`.

Write Typst prose outside fences. Start each fence at the left margin and name the card kind. Put the table name on the first line of a `data` card, then the CSV header and rows.

````text
= Orchard harvest

```data
harvest
fruit,count
apple,3
pear,5
```

```lina
struct Batch { fruit: str, count: int }
fn total(rows: [Batch]) -> int { rows.map(|r| r.count).sum() }
let batches: [Batch] = data("harvest")!.rows()!
let value = total(batches)

check total([]) == 0
check {
    let sample = Batch { fruit = "plum", count = 2 }
    total([sample])
} == 2
check value == 8
```

We picked #m.value pieces of fruit.
````

- The page joins code cards in reading order, top to bottom and then left to right. Omit `main`. A top-level `let` sees earlier bindings. If you move a card, check the result.
- A hole like `#m.value` reads a top-level `let` or `const`. Compute in Lina. In Typst code, use `m.value`. Use `[[page|label]]` to link another page.
- Each `check` takes one expression. Put checks beside the rule they prove. Use a block for local setup and compare the result. Use `≈` for computed floats.
- Import a host module with `use game;` and a kit with `use "game-kit";`. Declare dependencies where you use them. Check the kit alone and in its caller. A course that imports `game-kit` first can hide a missing `game_loop` in [surf3d-kit](host/web/lessons/games/surf3d-kit.lina).

Inspect the program the browser gets with `tools/memex page source FILE.memex`. Run `tools/memex page check FILE.memex`. Use `page env` for bindings, `page typeset` for prose, and `page live` for scene counts, each with the same runner and file.

## Write Lina

Use `use std::ecs::*;` to schedule ordinary functions. Return updated components or resources by default. Use `x: inout T` or `x: inout Res<T>` when a system edits a value in place. Return `Cmd` values for structural changes. Order writers with `.after(fn_name)` and check `plan.waves()`. Keep the world from `plan.step(world).world`, or call `world.run(plan)`. Components hold native values, units included. See [runtime schedules](docs/features/ecs-runtime-schedule.memex).

```lina
struct Goal { ids: [int], kinds: [str] }
fn goal(ids: [int], kinds: [str]) -> Goal { Goal { ids, kinds } }
fn even_squares(xs: [int]) -> [int] {
    for x in xs if x mod 2 == 0 collect x * x
}
check even_squares([1, 2, 3, 4]) == [4, 16]
```

- Declare parameter and result types. The last expression returns the value. Use `let` for a reassignable binding. Write `:` for field types, `=` for field values, and shorthand for matching names.
- Use `map`, `filter`, `any`, `all`, or a comprehension for collections. Use `0..n` to stop before `n`. Division gives a float. Use `mod` for the remainder.
- `T?` can be `null`. Supply a default with `??`. A function returning `T!` can raise. Use `!` to surface a failure at the call site or `?` to propagate it from a fallible function.
- Give dimensions explicitly, as in `3.0px` or `v * 1.0px`. Strip the unit with `q.to(1px)`. Keep `px↔` and `px↕` in a tuple `(x, y)`. Lists need one dimension. The origin is top left. Write displacements as `50.0px↑` or `50.0px↓`.
- In standalone files, `use "./path";` resolves beside the importing file. Use `tools/lina check FILE.lina` and `tools/lina run FILE.lina`. Write `@test` or `check` for unit tests.

### Pipe Lina output

Keep normal `print` calls for people. Use `tools/lina check --json FILE.lina` for compiler errors, contract failures and warnings. All commands accept `--json` or `--format json`. This covers `build`, `fmt`, `hash`, `link` and `cpp`.

`tools/lina run --json FILE.lina`, `tools/lina -e CODE --json` and `tools/lina run - --json` stream JSONL. For `name = "tom"`, `print(f"hello {name}")` emits `{"kind":"print","template":"hello {name}","values":["tom"],"exprs":["name"],"text":"hello tom"}`. Read the `check` records and the final `result` to see if the run passed.

See the [recipes](docs/lina-agent-recipes.memex) and [authoring reference](docs/lina-memex-reference.memex). Record [language traps](docs/lina-papercuts.memex) and fix small ones in `lina/`.

## Write a command-line tool

Use `std::cli` with a typed `struct Args`. Put defaults and trailing tags such as `@short("o")`, `@help("Output file")` and `@positional` on its fields. Use `let cfg: Args = cli::parse_or_exit("tool", "Read files", sys::args())` in a script. It handles `--help` and `--help-json`. In a pipeline, pass `cli::to_args(cfg)` to `cli::parse` and check the result against `cfg`. See [the command-line recipe](docs/features/tyro-cli-reflection.memex).

## Extend the browser

- Implement `ui::Face` and return `ui::View<Self>` with typed handlers as in [Counter](host/web/lessons/7guis/01-counter.memex). Bind the model with `let`. Add `@card(kitdemo)` for a reusable fence as in [money kit](host/web/lessons/money-kit.memex).
- For a shared host adapter, use `qiRegister(kind, IID, impl)` in [cardqi](host/web/memex/cardqi.lina). Ask `queryInterface(kind, IID)` for each capability. Page declarations win. Keep interface IDs immutable. Avoid branches on kind in `App.svelte`.
- Write browser modules in `host/web/memex/*.lina`. For generated rules, join lists with `[a, b].flatten()` as in [terms](host/web/rules/terms.lina). TypeScript `+` can turn arrays into strings.
- Run `tools/memex tsgen` then `tools/memex tsgen check`. Never track `.gen.*`, generated import shims, or `host/web/src/.gitignore` (ratchet 6).
- In `host/web/e2e/`, write `use "drive";`. Follow [boot_smoke](host/web/e2e/boot_smoke.lina). Use real input (`click_query`, `press`, `type_keys`), never DOM `.click()` or `dispatchEvent`. After a redirect, wait for the destination document before you measure. List whole-page suites in [the nightly list](tools/showcase-list.txt).

## Run and ship

- Keep one worktree and Cargo target per agent. Run `./setup-worktree.sh` in a fresh checkout and `tools/doctor` before each session. Use `tools/memex dev` for your devnet. Stop it when done.
- Use `tools/memex` for repo tasks, checks, and lint. Never bypass it with raw Node, npm, or Python. Find commands with `tools/memex find WORDS` or `tools/memex help TASK`.
- Put new tools in `tools/memex-<topic>/`. Register `memex_tasks` and add `build_targets` for pages and suites in [the catalog](tools/memex-cli.memex). Map `unmapped` paths to targets or `affected_fallbacks`.
- Run builds and browser suites locally with `tools/memex`. Use `tools/memex spec` for the specification. Use `tools/build-lock` for heavy jobs. Never pass `--no-lock`. Work through queue waits.
- Run `tools/memex test --affected` for the diff. Add `--include-e2e` for UI, sync, or web host edits.
- Before each checkpoint commit, run `git status`, `git diff`, and `git log` in parallel. Check for secrets. Use a short heredoc message explaining why.
- Rebase with `git pull --rebase origin master` and push with `git push origin HEAD:master`. Never force-push to master or main.

## Record the work

- Track unfinished work in [todo.memex](host/web/lessons/todo.memex) in the same change. Set `state` to `doing` while active. On completion, remove the row and write a `.memex` devlog. Run `tools/memex todo`.
- Document user changes in plain-slug `docs/features/*.memex` chapters (no numeric prefixes; [the index](docs/features/index.memex) auto-derives its sections list). Add Markdown docs only on request.
- Follow [spec/README.memex](spec/README.memex). Read `tools/memex tracey ID` first. Pair `// r[impl ID]` with `// r[verify ID]`. Record disagreements with `#drift[..]` and corrections with `#resolved[..]`.
- Apply [STE80](.claude/skills/ste80-humanizer/SKILL.md) and [site copy rules](vannevar/AGENTS.md). Cut prompt echoes, task IDs, disclaimers, and repeated UI labels. Protect code and strings during prose edits. Run `tools/memex ste FILE`.

## Zero Sentinels / Fix the Platform Upstream

- Never smuggle invalid or error states inside a valid type (`Child { id = -1 }`, `Plan { error, ticket: "" }`, mutable `err = ""` side-channels, `Value::Null` error smuggling, or lossy-UTF8 base64 workarounds).
- Propagate failures explicitly via `T!`, error atoms, `T?`, or typed `enum` results.
- When the language, stdlib, or host API forces a sentinel or DOM workaround, fix the upstream API instead of shipping a local hack.

## Real-Data Visual & Functional QA

- Never certify a UI using only a synthetic preview or sandbox thread.
- Always verify behavior and layout against real live data (multi-turn transcripts, real tables, real code blocks) and inspect owner screenshots when available.
