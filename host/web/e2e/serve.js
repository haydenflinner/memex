// One vite for the e2e scripts. With LIT_BASE set (the runner, or a
// `live.js` session) scripts reuse that server instead of paying a cold
// vite start + dep pre-bundle each; run standalone, they boot their own
// on a scratch port as before.
import { spawn, spawnSync } from 'node:child_process';
import { admission } from '../scripts/machine-admit.mjs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';
import { closeSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { newestSource, readStamp, sourceDigest } from '../scripts/wasm-stamp.mjs';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// How long a vite start (or a borrowed vite's first bundle) may take
// before serve() gives up. `LIT_E2E_VITE_UP_MS` overrides it.
const VITE_UP_MS = Number(process.env.LIT_E2E_VITE_UP_MS) || 90000;

/// Bare-`vite` boots skip the wasm rebuild `npm run dev` does. A pkg
/// older than its sources serves phantom `live: ×` pills on seeded
/// pages (learned the hard way: a 05:14 pkg vs 06:12 mimas commits
/// flagged ~10 pages). Warn, don't build. E2e stays fast.
// (The source set and its newest mtime are wasm-stamp.mjs's
// `sourceFiles`/`newestSource`, the same crates the digest reads.)
export function wasmStale() {
    try {
        // pkg-lite boots the page; pkg is the warmed/background module,
        // staleness in either serves phantom pills (lite) or dead tapes
        // (full). `which` names the stale ones, for `rebuildWasm`.
        const lite = statSync(join(web, '../wasm/pkg-lite/literate_wasm_bg.wasm')).mtimeMs;
        const full = statSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')).mtimeMs;
        const src = newestSource(web);
        // A package with a content stamp (scripts/wasm-stamp.mjs) is stale
        // only when the sources' digest differs. Mtimes lie in a fresh
        // worktree: the checkout stamps every source with the current
        // time, and the cloned packages keep the canonical's times. An
        // unstamped package falls back to the mtime test.
        let digest = null;
        const stale = (dir, mtime) => {
            const stamp = readStamp(join(web, '../wasm', dir));
            if (!stamp) return src > mtime;
            digest ??= sourceDigest(web);
            return stamp !== digest;
        };
        const which = [...(stale('pkg', full) ? ['pkg'] : []), ...(stale('pkg-lite', lite) ? ['pkg-lite'] : [])];
        return which.length ? { pkg: Math.min(lite, full), src, which } : null;
    } catch {
        return null;
    }
}

/// The side wasm packages the app imports by name through a vite alias,
/// with the script that rebuilds each. `wasmStale` covers only the main
/// packages (`pkg`, `pkg-lite`); a side package cloned from a stale
/// canonical checkout failed later, inside vite, as `[MISSING_EXPORT]
/// "inspectHandshake" is not exported by …/literate_mls_wasm.js`, and the
/// page never booted (docs/devlog/fieldguide-2026-12-01.md, papercut 14).
const SIDE_PKGS = [
    { spec: 'literate-mls-wasm', glue: '../mls-wasm/pkg/literate_mls_wasm.js', script: 'wasm:mls' },
    { spec: 'literate-seal-wasm', glue: '../seal-wasm/pkg/literate_seal_wasm.js', script: 'wasm:seal', keyring: ['seal_batch', 'set_signature_mode', 'signature_mode', 'migration_box_rotation_needed', 'crypto_op', 'crypto_op_keycard', 'crypto_ready', 'crypto_keys'] },
    { spec: 'literate-net', glue: '../net/pkg/literate_net.js', script: 'wasm:net' },
];

/// Every `.ts`/`.svelte` file under `dir`.
function srcFiles(dir, out = []) {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
        const p = join(dir, e.name);
        if (e.isDirectory()) srcFiles(p, out);
        else if (/\.(ts|svelte)$/.test(e.name)) out.push(p);
    }
    return out;
}

