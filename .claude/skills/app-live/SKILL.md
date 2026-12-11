---
name: app-live
description: Drive the Nina/Lit web app in a long-lived headless Chrome over a local HTTP API (host/web/e2e/live.js) to debug or explore it — evaluate JS against window.__lit, open pages, click, type, press keys, screenshot, read console errors. Use when reproducing a UI bug, poking at app state, checking a frontend change end to end, or exploring how a feature behaves, instead of writing a new one-shot e2e script per probe. Triggers — drive the app, poke __lit, check it in Chrome, screenshot the app, reproduce in the browser, live session, REPL the app.
---

# Live app session (`host/web/e2e/live.js`)

One vite + one Chrome, booted once (~30–60 s), then driven with `curl`.
Every probe after that is instant. Prefer this over writing a fresh
`e2e/*_try.js` for exploration — each one-shot script pays the cold boot
and throws the session away. Write a `*_try.js` only when the result
should become a repeatable test.

(`e2e/repl.js` is the same idea over stdin — made for tools that can type
into a running process. From Claude Code, use `live.js`: a background
process plus `curl` is the natural fit.)

## Start

Run it in the background, then wait for the readiness line:

```bash
# Bash tool, run_in_background: true
cd host/web && node e2e/live.js --port 7399 > "$SCRATCH/live.log" 2>&1
```

```bash
# then (foreground) — poll the log for readiness, up to ~4 min
for i in $(seq 1 120); do grep -q "live on" "$SCRATCH/live.log" && break; sleep 2; done
tail -2 "$SCRATCH/live.log"
# → live on http://127.0.0.1:7399 — app at http://localhost:54027/
```

`$SCRATCH` = your scratchpad directory. Options: `--show` (headed window,
the user can watch), `--size 1600x1000`, `--port N` (pick another port if
7399 is taken or another session is running), `--profile DIR` (keep the
Chrome profile and its pages across restarts; without it every page you
make is gone when the session quits).

Before starting, check nothing is already listening:
`curl -s 127.0.0.1:7399/eval -d '1'` — a `{"value":1}` means a session is
already up. Reuse it. A session you did not start (the user's, or one
with `--show`) is never yours to quit.

## Endpoints

| Call | Does |
|---|---|
| `curl -s :7399/eval -d 'EXPR'` | Evaluates in the page. `{"value": …}` or `{"error": "…"}`. If the body contains `await` or `return`, it runs as an async function body — so write `return x` to get a value back. |
| `curl -s ':7399/shot?out=PATH'` | PNG screenshot of the viewport (`&clip=x,y,w,h` for a region). Look at it with the Read tool. |
| `curl -s :7399/key -d 'Enter'` | Key press (`Escape`, `Tab`, arrows, `PageDown`, `F2`, a letter…). |
| `curl -s :7399/mouse -d '{"type":"mousePressed","x":10,"y":20}'` | Raw mouse (`mouseMoved`/`mousePressed`/`mouseReleased`, plus CDP options like `clickCount`, `button`, `modifiers`). |
| `curl -s :7399/cdp -d '{"method":"Page.reload"}'` | Any Chrome DevTools Protocol call. |
| `curl -s :7399/errors` | Console errors since the last call (drains). Check after anything surprising. |
| `curl -s :7399/stack` | Pause the page and return its call frames. A page in a hard spin answers only when the spin ends; the header of `live.js` says what works during one. |
| `curl -s :7399/quit` | Close Chrome + vite. **Always quit sessions you started** before finishing. |

Values come back as JSON (`returnByValue`): functions, DOM nodes and
Svelte proxies don't survive. Map to plain data inside the expression
(`.map(c => c.id)`, `JSON.parse(JSON.stringify(x))`).

Shell quoting: wrap the body in single quotes and use double quotes inside
the JS. For longer probes, write the JS to a file and `curl … --data-binary @file.js`.

## `window.__lit` — the app's probe surface

Defined in `host/web/src/App.svelte` (search for `(window as any).__lit`).
`curl -s :7399/eval -d 'Object.keys(__lit)'` lists what's there. The ones
you'll use most:

- **State:** `doc` (the current page's CRDT doc), `cards` (the card list the
  UI shows), `status` (the status line — errors land here), `mode`, `tool`,
  `zoom`, `pan`, `pages`, `pageId`, `report` (check results)
