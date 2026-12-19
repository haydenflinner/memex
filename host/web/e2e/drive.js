/**
 * Zero-dependency CDP driver for the literate web app.
 * Launches "Google Chrome for Testing" (Playwright's cached chromium,
 * the only local build whose headless mode still runs WebGPU), speaks
 * DevTools protocol over a WebSocket, and exposes eval/mouse helpers.
 */
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { admission } from '../scripts/machine-admit.mjs';
import { openPooledTarget } from './chrome-pool.js';
import { reapWithOwner } from './owner-reaper.js';

/// Temp profiles that a run left behind. `close()` deletes a run's
/// profile, but a run that the build lock stops at its limit, or that
/// earlyoom kills, never reaches `close()`. In one day 92 such profiles
/// held 26 GB. Each launch deletes the ones that are more than two hours
/// old and that no running process names on its command line.
export function sweepProfiles(maxAgeMs = 2 * 3600e3) {
    try {
        const dir = tmpdir();
        const now = Date.now();
        const old = readdirSync(dir).filter((n) => {
            if (!n.startsWith('literate-e2e-')) return false;
            try {
                return now - statSync(join(dir, n)).mtimeMs > maxAgeMs;
            } catch {
                return false;
            }
        });
        if (!old.length) return 0;
        const running = execFileSync('ps', ['-axo', 'command'], { encoding: 'utf8', maxBuffer: 64 << 20 });
        let n = 0;
        for (const name of old) {
            if (running.includes(name)) continue;
            rmSync(join(dir, name), { recursive: true, force: true });
            n++;
        }
        return n;
    } catch {
        // A sweep that fails must not stop the run it came before.
        return 0;
    }
}

/** Playwright cache entries named `<prefix><revision>`, newest revision
 *  first. The sort is numeric, so `chromium-1248` comes before
 *  `chromium-999`, and `chromium_headless_shell-…` never matches
 *  `chromium-`. */
export function newestFirst(names, prefix) {
    const rev = (d) => Number(d.slice(prefix.length));
    return names.filter((d) => d.startsWith(prefix) && /^\d+$/.test(d.slice(prefix.length))).sort((a, b) => rev(b) - rev(a));
}

const PLAYWRIGHT_CACHE = () => join(process.env.HOME, 'Library/Caches/ms-playwright');
const SYSTEM_CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';

/** The e2e browser: `LITERATE_E2E_CHROME`, else the newest Chrome for
 *  Testing in Playwright's cache. The cache once held only
 *  chromium-1248 while this list named 1227 to 1234 and 1208, so every
 *  run fell back to the owner's own Chrome, which earlyoom's `--prefer`
 *  pattern ("Chrome for Testing") does not pick first. That fallback
 *  stays the last resort, and it says so. */
export function findChrome() {
    if (process.env.LITERATE_E2E_CHROME && existsSync(process.env.LITERATE_E2E_CHROME))
        return process.env.LITERATE_E2E_CHROME;
    const cache = PLAYWRIGHT_CACHE();
    const dirs = existsSync(cache) ? newestFirst(readdirSync(cache), 'chromium-') : [];
    for (const d of dirs) {
        const c = join(cache, d, 'chrome-mac-arm64', 'Google Chrome for Testing.app', 'Contents/MacOS/Google Chrome for Testing');
        if (existsSync(c)) return c;
    }
    if (existsSync(SYSTEM_CHROME)) {
        console.warn(`[drive] no Chrome for Testing in ${cache}: using ${SYSTEM_CHROME}. Install one with \`npx playwright install chromium\`.`);
        return SYSTEM_CHROME;
    }
    throw new Error('no chromium found — set LITERATE_E2E_CHROME');
}

/** chrome-headless-shell. Playwright's old-headless build: one process,
 *  ~75MB resident vs ~900MB for the full tree, but no WebGPU (old
 *  headless has no GPU stack, flags or no). Usable because the app
 *  boots its reduced DOM mode when `literate:gpu-reduced` is set,
 *  launch() plants that flag when this binary is selected. Suites that
 *  need engine APIs, flip cards, GpuViews or move/transform tools
 *  still want the full Chrome. */