/// The `_bg.js` file split-target glue statically references, or null.
/// target-web glue also contains that spelling as a WebAssembly import-module
/// string; without a `from` it is not a filesystem dependency.
export function splitGlueBgImport(glue) {
    return glue.match(/from\s+['"]\.\/([\w-]+_bg\.js)['"]/)?.[1] ?? null;
}

/// The names `src/` imports from each side package that its glue does not
/// export: `[{ spec, script, missing: [names] }]`, empty when all line up.
/// A package that is not built at all is left to vite's own error (its
/// alias may point at a stub on purpose).
export function sidePkgGaps() {
    const wanted = new Map(SIDE_PKGS.map((p) => [p.spec, new Set()]));
    for (const f of srcFiles(join(web, 'src'))) {
        const text = readFileSync(f, 'utf8');
        for (const m of text.matchAll(/import\s+(?:[\w$]+\s*,\s*)?\{([^}]*)\}\s*from\s*['"]([^'"]+)['"]/g)) {
            const set = wanted.get(m[2]);
            if (!set) continue;
            for (const part of m[1].split(',')) {
                const name = part.trim().replace(/^type\s+/, '').split(/\s+as\s+/)[0].trim();
                if (name && !part.trim().startsWith('type ')) set.add(name);
            }
        }
    }
    const gaps = [];
    for (const p of SIDE_PKGS) {
        let glue;
        const gluePath = join(web, p.glue);
        try {
            glue = readFileSync(gluePath, 'utf8');
        } catch {
            continue;
        }
        const missing = [];
        // wasm-bindgen's target-web glue mentions `./<name>_bg.js` as a
        // WebAssembly import-module string; that is not a filesystem import
        // and correctly has no file. A target-bundler glue, by contrast,
        // statically imports/re-exports that file. A stale or partially
        // written package in that shape reaches vite as the opaque
        // `Could not resolve './<name>_bg.js'`; catch it before the server
        // starts so the normal side-package rebuild can repair it.
        const splitBg = splitGlueBgImport(glue);
        if (splitBg && !existsSync(join(dirname(gluePath), splitBg))) missing.push(`split glue ${splitBg}`);
        const have = new Set([...glue.matchAll(/export\s+(?:async\s+)?(?:function\*?|class|const|let|var)\s+([\w$]+)/g)].map((m) => m[1]));
        for (const m of glue.matchAll(/export\s*\{([^}]*)\}/g))
            for (const part of m[1].split(',')) have.add(part.trim().split(/\s+as\s+/).at(-1).trim());
        missing.push(...[...wanted.get(p.spec)].filter((n) => !have.has(n)));
        // Top-level export checks do not cover class methods, and TypeScript
        // reads the generated `.d.ts` rather than the runtime glue. Seal's
        // Keyring gained migration/batch methods without a package rebuild
        // once; catch either half of that drift as the side-package gap it is.
        if (p.keyring) {
            let dts = '';
            try { dts = readFileSync(join(web, p.glue.replace(/\.js$/, '.d.ts')), 'utf8'); } catch {}
            for (const name of p.keyring) {
                const inGlue = new RegExp(`\\n\\s*${name}\\s*\\(`).test(glue);
                const inTypes = new RegExp(`\\n\\s*${name}\\s*\\(`).test(dts);
                if (!inGlue || !inTypes) missing.push(`Keyring.${name}${!inGlue ? '' : ' types'}`);
            }
        }
        if (missing.length) gaps.push({ spec: p.spec, script: p.script, missing });
    }
    return gaps;
}

/// Delegate stale WASM / side-pkg verification & rebuilds to the single
/// front door (`tools/memex verify dev-ready`) instead of maintaining a private
/// rebuild pipeline here. Uses CoW artifact cache materialization + ARTIFACT.json
/// + build-lock automatically.
function verifyDevReadyViaMemex() {
    const root = join(web, '../..');
    const memexBin = join(root, 'tools/memex');
    if (process.platform === 'win32' || !existsSync(memexBin)) return false;
    console.warn('[serve] stale or incomplete WASM packages — delegating to `tools/memex verify dev-ready`');
    const r = spawnSync(memexBin, ['verify', 'dev-ready'], {
        cwd: root,
        stdio: ['ignore', 'inherit', 'inherit'],
    });
    return r.status === 0;
}

