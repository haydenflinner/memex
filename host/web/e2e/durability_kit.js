// Shared helpers for the durability_* and collab_* suites: a second tab
// in the same Chrome profile (shared IndexedDB and localStorage), a
// tab close the way a person closes one, and the check/report pair.
//
// A tab from `openTab` is a real `Driver` (same prototype), attached to
// a fresh page target of the launching Chrome, so every Driver method
// (eval, waitFor, clickEl, key, typeKeys, setOffline …) works on it.
import { Driver } from './drive.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// The DevTools HTTP port of the Chrome `d` belongs to.
export function devtoolsPort(d) {
    return new URL(d.ws.url).port;
}

/// The id of the page target `d` drives.
export function targetId(d) {
    return new URL(d.ws.url).pathname.split('/').pop();
}

/// Wire a Driver object onto an open CDP page socket, the same event
/// handling `Driver.launch` sets up (console errors, uncaught
/// exceptions, dialogs auto-accepted, main-frame navigations counted).
async function wire(ws) {
    const d = Object.create(Driver.prototype);
    d.ws = ws;
    d.proc = null;
    d.stopReaper = null;
    d.pooledDispose = null;
    d.profile = null;
    d.id = 0;
    d.pending = new Map();
    d.consoleErrors = [];
    d.uncaughtExceptions = [];
    d.mainNavs = 0;
    d.viteLost = 0;
    d.tab = true;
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
        } else if (msg.method === 'Page.screencastFrame') {
            d.send('Page.screencastFrameAck', { sessionId: msg.params.sessionId }).catch(() => {});
        } else if (msg.method === 'Page.javascriptDialogOpening') {
            void d.send('Page.handleJavaScriptDialog', { accept: true });
        }
        const waiters = d.eventWaiters?.get(msg.method);
        if (waiters) {
            d.eventWaiters.delete(msg.method);
            for (const w of waiters) w(msg);
        }
        if (msg.method === 'Page.frameNavigated' && !msg.params.frame?.parentId) d.mainNavs++;
    };
    d.chromeError = () => '';
    await d.send('Runtime.enable');
    await d.send('Page.enable');
    // The same first-visit choices Driver.launch makes for a suite: the
    // editing chrome, no landing quiz, a focused window.
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `try { if (localStorage.getItem('literate:edit-chrome') === null) localStorage.setItem('literate:edit-chrome', '1') } catch {}`,
    });
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `try { if (localStorage.getItem('nina:landing') === null) localStorage.setItem('nina:landing-skipped', '1') } catch {}`,
    });
    await d.send('Emulation.setFocusEmulationEnabled', { enabled: true }).catch(() => {});
    return d;
}

/// Open a new tab in the Chrome that `d` drives (same profile, so the
/// same IndexedDB and localStorage). `d` must come from
/// `Driver.launch({ profile })` or a launch that is not pooled.
export async function openTab(d, url = 'about:blank') {
    const port = devtoolsPort(d);
    const res = await fetch(`http://127.0.0.1:${port}/json/new?${encodeURI(url)}`, { method: 'PUT' });
    const t = await res.json();
    const ws = new WebSocket(t.webSocketDebuggerUrl);
    await new Promise((ok, fail) => {
        ws.onopen = ok;
        ws.onerror = fail;
    });
    return wire(ws);
}

/// Close tab `tab` the way a person closes one (pagehide runs). The
/// socket goes with it; `tab` is dead afterwards.
export async function closeTab(tab) {
    const port = devtoolsPort(tab);
    const id = targetId(tab);
    await fetch(`http://127.0.0.1:${port}/json/close/${id}`).catch(() => {});
    for (let i = 0; i < 50; i++) {
        const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json().catch(() => []);
        if (!list.some((t) => t.id === id)) break;
        await sleep(50);
    }
    try {
        tab.ws.close();
    } catch {}
}

/// The check/report pair the suites share. `check(name, cond, detail)`
/// records one line; `done(label)` prints them all and exits 0 only
/// when every check passed.
export function checker(label) {
    const lines = [];
    let failed = 0;
    const check = (name, cond, detail = '') => {
        const line = `  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${typeof detail === 'string' ? detail : JSON.stringify(detail)}`}`;
        console.log(line);
        lines.push(line);
        if (!cond) failed++;
        return !!cond;
    };
    const done = () => {
        console.log(failed ? `${label}: ${failed} FAILED of ${lines.length}` : `${label}: all ${lines.length} ok`);
        process.exit(failed ? 1 : 0);
    };
    return { check, done, failed: () => failed };
}

/// Errors the harness should not blame on the app: vite/dev noise and
/// the network being cut on purpose.
export const HARMLESS = [
    /\[vite\]/,
    /Failed to load resource/,
    /net::ERR_INTERNET_DISCONNECTED/,
    /net::ERR_CONNECTION_REFUSED/,
    /favicon/,
    /WebSocket connection to .* failed/,
    // vite's dev client loses its socket when the network is cut
    /Failed to send error to Vite server/,
    /bundledDevClient/,
];

export function appErrors(d, extra = []) {
    return d.consoleErrors.filter((e) => ![...HARMLESS, ...extra].some((re) => re.test(String(e))));
}

/// The app is up again after a reload/navigation in `d`.
export async function rebooted(d, { timeout = 120000 } = {}) {
    await d.waitFor(`!window.__preReload && !!(window.__lit && __lit.cards !== undefined)`, { timeout, label: 'app booted again' });
}

/// Reload `d` and wait for the app; the marker proves a fresh document.
export async function reload(d, { timeout } = {}) {
    await d.eval('window.__preReload = 1');
    await d.send('Page.reload', {});
    await rebooted(d, { timeout });
}

export { sleep };
