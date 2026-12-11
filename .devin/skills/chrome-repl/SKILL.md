---
name: chrome-repl
description: "Drive the Lit web app in a live headless Chrome through the persistent CDP REPL (host/web/e2e/repl.js). Use when iterating on browser behavior, probing the running app, reproducing a UI bug, or verifying a frontend change end to end — instead of regenerating and restarting one-shot e2e scripts. Triggers: browser REPL, drive the app, e2e probe, poke __lit, check in Chrome, click/type/screenshot in the app."
---

# Chrome REPL (host/web/e2e/repl.js)

A persistent REPL that keeps Chrome and vite alive and runs one command per
stdin line against the app window. **Prefer it over writing a fresh
`*_try.mjs` script every time** — each one-shot script pays a cold vite +
Chrome boot (~20-60s) and discards the session. The REPL boots once and stays.

## Start / stop

```bash
cd host/web && node e2e/repl.js
```

Keep it on a persistent shell (`exec` with a `shell_id`, or `tty: true`), then
send lines with `write_to_process` and read results with `get_output`. Wait for
the readiness line before sending commands:

```
ready — js exprs on stdin; !key !type !click !dclick !down !move !up !shot !wait !sleep !quit
```

`!quit` or stdin EOF closes Chrome and vite. `Ctrl-C` also cleans up.

To reuse an already-running vite (e.g. a dev server), set `LIT_BASE` —
`serve.mjs` skips booting its own when the env var is set.

## Line protocol

| Line | Effect |
|---|---|
| `<js expr>` | `Runtime.evaluate` in the page, `awaitPromise: true`, `returnByValue: true`. The printed result is `JSON.stringify` of the value — async exprs work, DOM nodes/symbols return `undefined`. |
| `!key K` | key dispatch — `j`, `Escape`, `Enter`, `PageDown`, `F2`, arrows, … (see `defs` in `drive.mjs` for the named keys; anything else dispatches by `charCodeAt`). |
| `!type TEXT` | `Input.insertText` into the focused element. |
| `!click X Y` / `!dclick X Y` | click/double-click at CSS px. |
| `!down X Y` / `!move X Y` / `!up X Y` | raw mouse for drags (buttons tracked so moves inside a drag are truthful). |
| `!shot PATH` | PNG screenshot to PATH. |
| `!wait EXPR` | poll the expr every 250ms until truthy — **15s hard cap**, loop or `!sleep` for slower things. |
| `!sleep MS` | plain delay. |
| `!quit` | close Chrome + vite. |

Lines are queued (`busy` chain) — pasting several at once is safe, they run
in order. Failures print `ERR <first line of message>`; `console.error` lines
from the page drain and print after every command.

## The `__lit` handle

`window.__lit` is the app's e2e surface (App.svelte). Live state reads:

- `doc` — the Loro-backed page doc (card ops below)
- `cards` — the synced card list `[{id, kind, text, rect…}]`
- `status`, `mode`, `tool`, `zoom`, `pan`, `mobile`, `chrome`, `editLocked`
- `report`, `reportStale` — the check report
- `liveEnv` — the `#m` binding map from the last live env pass
- `proseBmp` — prose bakes keyed by card id; an entry exists **only** when the
  markup typeset cleanly
- `live` — `{layer, owners, leaders}`: the live-scene object ids (drag real
  objects instead of pixel-guessing)
- `pages`, `pageId`, `book`, `filtered`, `ws`, `boot` (mount timeline)
- `layers`, `drawing`, `cams`, `portalBmp`, `printSpec`, `patchBranch`

Actions:

- `openPage(name)`, `openMenu()`, `query(s)` (filter the switcher)
- `syncCards()` — re-pull `doc`'s card list into the overlay after a
  programmatic `doc.*` mutation