/// `wasm:lite:dev` stamps pkg-lite/PROFILE=dev; a debug module left in
/// place runs page/live eval ~20x slower. Fine for binding iteration,
/// poison for anything timing-sensitive. Warn like wasmStale does.
function wasmDevProfile() {
    try {
        const p = readFileSync(join(web, '../wasm/pkg-lite/PROFILE'), 'utf8').trim();
        return p === 'dev' ? p : null;
    } catch {
        return null; // unstamped, predates PROFILE, or built elsewhere
    }
}

/// Whether nothing listens on `port` on this host.
export async function portFree(port) {
    return new Promise((res) => {
        const s = createServer();
        s.once('error', () => res(false));
        s.listen(port, () => s.close(() => res(true)));
    });
}

export async function freePort() {
    return new Promise((res, rej) => {
        const s = createServer();
        s.once('error', rej);
        s.listen(0, () => {
            const p = s.address().port;
            s.close(() => res(p));
        });
    });
}

/// `env` without the devnet respawner flag (see `serve`).
function withoutRespawner(env) {
    const { LIT_DEVNET_RESPAWN: _respawn, ...rest } = env;
    return rest;
}

/// Tie a spawned (detached) vite's life to this process. It returns the
/// stop function. A vite this process started must never outlive it:
/// orphans used to pile up after each `live.js` stop, because only
/// `/quit` killed vite and a SIGTERM, a Ctrl-C or a SIGKILL left it
/// running (docs/devlog/themepolish-2026-12-01.md).
///
/// - `exit` and the usual stop signals kill vite's process group.
/// - A SIGKILL cannot be caught, so a small detached shell polls this
///   process and kills the group when it is gone.
function ownVite(vite) {
    const pgid = vite.pid;
    const reaper = spawn(
        'sh',
        ['-c', 'while kill -0 "$1" 2>/dev/null && kill -0 "-$2" 2>/dev/null; do sleep 1; done; kill -9 "-$2" 2>/dev/null', 'reaper', String(process.pid), String(pgid)],
        { detached: true, stdio: 'ignore' },
    );
    reaper.unref();
    let stopped = false;
    const stop = () => {
        if (stopped) return;
        stopped = true;
        try {
            process.kill(-pgid, 'SIGKILL');
        } catch {
            /* already gone */
        }
        try {
            reaper.kill('SIGKILL');
        } catch {
            /* already gone */
        }
    };
    process.once('exit', stop);
    for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
        process.once(sig, () => {
            stop();
            // Another listener (repl.js's quit) owns the exit. Else do what
            // the signal would have done: exit with 128 + n.
            if (process.listenerCount(sig) === 0) process.exit(128 + { SIGHUP: 1, SIGINT: 2, SIGTERM: 15 }[sig]);
        });
    }
    return stop;
}

/** `{ base, close, buildError, buildHealth }`, `base` ends in `/`; `close` is a
 *  no-op for a shared server. `buildError()` reports the dev server's
 *  last build failure (`/__build-health`, bundled dev keeps serving
 *  the last good bundle after one, so a green page can still be stale);
 *  `buildHealth()` returns the raw `{ok, ready, stale, error}` —
 *  `error && !ready` is a dead first bundle, `error && ready` a stale
 *  serve. Null/absent on vites without the endpoint. Pass
 *  `{ mode: 'lit' }` etc. through `args`. */
