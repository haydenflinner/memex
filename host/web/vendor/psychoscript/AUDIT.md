# psychoscript 0.3.0: audit before vendoring

Audited on 2026-11-27. The audit covers `dist/` as published in the npm
tarball (see `VENDOR.md` for provenance). `acorn` is not vendored: it
comes from npm (see `VENDOR.md`), and `dist/` uses it only to parse, at
`runtime/execute.js:436-444`, `prelude/bytecode.js:14` and `vm.js:3489`.
Paths are relative to `dist/`. "Probe" lines were run with node 26 against
this vendored copy. The probe scripts are in `audit/`: run
`node audit/probes.mjs $PWD/dist/index.js escape|limits [probe]`,
`node audit/probes2.mjs $PWD/dist/index.js [probe]` and
`node audit/bytecode_check.mjs $PWD/dist <acorn.mjs path>` from this
directory. Run the hanging probes one at a time with a kill timer.

## What was read

- Read in full: `vm.js`, `compiler/compile.js`, `compiler/scope.js`,
  `code.js`, `runtime/*.js`, `stdlib/*.js`, `snapshot/*.js`,
  `snapshot.js`, `async.js`, `generators.js`, `scheduler.js`, `data.js`,
  `streaming-response.js`, `effect/*.js`, `prelude/*.js`.
- `prelude/bytecode.json` (119 KB of precompiled prelude bytecode) was
  checked by recompiling: the vendored compiler, run on the shipped
  prelude source (`prelude/source.js`, `prelude/internal.js`), gives
  byte-identical JSON for both `@prelude` (86 functions) and
  `@vm-internal` (26 functions). The loader uses it only when the FNV
  hash of the source text matches (`prelude/bytecode.js:15-18`).
- No file is minified. No `sourceMappingURL`. The one line over 400
  characters is an import list (`vm.js:8`). No source maps ship.
- `package.json` has no `install`/`postinstall` scripts; `prepublishOnly`
  runs the build. Irrelevant once vendored.

## Ambient access (host-engine globals)

- Used internally, not reachable from a script:
  - `performance.now()` for the 1 ms time slice: `vm.js:212,238,255,268`.
  - `setTimeout`/`clearTimeout` for `timeoutMs`: `runtime/execute.js:301,309`.
  - `setImmediate` for the slice yield: `runtime/driver.js:60`. Browsers
    have no `setImmediate`; the host installs a shim (`src/psyshim.ts`).
  - `crypto.randomUUID()` for the run id: `runtime/execute.js:70`.
  - `Date.now()` for budget bookkeeping: `runtime/execute.js:215,362`.
- Reachable from a script, by design, as VM wrappers:
  - `crypto.randomUUID` and `crypto.getRandomValues` (host crypto):
    `stdlib/web.js:86,94`.
  - `Date`, `Date.now`, `Math.random`: `stdlib/date.js:8,69`,
    `stdlib/math.js:35`. Local-time getters show the host timezone:
    `stdlib/date.js:96-97,108`.
  - `Intl` through the `toLocale*` methods: `stdlib/locale.js:9`.
  - `Buffer`, only where the host has one (node, bun; not browsers or
    workers): `runtime/globals.js:152`.
- Never referenced anywhere in `dist/`: `globalThis`, `window`, `self`
  (as a global), `process`, `fetch`, `XMLHttpRequest`, `WebSocket`,
  `importScripts`, `postMessage`, `localStorage`, `indexedDB`,
  `navigator`, `document`.
- Probe `ambient2`: in a program, `typeof` is `undefined` for
  `globalThis`, `window`, `self`, `document`, `localStorage`,
  `sessionStorage`, `indexedDB`, `fetch`, `XMLHttpRequest`, `WebSocket`,
  `importScripts`, `postMessage`, `navigator`, `process`, `setTimeout`,
  `setInterval`, `setImmediate`, `queueMicrotask`, `performance`,
  `WebAssembly`, `Atomics`, `SharedArrayBuffer`, `Proxy`, `Reflect`,
  `eval`, `Worker`, and top-level `this`.

## Code execution

- No `eval`, no `Function`/`new Function`, no host `import()`, no
  `Worker`, no `blob:` or `data:` URL anywhere in `dist/`.