- **Navigate:** `await __lit.openPage("pong")`, `__lit.openMenu()`
- **Edit a page:** `__lit.doc.addCard(x, y, w, kind, text)` → id,
  `__lit.doc.spliceCard(id, index, del, text)`, `__lit.doc.setCardRect(…)`,
  `__lit.doc.deleteCard(id)`. After programmatic edits call
  `__lit.doc.dirty(); __lit.syncCards()` (and `__lit.kick()` to re-run the
  live pass, since splices bypass the editor's listener).
- **Read a page:** `__lit.doc.source()` (the program), `__lit.doc.cards()`,
  `__lit.doc.name()`
- **Camera / hit-testing:** `__lit.p2s(x, y)` plane → screen px (then click
  there), `__lit.s2p(x, y)`, `__lit.centerOn(x, y)`, `__lit.at(x, y)`
- **Feature handles:** `__lit.net()` (iroh share/join/call/media stats),
  `__lit.room()` (rooms: goLive, share, approve, invite, kick, eye…),
  `__lit.presence()`

If a probe needs state that isn't exposed, add a getter under `__lit` in
App.svelte with an `// e2e:` comment, like the existing ones.

## Recipes

**What's on screen and is anything broken?**
```bash
curl -s :7399/eval -d 'return { page: __lit.doc.name(), status: __lit.status, cards: __lit.cards.length }'
curl -s :7399/errors
curl -s ":7399/shot?out=$SCRATCH/now.png"   # then Read the PNG
```

**Plant code and watch it run:**
```bash
curl -s :7399/eval -d 'const id = __lit.doc.addCard(40, 40, 600, "code", "fn f() -> int { 41 + 1 }"); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return id'
curl -s :7399/eval -d '__lit.status'
```

**Wait for something** (there's no wait endpoint — poll with a bounded loop):
```bash
for i in $(seq 1 40); do
  v=$(curl -s :7399/eval -d '__lit.doc.name() === "pong"'); [ "$v" = '{"value":true}' ] && break; sleep 0.5
done
```

**Click a thing on the canvas:** find its plane coordinates (from
`__lit.cards`, or an overlay's `getBoundingClientRect()`), convert with
`__lit.p2s`, then press + release at that point. `p2s` answers
canvas-local px: add the canvas's own offset
(`document.querySelector(".canvas-wrap canvas").getBoundingClientRect()`
left/top) or a pen stroke lands one toolbar height too high:
```bash
curl -s :7399/mouse -d '{"type":"mousePressed","x":420,"y":180,"button":"left","clickCount":1}'
curl -s :7399/mouse -d '{"type":"mouseReleased","x":420,"y":180,"button":"left","clickCount":1}'
```
(For a double-click, send a second pair with `"clickCount":2`.)

**Zoom out to see the whole sheet:** ctrl + wheel over the canvas:
```bash
curl -s :7399/cdp -d '{"method":"Input.dispatchMouseEvent","params":{"type":"mouseWheel","x":300,"y":200,"deltaX":0,"deltaY":300,"modifiers":2}}'
```

**Reuse this vite from a one-shot test:** `LIT_BASE=<the app URL from the
log> node e2e/room_try.js` skips the test's own vite boot.

## Gotchas

- **Stale wasm.** `serve.js` boots bare vite; it does *not* rebuild wasm.
  Run `tools/doctor` first: it says which package is older than its
  sources and prints the fix (`npm run wasm` in `host/web` is the ~1 min
  dev build). Restart the session after a rebuild, or you're testing old
  code.
- **Fresh profile per launch** unless you pass `--profile`. A fresh
  profile starts with a clean IndexedDB and seeds the bundled pages, so
  the first boot is the slowest.
- **Headless WebGPU needs Chrome for Testing** (Playwright's cached build,
  found by `e2e/drive.js`; override with `LITERATE_E2E_CHROME`).
- **Plain wheel scrolls; ctrl + wheel zooms.**
- **Multiplayer/rooms** need two sessions (different `--port`s) plus a local
  relay (`data/iroh/target/debug/iroh-relay --dev`, pass `?relay=http://localhost:3340`
  in the app URL via `/cdp` `Page.navigate`). For those, the existing
  `e2e/room_try.js` / `mp_try.js` are usually the quicker start.