/// `port` asks for that vite port (live.js `--profile` keeps one, so a
/// kept browser profile reopens the same origin and its IndexedDB);
/// without it a free port is picked.
export async function serve({ args = [], quiet = true, port: wantPort = null } = {}) {
    let stale = wasmStale();
    // A stale package serves phantom live:× pills, so rebuild it unless
    // told not to (`LIT_WASM_REBUILD=0`, e.g. while another build owns it).
    // Never when borrowing a running dev server (`LIT_BASE`): the rebuild
    // restarts that server under everyone using it. Never inside a held
    // build lock either: the lock is re-entrant there, so `--try` cannot
    // refuse, and a release rebuild does not fit the lock's 5 minutes.
    const mayRebuild =
        process.env.LIT_WASM_REBUILD !== '0' && !process.env.LIT_BASE && process.env.DSA_LOCK_INSIDE !== '1';
    let gaps = sidePkgGaps();
    if ((stale || gaps.length) && mayRebuild && verifyDevReadyViaMemex()) {
        stale = wasmStale();
        gaps = sidePkgGaps();
    }
    if (stale)
        console.warn(
            `[serve] wasm ${stale.which.join(' + ')} not built from these eval/mimas sources ` +
                `(pkg ${new Date(stale.pkg).toISOString()}, src ${new Date(stale.src).toISOString()}; ` +
                `a SOURCES stamp decides by content, else mtimes) ` +
                `— expect phantom live:× pills; run \`tools/memex verify dev-ready\``,
        );
    for (const g of gaps)
        console.warn(`[serve] ${g.spec} is stale or incomplete (${g.missing.join(', ')}): vite may fail before the page boots — run \`tools/memex verify dev-ready\``);
    if (wasmDevProfile())
        console.warn(
            `[serve] wasm/pkg-lite is a DEBUG build (wasm:lite:dev) ` +
                `— page/live eval ~20x slower; run \`npm run wasm:lite\``,
        );
    const buildHealth = async (base, { passive = false } = {}) => {
        const ctl = new AbortController();
        const t = setTimeout(() => ctl.abort(), 1500);
        try {
            const r = await fetch(base + '__build-health' + (passive ? '?passive=1' : ''), { signal: ctl.signal });
            return r.ok ? await r.json() : null;
        } catch {
            return null;
        } finally {
            clearTimeout(t);
        }
    };
    const buildError = async (base) => buildHealth(base).then((j) => j?.error ?? null);
    // Every Driver poll reads this — a dead first bundle (error &&
    // !ready) makes its waitFor throw at once instead of burning the
    // timeout on a page that can never boot.
    globalThis.__litBuildHealth = undefined;
    if (process.env.LIT_BASE) {
        const base = process.env.LIT_BASE.replace(/\/?$/, '/');
        globalThis.__litBuildHealth = () => buildHealth(base);
        // A borrowed vite can be mid-rebuild (the wasm-restart plugin
        // restarts it after a pkg lands, and Rolldown keeps serving
        // the old bundle through the reload). Readings taken in that
        // window look like app bugs. Wait for a servable bundle, and
        // say when what we got is stale.
        const t0 = Date.now();
        let health = await buildHealth(base);
        while (health && !health.ready && Date.now() - t0 < VITE_UP_MS) {
            await sleep(500);
            health = await buildHealth(base);
        }
        // `health` null: a serve without the endpoint (a built bundle,
        // a preview) — nothing to say.
        if (health?.stale || (health?.error && health.ready))
            console.warn(`[serve] LIT_BASE is serving a STALE bundle (last rebuild failed: ${health.error ?? 'stale flag'}) — readings may reflect old code`);
        else if (health && !health.ready) console.warn(`[serve] LIT_BASE has no servable bundle after ${VITE_UP_MS / 1000}s — the page may not boot`);
        return { base, close: () => {}, buildError: () => buildError(base), buildHealth: () => buildHealth(base) };
    }

    // Auto-reused per-checkout warm E2E Vite: skips the ~12s cold Rolldown
    // bundledDev build on repeated standalone E2E runs, while Vite's own
    // tsgenWatch/stylesRebuild/wasmRestart plugins keep code/CSS/wasm hot and
    // e2eIdleShutdown exits cleanly after 10 min of inactivity. Opt out with
    // `LIT_E2E_FRESH_VITE=1` or explicit `port`/`args`.
    const liteInput = process.env.LIT_E2E_ALL_INPUTS !== '1';
    const warmMode = !wantPort && args.length === 0 && process.env.LIT_E2E_FRESH_VITE !== '1';
    const modeKey = `${process.env.LIT_E2E_LIBRARY === '1' ? 'lib' : 'nolib'}-${liteInput ? 'lite' : 'all'}`;
    const devnetDir = join(web, '.devnet');
    const warmFile = join(devnetDir, `e2e-vite-${modeKey}.json`);
    const pidAlive = (pid) => {
        if (!Number.isInteger(pid) || pid <= 0) return false;
        try { process.kill(pid, 0); return true; } catch { return false; }
    };
    if (warmMode && existsSync(warmFile)) {
        try {
            const entry = JSON.parse(readFileSync(warmFile, 'utf8'));
            if (entry?.web === web && entry?.modeKey === modeKey && entry?.base && pidAlive(entry.pid)) {
                let h = await buildHealth(entry.base);
                if (h) {
                    const t0 = Date.now();
                    while (h && !h.ready && !h.error && Date.now() - t0 < VITE_UP_MS) {
                        await sleep(300);
                        h = await buildHealth(entry.base);
                    }
                    if (h?.error && !h.ready) {
                        console.warn(`[serve] warm E2E vite had a failed initial build — respawning fresh`);
                        try { process.kill(-entry.pid, 'SIGTERM'); } catch {}
                        try { rmSync(warmFile, { force: true }); } catch {}
                    } else {
                        globalThis.__litBuildHealth = () => buildHealth(entry.base);
                        return {
                            base: entry.base,
                            close: () => {},
                            reused: true,
                            buildError: () => buildError(entry.base),
                            buildHealth: () => buildHealth(entry.base),
                        };
                    }
                }
            }
        } catch {}
        try { rmSync(warmFile, { force: true }); } catch {}
    }

    const adm = await admission('e2e-vite', 500);
    if (!adm.ok) throw new Error(`machine admission refused vite boot: ${adm.reason}`);
    const port = wantPort ?? (await freePort());
    let logFd = null;
    if (warmMode) {
        mkdirSync(devnetDir, { recursive: true });
        logFd = openSync(join(devnetDir, `e2e-vite-${modeKey}.log`), 'a');
    }
    const vite = spawn(
        process.execPath,
        [join(web, 'node_modules/vite/bin/vite.js'), '--port', String(port), '--strictPort', ...args],
        // `LIT_NO_LIBRARY`: this vite serves /library.json without its
        // `library`/`home` (relay only), so a bare visit stays on the
        // local bookshelf instead of joining the LIVE nina.family library
        // (where page edits are shared with every visitor). A suite that
        // needs the real library sets LIT_E2E_LIBRARY=1.
        //
        // `detached`: vite leads its own process group, so `close` and the
        // reaper below stop vite and anything it started in one signal.
        // `LIT_DEVNET_RESPAWN` is dropped: it tells the wasm-restart plugin
        // that a respawner restarts vite after it exits, and nothing here
        // does (vite.config.ts, docs/devlog/vite-respawn-2026-12-01.md).
        {
            cwd: web,
            stdio: warmMode ? ['ignore', logFd, logFd] : ['ignore', 'pipe', 'pipe'],
            detached: true,
            env: {
                ...withoutRespawner(process.env),
                NODE_OPTIONS: process.env.NODE_OPTIONS?.includes('--max-old-space-size')
                    ? process.env.NODE_OPTIONS
                    : `${process.env.NODE_OPTIONS ?? ''} --max-old-space-size=${process.env.LIT_VITE_MAX_OLD_SPACE_MB ?? 1024}`.trim(),
                MallocLargeCache: '0',
                ...(liteInput ? { LIT_E2E_LITE_INPUT: '1' } : {}),
                ...(warmMode ? { LIT_E2E_IDLE_MS: process.env.LIT_E2E_IDLE_MS ?? '600000' } : {}),
                ...(process.env.LIT_E2E_LIBRARY === '1' ? {} : { LIT_NO_LIBRARY: '1' }),
            },
        },
    );
    if (logFd !== null) closeSync(logFd);
    const stopVite = warmMode ? () => {} : ownVite(vite);
    if (warmMode) {
        vite.unref();
    } else {
        if (!quiet) vite.stderr.on('data', (d) => process.stderr.write(`[vite] ${d}`));
        else vite.stderr.resume();
        vite.stdout.resume();
    }
    const base = `http://localhost:${port}/`;
    const rootUp = async () => {
        // A connect attempted while vite is still binding can hang rather
        // than refuse on macOS. Bound every probe so the retry loop really
        // retries; one wedged socket must not strand the whole suite.
        const ctl = new AbortController();
        const timer = setTimeout(() => ctl.abort(), 1000);
        try {
            return await fetch(base, { signal: ctl.signal }).then((r) => r.ok).catch(() => false);
        } finally {
            clearTimeout(timer);
        }
    };
    // A cold worktree's first vite start (dep pre-bundling, the tsgen
    // watch, a busy machine) can take well over 30 s before it answers.
    // `LIT_E2E_VITE_UP_MS` overrides the 90 s default.
    const upMs = VITE_UP_MS;
    const upT0 = Date.now();
    for (;;) {
        if (await rootUp()) {
            // A cold server returns 200 for a temporary page that reloads
            // on the first build. Use the same readiness signal as warm Vite.
            const health = await buildHealth(base);
            // A busy bundler can miss one health probe. Only a positive
            // response establishes readiness on this server we just started.
            if (health?.ready || health?.error) break;
        }
        if (Date.now() - upT0 > upMs) {
            try { if (vite.pid) process.kill(-vite.pid, 'SIGKILL'); } catch {}
            stopVite();
            throw new Error(`vite never came up in ${Math.round(upMs / 1000)} s (set LIT_E2E_VITE_UP_MS to wait longer)`);
        }
        await sleep(250);
    }
    if (warmMode && vite.pid) {
        const tmp = `${warmFile}.${process.pid}.tmp`;
        writeFileSync(tmp, JSON.stringify({ pid: vite.pid, port, base, web, modeKey, startedAt: Date.now() }));
        renameSync(tmp, warmFile);
    }
    const err = await buildError(base);
    if (err) console.warn(`[serve] build error — the served bundle is stale:\n${err}`);
    // bundledDev builds the app bundle once per vite — minutes on a
    // cold worktree. While it runs `error` is null and the browser
    // gets the "bundling in progress" fallback; a FAILED first build
    // never clears it, so every probe then dies on its own boot
    // timeout with no hint. And a failed rebuild afterwards keeps
    // serving the stale bundle — same silence. Watch the health
    // endpoint for the vite's whole life and say both the moment they
    // land. The loop dies with the child, so close() ends it.
    if (!warmMode) {
        let lastErr = err;
        let endpointSeen = false;
        void (async () => {
            while (vite.exitCode === null) {
                const h = await buildHealth(base, { passive: true });
                if (!h) {
                    if (!endpointSeen) return; // old vite — no endpoint
                } else endpointSeen = true;
                if (h && h.error !== lastErr) {
                    lastErr = h.error;
                    if (lastErr)
                        console.warn(
                            h.ready
                                ? `[serve] rebuild failed — the served bundle is stale:\n${lastErr}`
                                : `[serve] initial bundle failed — the page will never boot:\n${lastErr}`,
                        );
                }
                await sleep(1000);
            }
        })();
    }
    globalThis.__litBuildHealth = () => buildHealth(base);
    return { base, close: stopVite, reused: false, buildError: () => buildError(base), buildHealth: () => buildHealth(base) };
}