- The script's `Function` constructor throws on call and construct:
  `runtime/globals.js:28-66`. Probe `ctor-chain`:
  `x.constructor.constructor('return globalThis')()` throws for arrows,
  functions, arrays, strings, numbers, objects, classes, generators and
  async functions.
- `import` and `require` resolve only to globals by name:
  `runtime/modules.js:26-30`, `runtime/interpreter.js:64-74`. Probes
  `require-fs`, `import-fs`, `dyn-import`: all refused.
- `with` is a syntax error (probe `with-stmt`). `arguments.callee`,
  `f.caller`, `f.arguments` throw (probe `callee-caller`).
- Script regex text becomes a host `RegExp`: `runtime/objects.js:571`,
  `stdlib/regexp.js:24-26`. This is not code execution, but see the
  limits section (ReDoS).

## Network and telemetry

- The only URLs are the repository, homepage and schema links in
  `package.json`. No network calls, beacons or analytics in `dist/`.

## Escapes across the host/script boundary

- Every value is copied at the boundary: `runtime/extensions.js:42-98`
  (script to host) and `101-287` (host to script). Plain objects,
  arrays, Map, Set, Date, RegExp, URL, Headers and bytes are rebuilt as
  VM values. A class instance is refused (`extensions.js:277-286`).
  Probe `host-return`: `inst()` fails with "produced a Secret, which the
  program cannot hold".
- Host errors are rebuilt as VM errors with the message and data fields
  only; function fields are skipped: `extensions.js:219-238`. Probe
  `host-error`: `e.fn` is `undefined`, `e.constructor.constructor(...)`
  throws.
- A script value with a function inside cannot reach the host:
  `extensions.js:66-67`. Probes `send-fn`, `send-tostring`: refused.
- Prototype writes stay in the run's own builtins: `createBuiltins()` per
  run, `runtime/execute.js:135`. Probe `pollute`: after a script sets
  `Object.prototype.polluted` and replaces `Array.prototype.push`, the
  host realm and the next run see neither.
- Primitive property reads go to the VM's own prototypes, never the host
  realm's: `runtime/intrinsics.js:53-65`, `runtime/operations.js:341-365`.
- FINDING E1, a raw host function inside a host result is callable by
  the script: `extensions.js:118-126`. Probe `host-return`: `d.fn()`
  returns `host-fn-called`. Its `constructor` is the VM's throwing
  `Function`, so it gives no code execution, but every function the host
  returns is a capability. Mitigation M3.
- FINDING E2, `require` of an `Object.prototype` name reaches internal
  host values: `runtime/modules.js:7,29` looks up `aliases[name]` on a
  plain object literal. Probe `require-constructor`: `require('constructor')`
  returns the internal arrow `(global) => this.globalScope.get(global)?.value`
  as a value. It cannot be called ("m is not a function"), passed to a
  host function, or read. Only its source text leaks. Low severity.
- A getter on a host result runs on the host side when the value is
  copied (probe `host-return`: "host getter ran"). This is host code
  running host code; it is a concern only for host functions that return
  live objects. Mitigation M3.

## Resource limits

- Hard caps, checked inside each operation or built-in (`runtime/limits.js:5-13`):
  strings 2^24 characters, arrays 10,000,000 items (appends and the
  `length` setter), 10,000 pending promises, BigInt 2^20 bits, value
  depth 32 at the boundary, call depth 10,000 (`vm.js:1158`).
  - Probes: `string-doubling` stops at 16777216; `repeat`, `huge-array`,
    `huge-fill` throw "Invalid ... length" in about 35 ms; `promise-flood`
    stops at 10,000; `deep-recursion` stops in 44 ms.
- Time (`timeoutMs`) is checked only at yield points. The VM reads the
  clock when its fuel runs out (`vm.js:35,238`) and the driver yields
  with `setImmediate`; the timeout timer can fire only then
  (`runtime/execute.js:299-311`).
  - Probes: `infinite-loop` stops at 534 ms for a 500 ms limit;
    `sort-callback` and `spread-big` stop at about 330 ms for 300 ms.
- Output: console lines go to `ctx.logs` only, never to the host console
  (`stdlib/console.js:10-13`). `maxOutputBytes` trims at the end of the
  run (`runtime/execute.js:329`); logs grow without limit during a run.