export function findShell() {
    if (process.env.LITERATE_E2E_SHELL_BIN && existsSync(process.env.LITERATE_E2E_SHELL_BIN))
        return process.env.LITERATE_E2E_SHELL_BIN;
    const cache = PLAYWRIGHT_CACHE();
    const dirs = existsSync(cache) ? newestFirst(readdirSync(cache), 'chromium_headless_shell-') : [];
    for (const d of dirs) {
        const c = join(cache, d, 'chrome-headless-shell-mac-arm64', 'chrome-headless-shell');
        if (existsSync(c)) return c;
    }
    // A host with no shell (big-vps has only nixpkgs Chromium) runs the
    // full Chrome in its place, still in the reduced DOM mode.
    let chrome = '';
    try {
        chrome = findChrome();
    } catch {
        throw new Error('no chrome-headless-shell or Chrome found — set LITERATE_E2E_SHELL_BIN');
    }
    console.warn(`[drive] no chrome-headless-shell in ${cache}: using ${chrome}`);
    return chrome;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const short = (v) => {
    try {
        return (JSON.stringify(v) ?? String(v)).slice(0, 200);
    } catch {
        return String(v).slice(0, 200);
    }
};

/** A deliberate wall-clock wait. Only for time that is itself under
 *  test. A debounce window, a cooldown, an animation, a "nothing else
 *  happens for N ms" negative check. `why` is required so every
 *  survivor says why it is not a `waitFor`. */
export function elapse(ms, why) {
    if (!why) throw new Error('elapse(ms, why): say why time itself is under test');
    return sleep(ms);
}

/** Node-side poll: re-run async `fn` until it returns truthy. Resolves
 *  that value, or `false` on timeout. Never throws (an exception in
 *  `fn` counts as falsy). For conditions composed in the suite out of
 *  several evals: `check('dd removes line', await eventually(async () =>
 *  (await text()) === want))`. A *negative* check ("nothing changed")
 *  passes on the first poll, so put a barrier before it, `d.frames()`
 *  or a positive wait on the event that should have been handled. */
export async function eventually(fn, { timeout = 5000, interval = 50 } = {}) {
    const t0 = Date.now();
    for (;;) {
        try {
            const v = await fn();
            if (v) return v;
        } catch {}
        if (Date.now() - t0 >= timeout) return false;
        await sleep(interval);
    }
}

/** Node-side poll that keeps the value: re-run async `fn` until
 *  `pred(value)` holds and resolve that value, or, on timeout, the
 *  last value read, so the suite's `check()` reports what the app
 *  actually settled on. `p = await settled(selPos, (p) => p?.row === 2)`. */
export async function settled(fn, pred, { timeout = 5000, interval = 50 } = {}) {
    const t0 = Date.now();
    let v;
    for (;;) {
        try {
            v = await fn();
            if (pred(v)) return v;
        } catch {}
        if (Date.now() - t0 >= timeout) return v;
        await sleep(interval);
    }
}

/** Run `boot` against a launched driver. When it throws, close the
 *  driver (Chrome, and its profile when that is a temporary one) and
 *  call `also` (vite's close, say) before the error goes on. A boot that
 *  timed out used to exit node with Chrome still running: serve.js stops
 *  vite on exit, and nothing stopped Chrome. */
export async function closeOnFail(driver, boot, also = () => {}) {
    try {
        return await boot();
    } catch (e) {
        await driver.close().catch(() => {});
        try {
            also();
        } catch {}
        throw e;
    }
}

/** Split a Chrome flag string (e.g. `LIT_CHROME_ARGS`) into discrete argv
 *  elements while preserving quoted values that contain spaces (such as
 *  `--user-data-dir="C:\Work\alice\my workspace\profile"`). */
export function parseChromeArgs(raw) {
    const args = [];
    let cur = '';
    let quote = null;
    let inToken = false;
    for (let i = 0; i < (raw ?? '').length; i++) {
        const ch = raw[i];
        if (quote) {
            if (ch === quote) quote = null;
            else cur += ch;
        } else if (ch === '"' || ch === "'") {
            quote = ch;
            inToken = true;
        } else if (/\s/.test(ch)) {
            if (inToken) {
                args.push(cur);
                cur = '';
                inToken = false;
            }
        } else {
            cur += ch;
            inToken = true;
        }
    }
    if (inToken) args.push(cur);
    return args;
}

/** Trim trailing path separators (except a root `/` or `C:\`) so Windows
 *  argument quoting never sees a trailing backslash before a closing quote. */
function cleanProfileDir(profile) {
    const s = String(profile);
    if (/^[A-Za-z]:[\\/]+$/.test(s) || /^[\\/]+$/.test(s)) return s;
    return s.replace(/[\\/]+$/, '');
}

/** Build the discrete argv array passed directly to `spawn(chrome, args, { shell: false })`.
 *  Space-containing profile paths stay inside a single `--user-data-dir=...`
 *  element and are never split by shell joining. */
export function buildChromeArgs({ headless = true, shell = false, profile, extra = [] }) {
    return [
        ...(headless ? [shell ? '--headless' : '--headless=new'] : []),
        '--no-first-run',
        '--no-default-browser-check',
        `--user-data-dir=${cleanProfileDir(profile)}`,
        '--remote-debugging-port=0',
        // Headless pages that read as hidden/occluded get
        // timer-throttled, iroh's wasm endpoint runs its relay
        // keepalive + QUIC retransmits on setTimeout, so a throttled
        // tab's conn silently dies and re-handshakes stall
        // ("did not reach established state"). Tests are not
        // representative under throttling, kill it.
        '--disable-background-timer-throttling',
        '--disable-backgrounding-occluded-windows',
        '--disable-renderer-backgrounding',
        // Game sfx still synthesize (WebAudio runs), just never
        // reach the speakers, test Chrome stays silent.
        '--mute-audio',
        ...extra,
        'about:blank',
    ];
}

export class Driver {
    /// `profile` names a Chrome profile dir to keep between runs (a
    /// long sweep reuses the dev bundle mint it left in IndexedDB);
    /// without it each launch gets a fresh temp profile, deleted on close.
    static async launch({ headless = true, shell: wantShell, pooled: wantPool, args: extra = [], profile: keep = null, reader = !!process.env.LIT_E2E_READER, landing = !!process.env.LIT_E2E_LANDING } = {}) {
        // `shell: true` (or LITERATE_E2E_SHELL=1) swaps the browser for
        // chrome-headless-shell (~75MB single process, no WebGPU) for
        // non-WebGPU suites. LITERATE_E2E_SHELL=0 forces full Chrome.
        const envShell = process.env.LITERATE_E2E_SHELL;
        const shell = envShell === '0' ? false : (wantShell ?? !!envShell);
        const chrome = shell ? findShell() : findChrome();
        const usePool = wantPool ?? (headless && !keep && extra.length === 0 && process.env.LIT_E2E_FRESH_CHROME !== '1');
        let ws = null;
        let proc = null;
        let stopReaper = null;
        let profile = null;
        let chromeErr = '';
        let pooledDispose = null;

        if (usePool) {
            try {
                const { targetWsUrl, dispose } = await openPooledTarget({ kind: shell ? 'shell' : 'chrome', chromeBin: chrome });
                const targetWs = new WebSocket(targetWsUrl);
                await new Promise((res, rej) => {
                    const t = setTimeout(() => rej(new Error('pooled target WS timeout')), 5000);
                    targetWs.onopen = () => { clearTimeout(t); res(); };
                    targetWs.onerror = (e) => { clearTimeout(t); rej(e?.error ?? new Error('pooled target WS error')); };
                });
                ws = targetWs;
                pooledDispose = dispose;
            } catch (e) {
                // Fall back seamlessly to a dedicated Chrome launch.
                chromeErr = `[pool fallback: ${e?.message ?? e}]\n`;
            }
        }

        if (!ws) {
            if (!keep) sweepProfiles();
            profile = keep ?? mkdtempSync(join(tmpdir(), 'literate-e2e-'));
            // A kept profile still holds the last run's port file.
            if (keep) rmSync(join(profile, 'DevToolsActivePort'), { force: true });
            const args = buildChromeArgs({ headless, shell, profile, extra });
            const adm = await admission(shell ? 'chrome-headless-shell' : 'chrome-for-testing', shell ? 150 : 900);
            if (!adm.ok) throw new Error(`machine admission refused browser boot: ${adm.reason}`);
            // detached: Chrome is one reappable process group. The owner-reaper
            // kills that group if this harness dies by SIGKILL/earlyoom before
            // close(), which is where tonight's browser accumulation came from.
            // shell: false guarantees discrete argv delivery so space-containing
            // `--user-data-dir` paths on Windows are never split by a shell.
            proc = spawn(chrome, args, { detached: true, shell: false, stdio: ['ignore', 'ignore', 'pipe'] });
            stopReaper = reapWithOwner(proc, { group: true });
            proc.stderr.on('data', (x) => { chromeErr = (chromeErr + x).slice(-8000); }); // drain, keep the crash tail
            const portFile = join(profile, 'DevToolsActivePort');
            let port = 0;
            for (let i = 0; i < 200 && !port; i++) {
                await sleep(100);
                if (existsSync(portFile)) port = parseInt(readFileSync(portFile, 'utf8').split('\n')[0]);
            }
            if (!port) {
                proc.kill('SIGKILL');
                throw new Error('chrome did not open a debugging port');
            }
            // The page target registers a beat after the port file appears,
            // poll instead of racing it.
            let page;
            for (let i = 0; i < 50 && !page; i++) {
                const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
                page = list.find((t) => t.type === 'page');
                if (!page) await sleep(100);
            }
            if (!page) {
                proc.kill('SIGKILL');
                throw new Error('chrome opened no page target');
            }
            ws = new WebSocket(page.webSocketDebuggerUrl);
            await new Promise((res, rej) => {
                ws.onopen = res;
                ws.onerror = rej;
            });
        }

        const d = new Driver();
        d.ws = ws;
        d.proc = proc;
        d.stopReaper = stopReaper;
        d.pooledDispose = pooledDispose;
        d.profile = keep ? null : profile;
        d.id = 0;
        d.pending = new Map();
        d.consoleErrors = [];
        d.uncaughtExceptions = [];
        d.mainNavs = 0;
        d.viteLost = 0;
        ws.onmessage = (ev) => {
            const msg = JSON.parse(ev.data);
            if (msg.id && d.pending.has(msg.id)) {
                const { res, rej } = d.pending.get(msg.id);
                d.pending.delete(msg.id);
                msg.error ? rej(new Error(msg.error.message)) : res(msg.result);
            } else if (msg.method === 'Runtime.exceptionThrown') {
                const desc = msg.params.exceptionDetails?.exception?.description ?? JSON.stringify(msg.params).slice(0, 300);
                d.consoleErrors.push(desc);
                d.uncaughtExceptions.push({ at: Date.now(), desc });
            } else if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type === 'error') {
                d.consoleErrors.push(msg.params.args?.map((a) => a.value ?? a.description).join(' ') ?? 'console.error');
            } else if (msg.method === 'Log.entryAdded' && msg.params.entry?.level === 'error') {
                // CSP and other browser-level violations land in the Log
                // domain, not console.error, without this they pass the
                // console-health check while breaking the page silently.
                const ent = msg.params.entry;
                d.consoleErrors.push([ent.text, ent.url].filter(Boolean).join(' ') || JSON.stringify(msg.params).slice(0, 300));
            } else if (msg.method === 'Page.screencastFrame') {
                // Screencast is used to force BeginFrames in headless (a
                // page that looks idle stops producing frames, starving
                // rAF). Chrome stops after a couple of unacked frames,
                // ack every one so production continues.
                d.send('Page.screencastFrameAck', { sessionId: msg.params.sessionId }).catch(() => {});
            } else if (msg.method === 'Page.javascriptDialogOpening') {
                // Suites drive the real UI, confirm() prompts (page
                // delete) are accepted so the action under test runs.
                void d.send('Page.handleJavaScriptDialog', { accept: true });
            }
            const waiters = d.eventWaiters?.get(msg.method);
            if (waiters) {
                d.eventWaiters.delete(msg.method);
                for (const w of waiters) w(msg);
            }
            // A reload nobody asked for: the main frame navigated (a vite
            // restart reloads the page, as does an HMR full reload), or
            // vite's client lost its server. A harness compares these
            // counts around a measurement to tell a restart from a page
            // failure.
            if (msg.method === 'Page.frameNavigated' && !msg.params.frame?.parentId) d.mainNavs++;
            if (msg.method === 'Runtime.consoleAPICalled') {
                const line = msg.params.args?.map((a) => a.value ?? a.description).join(' ');
                if (line?.includes('[vite] server connection lost')) d.viteLost++;
                if (line?.match(/^\[(pc|dh|idb|rtc|wld|hub|session|wire|lease|snap|atproto|host)\]/)) (d.consoleAll ??= []).push(line);
            }
        };
        d.chromeError = () => chromeErr;
        await d.send('Runtime.enable');
        await d.send('Page.enable');
        await d.send('Log.enable');
        // Shell mode: consent to the app's reduced DOM mode on every
        // document before its own scripts run, so the WebGPU preflight
        // gate is bypassed (the shell has no navigator.gpu at all).
        if (shell)
            await d.send('Page.addScriptToEvaluateOnNewDocument', {
                source: `try { localStorage.setItem('literate:gpu-reduced', '1') } catch {}`,
            });
        // A fresh profile opens in the reading view (app/readmode.ts),
        // and most suites drive the editing chrome. They get it, as a
        // device that chose ✎ Edit, unless the run is a reader's
        // (`reader: true` or LIT_E2E_READER=1) or already chose.
        if (!reader)
            await d.send('Page.addScriptToEvaluateOnNewDocument', {
                source: `try { if (localStorage.getItem('literate:edit-chrome') === null) localStorage.setItem('literate:edit-chrome', '1') } catch {}`,
            });
        // A fresh profile on a bare URL meets the landing quiz (landing.ts)
        // over the app. Suites drive the app, so they skip it, unless the
        // run is the quiz's own (`landing: true` or LIT_E2E_LANDING=1).
        if (!landing)
            await d.send('Page.addScriptToEvaluateOnNewDocument', {
                source: `try { if (localStorage.getItem('nina:landing') === null) localStorage.setItem('nina:landing-skipped', '1') } catch {}`,
            });
        // A headless window is not reliably "focused": document.hasFocus()
        // flips with how many Chromes are up, and CodeMirror's
        // `view.hasFocus` (and every focus-gated key path) reads it. Pin
        // it on so focus checks test the app, not the window manager.
        await d.send('Emulation.setFocusEmulationEnabled', { enabled: true }).catch(() => {});
        if (process.env.LIT_PAINT === 'lina' || process.env.LIT_PAINT === 'darkly') {
            await d.send('Page.addScriptToEvaluateOnNewDocument', {
                source: `window.__litPaintBackend = ${JSON.stringify(process.env.LIT_PAINT)};`,
            }).catch(() => {});
        }
        if (process.env.LIT_LIGHT === '1') {
            await d.send('Emulation.setEmulatedMedia', {
                features: [{ name: 'prefers-color-scheme', value: 'light' }],
            }).catch(() => {});
        }
        return d;
    }

    send(method, params = {}, { timeout = 30000, sessionId } = {}) {
        const id = ++this.id;
        // sessionId routes the command to an attached sub-target (a
        // worker, say) so a wedged sim thread is inspectable the same
        // way the page is.
        this.ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
        return new Promise((res, rej) => {
            const timer = setTimeout(() => {
                this.pending.delete(id);
                rej(new Error(`CDP ${method} timed out after ${timeout}ms`));
            }, timeout);
            this.pending.set(id, {
                res: (v) => { clearTimeout(timer); res(v); },
                rej: (e) => { clearTimeout(timer); rej(e); },
            });
        });
    }

    /** Evaluate an expression; returns the value (JSON-safe). `timeout`
     *  overrides the CDP deadline, long-running evals (paced batch
     *  helpers like commonsPublish) legitimately outlive the 30s
     *  default. */
    async eval(expr, awaitPromise = false, timeout = 30000) {
        const r = await this.send('Runtime.evaluate', {
            expression: expr,
            awaitPromise,
            returnByValue: true,
        }, { timeout });
        if (r.exceptionDetails) {
            const desc = r.exceptionDetails.exception?.description ?? r.exceptionDetails.text;
            throw new Error(`eval failed: ${desc}\n  expr: ${expr.slice(0, 140)}`);
        }
        return r.result?.value;
    }

    async navigate(url) {
        await this.send('Page.navigate', { url });
    }

    /** One-shot wait for an unsolicited CDP event (Debugger.paused etc.)
     *, the main thread can emit these even when it's too busy to answer
     *  Runtime.evaluate. */
    waitEvent(method, { timeout = 10000 } = {}) {
        return new Promise((res, rej) => {
            const timer = setTimeout(() => {
                const w = this.eventWaiters?.get(method);
                if (w) {
                    this.eventWaiters.set(
                        method,
                        w.filter((x) => x !== done),
                    );
                }
                rej(new Error(`${method} never fired in ${timeout}ms`));
            }, timeout);
            const done = (msg) => {
                clearTimeout(timer);
                res(msg);
            };
            (this.eventWaiters ??= new Map());
            const w = this.eventWaiters.get(method);
            if (w) w.push(done);
            else this.eventWaiters.set(method, [done]);
        });
    }

    // ── waiting ────────────────────────────────────────────────────────
    // The one rule: wait on the condition you need, never on the clock.
    // Every helper below polls an expression in the page; a timeout names
    // the label and the last value seen, so a red run says what the app
    // was doing instead of "expected 3, got 2" after a blind sleep.
    // Use `elapse(ms, why)` (exported below) only where elapsed time is
    // itself under test, a debounce window, a cooldown, an animation.

    /** Poll `expr` (awaited if it returns a promise) until `pred(value)`
     *  holds. Never throws: resolves `{ ok, value, err, ms }`, `value`
     *  is the last value seen, `err` the last eval error. The building
     *  block; the helpers below are thin wrappers.
     *
     *  When serve() is in the process it leaves `__litBuildHealth` on
     *  globalThis; a dead FIRST bundle (`error && !ready` — no servable
     *  output ever produced) means no page condition can ever hold, so
     *  the poll ends early with that error instead of burning the whole
     *  timeout on the "bundling in progress" fallback. A stale serve
     *  (`error && ready`) still has a live bundle — not fatal. */
    async poll(expr, pred = Boolean, { timeout = 10000, interval = 50, abortWhen = null } = {}) {
        const t0 = Date.now();
        let value, err;
        for (;;) {
            const left = timeout - (Date.now() - t0);
            // Throttled — most polls tick at 50ms, the endpoint needs 1/s.
            if (Date.now() - (this._healthAt ?? 0) > 1000) {
                this._healthAt = Date.now();
                const h = await Promise.resolve(globalThis.__litBuildHealth?.()).catch(() => null);
                if (h?.error && !h.ready)
                    return {
                        ok: false,
                        value,
                        err: new Error(`vite bundle failed — page cannot boot:\n${h.error.split('\n').slice(0, 8).join('\n')}`),
                        ms: Date.now() - t0,
                    };
            }
            try {
                value = await this.eval(expr, true, Math.max(1000, Math.min(30000, left)));
                err = undefined;
                if (pred(value)) return { ok: true, value, err, ms: Date.now() - t0 };
            } catch (e) {
                err = e;
            }
            if (abortWhen) {
                const reason = abortWhen();
                if (reason) return { ok: false, value, err: new Error(reason), aborted: true, ms: Date.now() - t0 };
            }
            if (Date.now() - t0 >= timeout) return { ok: false, value, err, ms: Date.now() - t0 };
            await sleep(interval);
        }
    }

    /** Poll until `expr` is truthy; returns the value. Throws on timeout
     *  with the label, the last value, and the last eval error. */
    async waitFor(expr, { timeout = 30000, label = expr, interval = 50, abortWhen = null } = {}) {
        const r = await this.poll(expr, Boolean, { timeout, interval, abortWhen });
        if (r.ok) return r.value;
        if (r.aborted && r.err)
            throw new Error(`waitFor aborted after ${r.ms}ms (${String(label).slice(0, 200)}): ${r.err.message}`);
        throw new Error(
            `waitFor timed out after ${timeout}ms: ${String(label).slice(0, 200)}` +
                ` — last value ${short(r.value)}` +
                (r.err ? ` — last error ${r.err.message.split('\n')[0].slice(0, 200)}` : ''),
        );
    }

    /** Poll until `expr` is truthy; resolves true/false, never throws,
     *  for `check(name, await d.holds(...))`. */
    async holds(expr, { timeout = 10000, interval = 50 } = {}) {
        return (await this.poll(expr, Boolean, { timeout, interval })).ok;
    }

    /** Poll `expr` until it equals (===, or deep-equal for JSON values)
     *  `want`; resolves the last value either way, `check()` then
     *  reports what the app actually settled on. */
    async settle(expr, want, { timeout = 10000, interval = 50 } = {}) {
        const eq = typeof want === 'function' ? want : (v) => v === want || (typeof want === 'object' && JSON.stringify(v) === JSON.stringify(want));
        return (await this.poll(expr, eq, { timeout, interval })).value;
    }

    /** The app booted. App.svelte assigns `window.__lit` after the
     *  'mounted' boot mark *and* the boot's landing (welcome / `#/hash`)
     *  with no await in between, so its existence is the ready signal,
     *  no settle sleep needed after it. The dev bundle mint may still be
     *  running: see `waitForBundle`.
     *  When `failFast` is true (default), an uncaught JS exception during
     *  boot aborts after `exceptionGrace` ms instead of burning the full
     *  boot timeout. */
    async waitForApp({ timeout = 240000, failFast = true, exceptionGrace = 2000 } = {}) {
        const excStart = this.uncaughtExceptions?.length ?? 0;
        const abortWhen = failFast
            ? () => {
                  const first = this.uncaughtExceptions?.[excStart];
                  if (!first || Date.now() - first.at < exceptionGrace) return null;
                  const stack = first.desc.split('\n').slice(0, 8).join('\n');
                  return `uncaught JS exception during boot:\n${stack}`;
              }
            : null;
        try {
            return await this.waitFor(`!!(window.__lit && __lit.cards !== undefined)`, {
                timeout,
                label: 'app booted (__lit.cards)',
                abortWhen,
            });
        } catch (e) {
            // A boot that hangs must say what the page showed.
            const page = await this.eval(
                `JSON.stringify({ href: location.href, ready: document.readyState, lit: typeof window.__lit, app: typeof window.__ninaApp, boot: document.querySelector('.nina-boot')?.textContent.trim().slice(0, 120) ?? null, text: (document.body?.innerText ?? '').replace(/\\s+/g, ' ').slice(0, 200), loaded: performance.getEntriesByType('resource').length })`,
            ).catch((x) => `no page state: ${x?.message ?? x}`);
            e.message += `\n  page: ${page}\n  console: ${(this.consoleErrors ?? []).slice(-4).join(' | ')}`;
            throw e;
        }
    }

    /** The dev boot's background bundle mint (`pubBundle({dryRun,
     *  noTapes})` under `import.meta.env.DEV`) has landed: every
     *  `bundleSpecs()` name is in `__lit.pages`. Until then opening a
     *  bundle page by name mints a blank page instead, and the mint's
     *  closing `status` write can clobber a status a suite is checking.
     *  Pass `names` to wait for just those pages. Outside vite dev (no
     *  /src modules) it falls back to "more than 10 pages listed". */
    async waitForBundle({ names = null, timeout = 120000 } = {}) {
        if (!process.env.LIT_E2E_DIST && names?.length) {
            await this.eval(`__lit.publishBundle({dryRun:true,noTapes:true,only:${JSON.stringify(names)}})`, true);
        }
        const want = names ? JSON.stringify(names) : 'null';
        return this.waitFor(
            `(async () => { if (!window.__lit?.pages) return false;` +
                ` let want = ${want};` +
                ` if (!want) { try { want = (await __lit.mod('bundle')).bundleSpecs().map((s) => s.name); } catch { return __lit.pages.length > 10; } }` +
                // a shipped page answers to its unowned name (`nina/games/pong` is
                // `games/pong`, src/sitename.ts) and to its old leaf (`pong`)
                ` const have = new Set(__lit.pages.flatMap((p) => [p.name, p.name.replace(/^nina\\//i, ''), p.name.slice(p.name.lastIndexOf('/') + 1)]));` +
                ` want = want.map((n) => n.replace(/^nina\\//i, ''));` +
                ` const missing = want.filter((n) => !have.has(n));` +
                ` return missing.length ? (window.__e2eBundleMissing = missing, false) : true; })()`,
            { timeout, label: names ? `pages listed: ${names.join(', ')}` : 'dev bundle mint landed' },
        );
    }

    /** Navigate and wait for the app to boot.
     *  - `bundle: true` waits for the full dev bundle mint.
     *  - `bundle: ['a', 'b']` (or `'a,b'`) appends `?bundle=a,b` so dev
     *    boot mints only those pages and waits for just them.
     *  - `nomint: true` appends `?nomint` to skip the background mint. */
    async boot(url, { bundle = false, nomint = false, timeout, failFast = true } = {}) {
        const bundleNames = Array.isArray(bundle)
            ? bundle.map((s) => String(s).trim()).filter(Boolean)
            : typeof bundle === 'string'
              ? bundle
                    .split(',')
                    .map((s) => s.trim())
                    .filter(Boolean)
              : null;
        let target = url;
        const paintEnv = process.env.LIT_PAINT;
        if (bundleNames?.length || nomint || paintEnv) {
            const u = new URL(url);
            if (nomint && !u.searchParams.has('nomint')) u.searchParams.set('nomint', '1');
            else if (bundleNames?.length && !u.searchParams.has('bundle'))
                u.searchParams.set('bundle', bundleNames.join(','));
            if (paintEnv && !u.searchParams.has('paint')) u.searchParams.set('paint', paintEnv);
            target = u.toString();
        }
        await this.navigate(target);
        await this.waitForApp({ ...(timeout ? { timeout } : {}), failFast });
        if (bundleNames?.length) await this.waitForBundle({ names: bundleNames });
        else if (bundle === true) await this.waitForBundle();
    }

    /** The open page is `name` (bare, or a namespaced `ns/name`) and its
     *  card DOM has mounted, every card App.svelte renders (`dispCards`:
     *  not eye/paper, not hidden) has its `[data-card-id]` element. */
    async waitForPage(name, { timeout = 30000 } = {}) {
        const n = JSON.stringify(name);
        return this.waitFor(
            `(() => { const p = window.__lit?.doc?.name?.(); if (!(p === ${n} || p?.endsWith('/' + ${n}))) return false;` +
                ` if (!__lit.showCode) return true;` +
                ` return (__lit.cards ?? []).filter((c) => c.kind !== 'eye' && c.kind !== 'paper' && !c.hidden)` +
                `.every((c) => document.querySelector('.card[data-card-id="' + c.id + '"]')); })()`,
            { timeout, label: `page ${name} open, cards mounted` },
        );
    }

    /** Open a page by name through the app's own path and wait for it.
     *  `listed: true` first waits for the name to be listed, for bundle
     *  pages, which the dev mint lands after boot; opening one before
     *  that mints a blank page under its name. */
    async openPage(name, { listed = false, timeout } = {}) {
        if (listed) await this.waitForBundle({ names: [name] });
        await this.eval(`__lit.openPage(${JSON.stringify(name)})`, true);
        return this.waitForPage(name, timeout ? { timeout } : {});
    }

    /** No save in flight: the open doc's 400ms debounce has fired and
     *  every issued save reached IndexedDB. Reads Doc's private fields
     *  (no public hook yet, see report). */
    async waitForIdle({ timeout = 15000 } = {}) {
        return this.waitFor(
            `(() => { const d = window.__lit?.doc; if (!d) return true;` +
                ` if (typeof __lit.idle === 'function') return __lit.idle();` +
                ` return d.saveTimer == null && !(d.constructor.pendingSaves?.size); })()`,
            { timeout, label: 'doc saves drained' },
        );
    }

    /** `__lit.status` matches `re` (a RegExp or a substring). */
    async waitForStatus(re, { timeout = 15000 } = {}) {
        const src = re instanceof RegExp ? re : new RegExp(String(re).replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
        return this.waitFor(
            `(() => { const s = window.__lit?.status ?? ''; return new RegExp(${JSON.stringify(src.source)}, ${JSON.stringify(src.flags)}).test(s) ? (s || true) : false; })()`,
            { timeout, label: `status ~ ${src}` },
        );
    }

    /** First element matching `sel` exists (and, by default, has a box). */
    async waitForEl(sel, { timeout = 10000, visible = false } = {}) {
        const q = JSON.stringify(sel);
        return this.waitFor(
            visible
                ? `(() => { const e = document.querySelector(${q}); if (!e) return false; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; })()`
                : `!!document.querySelector(${q})`,
            { timeout, label: `element ${sel}` },
        );
    }

    /** No element matches `sel`. */
    async waitForGone(sel, { timeout = 10000 } = {}) {
        return this.waitFor(`!document.querySelector(${JSON.stringify(sel)})`, { timeout, label: `element ${sel} gone` });
    }

    /** Let `n` animation frames run in the page, for state that lands on
     *  the next paint (canvas redraw, a rAF-batched layout), where there
     *  is no flag to poll. Falls back to a 50ms timer per frame so a
     *  frame-starved headless tab can't hang it. */
    async frames(n = 2) {
        return this.eval(
            `new Promise((res) => { let k = ${n}; const step = () => { if (--k < 0) return res(true);` +
                ` let done = false; const go = () => { if (!done) { done = true; step(); } };` +
                ` requestAnimationFrame(go); setTimeout(go, 50); }; step(); })`,
            true,
        );
    }

    /** Raw mouse event, canvas listens for pointer events, which
     *  Chromium synthesizes from dispatched mouse input. */
    async mouse(type, x, y, opts = {}) {
        if (type === 'mousePressed') this._buttons = 1;
        if (type === 'mouseReleased') this._buttons = 0;
        await this.send('Input.dispatchMouseEvent', {
            type,
            x,
            y,
            // A plain move has no button, 'left' would report
            // buttons:1 in PointerEvents and look like a drag. Track
            // press state so moves during a real drag stay truthful.
            button: opts.button ?? (type === 'mouseMoved' ? 'none' : 'left'),
            buttons: opts.buttons ?? (type === 'mouseMoved' ? this._buttons : type === 'mouseReleased' ? 0 : 1),
            clickCount: opts.clickCount ?? 1,
            modifiers: opts.modifiers ?? 0,
            ...(opts.pointerType ? { pointerType: opts.pointerType } : {}),
        });
    }

    /** Drag a polyline as one stroke (mousePressed → moves → release). */
    async stroke(points, { stepMs = 8 } = {}) {
        await this.mouse('mousePressed', points[0][0], points[0][1]);
        for (const [x, y] of points.slice(1)) {
            await this.mouse('mouseMoved', x, y);
            await sleep(stepMs);
        }
        const [lx, ly] = points[points.length - 1];
        await this.mouse('mouseReleased', lx, ly);
    }

    /** Drag one touch contact with per-point force, tilt and twist. This
     *  is still trusted CDP input, not a DOM event: Chrome synthesizes
     *  the pointer events the app receives. `dt` on a point is the wait
     *  before moving to it, so a stroke can keep its human timing. */
    async touchStroke(points, { stepMs = 8, id = 1, releaseMs = 25 } = {}) {
        const norm = (p) => Array.isArray(p)
            ? { x: p[0], y: p[1], force: p[2], tiltX: p[3], tiltY: p[4], twist: p[5], dt: p[6] }
            : p;
        const pts = points.map(norm).filter((p) => p && Number.isFinite(p.x) && Number.isFinite(p.y));
        if (pts.length < 2) throw new Error('touchStroke: need at least two points');
        const contact = (p) => ({
            x: p.x,
            y: p.y,
            id,
            ...(p.force !== undefined ? { force: Math.max(0.01, Math.min(1, p.force)) } : {}),
            ...(p.tiltX !== undefined ? { tiltX: Math.max(-90, Math.min(90, p.tiltX)) } : {}),
            ...(p.tiltY !== undefined ? { tiltY: Math.max(-90, Math.min(90, p.tiltY)) } : {}),
            ...(p.twist !== undefined ? { twist: ((Math.round(p.twist) % 360) + 360) % 360 } : {}),
        });
        await this.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [contact(pts[0])] });
        for (const p of pts.slice(1)) {
            await sleep(p.dt ?? stepMs);
            await this.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [contact(p)] });
        }
        await sleep(releaseMs);
        await this.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    }

    /** Drag one touch contact with per-point force, tilt and twist. This
     *  is still trusted CDP input, not a DOM event: Chrome synthesizes
     *  the pointer events the app receives. `dt` on a point is the wait
     *  before moving to it, so a stroke can keep its human timing. */
    async touchStroke(points, { stepMs = 8, id = 1, releaseMs = 25 } = {}) {
        const norm = (p) => Array.isArray(p)
            ? { x: p[0], y: p[1], force: p[2], tiltX: p[3], tiltY: p[4], twist: p[5], dt: p[6] }
            : p;
        const pts = points.map(norm).filter((p) => p && Number.isFinite(p.x) && Number.isFinite(p.y));
        if (pts.length < 2) throw new Error('touchStroke: need at least two points');
        const contact = (p) => ({
            x: p.x,
            y: p.y,
            id,
            ...(p.force !== undefined ? { force: Math.max(0.01, Math.min(1, p.force)) } : {}),
            ...(p.tiltX !== undefined ? { tiltX: Math.max(-90, Math.min(90, p.tiltX)) } : {}),
            ...(p.tiltY !== undefined ? { tiltY: Math.max(-90, Math.min(90, p.tiltY)) } : {}),
            ...(p.twist !== undefined ? { twist: ((Math.round(p.twist) % 360) + 360) % 360 } : {}),
        });
        await this.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [contact(pts[0])] });
        for (const p of pts.slice(1)) {
            await sleep(p.dt ?? stepMs);
            await this.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [contact(p)] });
        }
        await sleep(releaseMs);
        await this.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    }

    /** Click at CSS-px coords (press+release). */
    async click(x, y, opts = {}) {
        await this.mouse('mousePressed', x, y, opts);
        await this.mouse('mouseReleased', x, y, opts);
    }

    /** Multi-finger tap at CSS-px coords, `fingers` touch contacts land
     *  in sequence, then all lift. Chrome turns them into
     *  `pointerType: 'touch'` pointer events. */
    async fingerTap(x, y, fingers, { holdMs = 60, gapMs = 15 } = {}) {
        const t = (type, touchPoints) =>
            this.send('Input.dispatchTouchEvent', { type, touchPoints });
        const pts = [];
        for (let i = 0; i < fingers; i++) {
            pts.push({ x: x + i * 26, y: y + i * 6, id: i });
            await t('touchStart', [...pts]);
            await sleep(gapMs);
        }
        await sleep(holdMs);
        await t('touchEnd', []);
    }

    async twoFingerTap(x, y, opts = {}) {
        return this.fingerTap(x, y, 2, opts);
    }

    async threeFingerTap(x, y, opts = {}) {
        return this.fingerTap(x, y, 3, opts);
    }

    /** Click the first element matching `sel` (center of its box). */
    async clickEl(sel, opts = {}) {
        return this.clickQuery(`document.querySelector(${JSON.stringify(sel)})`, opts);
    }

    /** Click the element a JS expression resolves to (center of its box),
     *  the way a person does: a real pointer press at that point.
     *
     *  First it checks that the element is what a press there would hit
     *  (`elementFromPoint` is the element or inside it). A covered
     *  element, or one with `pointer-events: none`, throws and names what
     *  the press would reach instead. Without the check, a test "clicked"
     *  a widget's search box while the press really landed on the canvas
     *  under it, and the bug shipped (docs/devlog/doctor-2026-12-01.md).
     *  `{ through: true }` skips the check, for a test that means to press
     *  whatever lies on top. */
    async clickQuery(expr, { through = false, ...opts } = {}) {
        const hit = await this.eval(`(() => {
            const el = (${expr});
            if (!el) return null;
            el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
            const r = el.getBoundingClientRect();
            const x = r.left + r.width / 2, y = r.top + r.height / 2;
            const top = document.elementFromPoint(x, y);
            const name = (n) => n ? n.tagName.toLowerCase() + (n.id ? '#' + n.id : '') + [...n.classList].slice(0, 3).map((c) => '.' + c).join('') : 'nothing';
            const pe = getComputedStyle(el).pointerEvents;
            return { x, y, ok: !!top && (top === el || el.contains(top)), top: name(top), el: name(el), pe };
        })()`);
        if (!hit) throw new Error(`clickQuery: no element for ${expr.slice(0, 100)}`);
        if (!through && !hit.ok)
            throw new Error(
                `clickQuery: a press on ${hit.el} would reach ${hit.top} instead` +
                    (hit.pe === 'none' ? ` (${hit.el} has pointer-events: none)` : ' (it is covered)') +
                    `; pass { through: true } if that is meant`,
            );
        await this.click(hit.x, hit.y, opts);
    }

    /** Drag one pen contact with per-point pressure, tilt and twist.
     *  Modern CDP carries these fields on trusted mouse input when
     *  `pointerType` is `pen`; unlike touch input, short pen lifts do not
     *  become finger taps or double-click card gestures. `dt` on a point
     *  is the wait before moving to it. */
    async penStroke(points, { stepMs = 8, releaseMs = 25 } = {}) {
        const norm = (p) => Array.isArray(p)
            ? { x: p[0], y: p[1], force: p[2], tiltX: p[3], tiltY: p[4], twist: p[5], dt: p[6] }
            : p;
        const pts = points.map(norm).filter((p) => p && Number.isFinite(p.x) && Number.isFinite(p.y));
        if (pts.length < 2) throw new Error('penStroke: need at least two points');
        const pose = (p) => ({
            x: p.x,
            y: p.y,
            force: Math.max(0.01, Math.min(1, p.force ?? 0.5)),
            tiltX: Math.max(-90, Math.min(90, p.tiltX ?? 0)),
            tiltY: Math.max(-90, Math.min(90, p.tiltY ?? 0)),
            twist: ((Math.round(p.twist ?? 0) % 360) + 360) % 360,
            pointerType: 'pen',
        });
        await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...pose(pts[0]), button: 'left', buttons: 1, clickCount: 1 });
        for (const p of pts.slice(1)) {
            await sleep(p.dt ?? stepMs);
            await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...pose(p), button: 'none', buttons: 1 });
        }
        const last = pts.at(-1);
        await sleep(releaseMs);
        await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...pose(last), button: 'left', buttons: 0, clickCount: 1 });
    }

    /** Tap the first element matching `sel` with real touch input. */
    async tapEl(sel, opts = {}) {
        return this.tapQuery(`document.querySelector(${JSON.stringify(sel)})`, opts);
    }

    /** Tap the element a JS expression resolves to, the touch version of
     *  `clickQuery`: hit-test the center first, then send CDP touch. */
    async tapQuery(expr, { through = false, holdMs = 50 } = {}) {
        const hit = await this.eval(`(() => {
            const el = (${expr});
            if (!el) return null;
            el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
            const r = el.getBoundingClientRect();
            const x = r.left + r.width / 2, y = r.top + r.height / 2;
            const top = document.elementFromPoint(x, y);
            const name = (n) => n ? n.tagName.toLowerCase() + (n.id ? '#' + n.id : '') + [...n.classList].slice(0, 3).map((c) => '.' + c).join('') : 'nothing';
            return { x, y, ok: !!top && (top === el || el.contains(top)), top: name(top), el: name(el) };
        })()`);
        if (!hit) throw new Error(`tapQuery: no element for ${expr.slice(0, 100)}`);
        if (!through && !hit.ok) throw new Error(`tapQuery: a touch on ${hit.el} would reach ${hit.top} instead; pass { through: true } if that is meant`);
        await this.fingerTap(hit.x, hit.y, 1, { holdMs });
    }

    /** Type `text` into whatever has focus with one key press per
     *  character, at `cps` characters a second: the input a person makes,
     *  fast enough to expose a handler that cannot keep up (four quick
     *  keys once corrupted a livelit's `let`). Letters, digits and space go
     *  through `key()`; other characters through `Input.insertText`, since
     *  a punctuation key code can edit instead of type (see `key`). */
    async typeKeys(text, { cps = 20 } = {}) {
        const gap = 1000 / cps;
        for (const ch of text) {
            if (/^[A-Za-z0-9 ]$/.test(ch)) await this.key(ch);
            else await this.send('Input.insertText', { text: ch });
            if (gap > 0) await sleep(gap);
        }
    }

    /** Type text into the focused element. */
    async type(text) {
        await this.send('Input.insertText', { text });
    }

    async key(key, { modifiers = 0 } = {}) {
        const defs = {
            Enter: { windowsVirtualKeyCode: 13, key: 'Enter', text: '\r' },
            Escape: { windowsVirtualKeyCode: 27, key: 'Escape' },
            Tab: { windowsVirtualKeyCode: 9, key: 'Tab' },
            Backspace: { windowsVirtualKeyCode: 8, key: 'Backspace', code: 'Backspace' },
            ArrowDown: { windowsVirtualKeyCode: 40, key: 'ArrowDown', code: 'ArrowDown' },
            ArrowUp: { windowsVirtualKeyCode: 38, key: 'ArrowUp', code: 'ArrowUp' },
            ArrowLeft: { windowsVirtualKeyCode: 37, key: 'ArrowLeft', code: 'ArrowLeft' },
            ArrowRight: { windowsVirtualKeyCode: 39, key: 'ArrowRight', code: 'ArrowRight' },
            PageUp: { windowsVirtualKeyCode: 33, key: 'PageUp', code: 'PageUp' },
            PageDown: { windowsVirtualKeyCode: 34, key: 'PageDown', code: 'PageDown' },
            Home: { windowsVirtualKeyCode: 36, key: 'Home', code: 'Home' },
            End: { windowsVirtualKeyCode: 35, key: 'End', code: 'End' },
            F2: { windowsVirtualKeyCode: 113, key: 'F2', code: 'F2' },
        };
        // The fallback's charCode is NOT a virtual key code. Letters and
        // digits land close enough that Chrome still inserts the `text`,
        // but `.` is 46 — forward-delete — and `-` is 45 (insert): those
        // keydowns edit instead of typing. For punctuation prefer
        // `Input.insertText` (one call per character keeps the timing of
        // real typing); see editor_assist_try.lina.
        const d = defs[key] ?? { windowsVirtualKeyCode: key.charCodeAt(0), key, text: key };
        // A key with no `text` makes no char input, but keyDown still
        // carries its editing action (Backspace, arrows); keyUp is keyUp.
        await this.send('Input.dispatchKeyEvent', { type: 'keyDown', modifiers, ...d });
        await this.send('Input.dispatchKeyEvent', { type: 'keyUp', modifiers, ...d });
    }

    /** Cut (or restore) the network for the tab and for its service
     *  worker. Page-level emulation does not reliably cover the worker's
     *  own fetches, so the worker's target gets the same conditions over
     *  a second CDP socket (kept open: an attached worker is not stopped
     *  as idle, so the conditions hold). Returns `{ tab, worker }`, what
     *  a fetch from each one did afterwards (`up` or `down`), from a
     *  `__…` path that the worker passes through. */
    async setOffline(offline) {
        const conditions = { offline, latency: 0, downloadThroughput: -1, uploadThroughput: -1 };
        if (!this.sw) {
            const port = new URL(this.ws.url).port;
            let t = null;
            for (let i = 0; i < 100 && !t; i++) {
                const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
                t = list.find((x) => x.type === 'service_worker');
                if (!t) await sleep(100);
            }
            if (!t) throw new Error('setOffline: no service worker target');
            const ws = new WebSocket(t.webSocketDebuggerUrl);
            await new Promise((res, rej) => {
                ws.onopen = res;
                ws.onerror = rej;
            });
            const pending = new Map();
            let id = 0;
            ws.onmessage = (ev) => {
                const msg = JSON.parse(ev.data);
                const p = msg.id && pending.get(msg.id);
                if (!p) return;
                pending.delete(msg.id);
                msg.error ? p.rej(new Error(msg.error.message)) : p.res(msg.result);
            };
            const send = (method, params = {}) =>
                new Promise((res, rej) => {
                    const n = ++id;
                    pending.set(n, { res, rej });
                    ws.send(JSON.stringify({ id: n, method, params }));
                });
            await send('Network.enable');
            this.sw = { ws, send };
        }
        await this.send('Network.enable');
        await this.send('Network.emulateNetworkConditions', conditions);
        await this.sw.send('Network.emulateNetworkConditions', conditions);
        return this.netState();
    }

    /** Bundled dev's first load after a server start compiles lazy
     *  chunks for one tab (`/@vite/lazy?…&clientId=`). A chunk the tab
     *  fetched before the service worker took control is not in the
     *  offline shell, and it cannot be fetched again (a second ask gets
     *  a stub). When that happened, load `url` once more, online, so the
     *  worker sees every chunk. Returns true when it reloaded. A build
     *  has no such chunks. */
    async keepDevShell(url) {
        const missed = await this.eval(`performance.getEntriesByType('resource').some((e) => !e.workerStart && e.name.includes('/@vite/lazy'))`);
        if (!missed) return false;
        await this.eval('window.__keepDevShellOld = 1');
        await this.navigate(url);
        await this.waitFor(`!window.__keepDevShellOld && !!(window.__lit && __lit.cards !== undefined)`, { timeout: 120000, label: 'second online load' });
        return true;
    }

    /** What a fetch from the tab and from its service worker does now. */
    async netState() {
        // From the root: the page's address can be a path now.
        const probe = `fetch('/__offline-probe?n=' + Date.now()).then(() => 'up', () => 'down')`;
        const tab = await this.eval(probe, true);
        const w = this.sw ? await this.sw.send('Runtime.evaluate', { expression: probe, awaitPromise: true, returnByValue: true }) : null;
        return { tab, worker: w?.result?.value ?? 'unknown' };
    }

    async close() {
        try {
            this.sw?.ws.close();
        } catch {}
        if (this.pooledDispose) {
            try {
                this.ws?.close();
            } catch {}
            try {
                await this.pooledDispose();
            } catch {}
            return;
        }
        try {
            await this.send('Browser.close');
        } catch {}
        try {
            if (this.proc?.pid) process.kill(-this.proc.pid, 'SIGKILL');
        } catch {}
        try {
            this.proc?.kill('SIGKILL');
        } catch {}
        try {
            this.stopReaper?.();
        } catch {}
        // Chrome can still be writing profile files as it dies, retry.
        if (this.profile) {
            try {
                rmSync(this.profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 120 });
            } catch {}
        }
    }
}