- `kick()` — run the debounced live recompile an editor edit would trigger
- `doc.addCard(x, y, w, kind, text) → id`
- `doc.spliceCard(id, index, del, text)` — CRDT splice at char offsets
- `doc.setCardRect(id, x, y, w, h)`, `doc.setCardKind(id, kind)`, `doc.deleteCard(id)`, `doc.dirty()`
- `cmView(id)` — the CodeMirror view of a card's editor
- `setView(px, py, pz)`, `centerOn(x, y)` — camera in plane coords
- `p2s(x, y)` / `s2p(x, y)` — plane ↔ canvas CSS px (click at a plane point)
- `at(x, y)` — the card under a client-space point, or `null`
- `typesetProbe(markup)` — bake arbitrary markup through the real typeset path
- `evalClient` — the eval worker client (`evalClient.restart(msg)` tests replay)
- `presence()`, `exportDoc()`, `listCheckpoints()`, `listPatches()`,
  `printSheets()`, `wasmHeapMB()`, `merge3(...)`, `seedUpgrade(name, src)`

The surface grows as e2e needs it — if a probe needs new state, add a getter
under `__lit` in App.svelte with an `// e2e:` comment, same as the existing
ones. To enumerate what's live in a session: `Object.keys(__lit)`.

## Recipes

**Plant a card and read it back:**

```
__lit.doc.addCard(200, 400, 620, 'code', 'fn double(x: int) -> int { x * 2 }')
__lit.syncCards()
__lit.cards.map(c => c.kind + ':' + c.id.slice(0,8))
```

**Programmatic edit → live refresh.** Splices through `doc` bypass the
CodeMirror listener, so the live layer won't re-run on its own — always:

```
__lit.doc.spliceCard('<id>', 0, 5, 'let x = 42')
__lit.doc.dirty(); __lit.syncCards(); __lit.kick()
```

then `!wait` on the observable result (`__lit.liveEnv.x === 42`,
`__lit.status`, a `proseBmp` entry, …).

**Wait for a *new* bake, not a stale one:** stash the old object first —
`proseBmp[id]` may already exist from a previous bake.

```
window.__old = __lit.proseBmp['<id>']
// …make the edit, kick…
!wait __lit.proseBmp['<id>'] !== window.__old
```

**Click something on the canvas:** find its plane point (`__lit.cards`,
`__lit.live.owners`, DOM `getBoundingClientRect` for overlays), then
`__lit.p2s(x, y)` for the CSS point, then `!click sx sy`. For live-scene
objects, center the camera first: `__lit.centerOn(x, y)` is idempotent.

**Typeset check without a page:** `await __lit.typesetProbe('The answer is
#m.x.')` → the raw bake JSON (`{data, px_w, px_h, …}` or `{error}`).

## Gotchas

- **Wasm staleness.** `serve.mjs` boots *bare* vite — it does NOT rebuild the
  wasm pkg, and warns when `host/eval`/`mimas` sources are newer than
  `host/wasm/pkg`. Stale pkg ⇒ phantom `live: ×` errors on seeded pages.
  Rebuild first if you touched Rust: `npm run wasm:fast`.
- **`!wait` caps at 15s.** First-load page mounts and game starts can exceed
  it — issue another `!wait` or a `!sleep` + check.
- **Return values are JSON.** `Runtime.evaluate` with `returnByValue` drops
  functions, DOM nodes, and Svelte proxies behave oddly — snapshot to plain
  data inside the expression (`JSON.parse(JSON.stringify(x))`, or map to
  scalars) before returning.
- **The REPL swallows multi-line JS.** One line per command — wrap real logic
  in an IIFE on a single line.
- **Headless WebGPU needs Chrome for Testing** — `drive.mjs` finds the
  Playwright-cached build; `LITERATE_E2E_CHROME` overrides the binary.
- **The app persists to IndexedDB.** Each launch uses a fresh tmp profile, so
  the workspace starts clean — but that also means a page you plant lives only
  for the session (grab `__lit.exportDoc()` to keep bytes).
- **Ask the user before killing a REPL they may be watching** — headed Chrome
  is a real window. Headless (the default) is fine to recycle.