- FINDING L1, one built-in call can run without returning to the loop,
  so neither the timeout nor an abort can stop it. Each of these hung
  the host thread past a 15 s kill in probes:
  - regex backtracking, from a literal or a string coerced to a regex
    (probes `redos`, `str-match-redos`; `runtime/objects.js:571`; the
    README's security section says so);
  - `flat(Infinity)` over a shared 2^26 tree; it checks the length after
    building (`stdlib/array.js:228-230`; probe `flat-exp`);
  - an object store in a loop; each store walks the whole value graph to
    find cycles and costs no fuel (`runtime/operations.js:406`,
    `runtime/references.js:7-26`; probe `graph-walk`).
- FINDING L2, index writes skip the array length cap:
  `runtime/objects.js:908-911` and `1139-1144` never call
  `checkArrayLength`. Probe `index-write-len`: `a[4294967294] = 1` gives
  length 4294967295. Then `join('')` ran 6.3 s before failing (probe
  `index-write-join`), and `fill(0)` exhausted the node heap and killed
  the process (probe `index-write-fill`).
- FINDING L3, no total memory cap. The caps are per value. Probe
  `replace-amp` built a 32M-character string past the 16M cap in 764 ms
  (`stdlib/string.js:156,160-161`). Console formatting of a shared tree
  is exponential in one call (`stdlib/console.js:130-150`; probe
  `console-exp`, 1.4 s).
- FINDING L4, `runtime.resume(state)` takes `timeoutMs` and
  `maxOutputBytes` from the snapshot, not from the host
  (`runtime/execute.js:93-98`), and resumed host calls skip the boundary
  copy (`runtime/driver.js:170-195`). The integrity hash is FNV, "not a
  security check" (`snapshot/snapshot.js:74`). Mitigation M2.
- `Buffer.alloc`/`allocUnsafe`/`concat` have no size cap
  (`stdlib/buffer.js:203,213-214,237`). Browsers and workers have no
  `Buffer`, so this does not apply to the app.

## Shared state

- The compile cache is keyed by source text (`compiler/compile.js:59-60`)
  and the first VM in a process runs a fixed warm-up program
  (`vm.js:3484-3531`). Neither carries script values between runs.

## Mitigations the host applies (in the port)

- M1. Each js card runs in its own dedicated Web Worker. The main thread
  keeps a wall-clock deadline on every call and terminates the worker
  when it passes. This bounds L1, L2 and L3 in time, whatever the
  interpreter does inside one call, and keeps the page responsive.
- M2. The app never calls `runtime.resume` or `runtime.program(...).suspend`,
  and never reads a snapshot. L4 cannot be reached.
- M3. Host functions return only data that crossed `postMessage`
  (structured clone), so no host function, getter or live object reaches
  a script. E1 cannot be reached. E2 leaks only public source text.
- M4. A request budget per card: page reads, writes, emits and sibling
  calls are counted in the worker and refused past the budget; page
  writes are capped per call and go through the op normaliser and the
  `batch` op with the viewer's write role.
- M5. A runaway check: the setImmediate shim counts busy slices while no
  call is in flight; past the limit the worker reports a runaway and the
  main thread terminates it.
- M6. `maxOutputBytes` is set; console output never reaches the page.

## Residual risk

- A card that allocates fast inside one call (L2, L3) can use a lot of
  memory before the deadline. In `e2e/jscard_safety_try.lina` the L2 probe
  (`a[4294967294] = 1; a.fill(0)`) ran until the 2 s deadline
  terminated its worker, and the page stayed up. Chromium gives a worker
  its own heap, so a heap failure ends the worker, not the page; we did
  not measure a heap failure itself.
- A card can burn one core between calls for up to about 2 s before the
  runaway check (M5) stops it.
- A card can read the clock, `Math.random`, `crypto.getRandomValues` and
  the timezone. None of these is a capability in the app.

## Verdict

Safe with the listed mitigations. No sandbox escape was found: a script
reaches only the functions the host gives it. The interpreter's time and
memory limits are soft (L1-L3), so it must not run on the page's main
thread; M1 is required, not optional.
