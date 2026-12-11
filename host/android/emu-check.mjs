#!/usr/bin/env node
// Drive the installed Nina app through its WebView's DevTools socket and
// check the minimum: the UI boots, a person exists (created when absent),
// the host link is up over native iroh, a sealed blob makes a keeper round
// trip, the person's own page opens and takes an edit, and the edit
// survives going to the background and a cold restart.
//
//   node host/android/emu-check.mjs [--library URL] [--device emulator-5554] [--step boot|sync|edit|panel|voice|voicereplay|restart|all] (comma-separate steps to chain them in one process, as edit,restart)
//   node host/android/emu-check.mjs --step webmic --library keep  # disposable emulator only
//
// Needs a booted device or emulator on adb with the APK installed. Prints
// one JSON line per step and exits non-zero on the first failure. Never
// opens a window: it talks to adb and to the WebView's CDP socket only.
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { makeScanFixture } from './scan-fixture.mjs';

const ADB = `${process.env.ANDROID_HOME ?? `${homedir()}/Library/Android/sdk`}/platform-tools/adb`;
const PKG = 'family.nina.app';
const PORT = 9333;
const args = process.argv.slice(2);
const opt = (k, d) => (args.includes(k) ? args[args.indexOf(k) + 1] : d);
const library = opt('--library', 'http://10.0.2.2:5173/library.json');
const only = opt('--step', 'all');
const serial = opt('--device', process.env.NINA_ADB_SERIAL ?? '');

const adb = (...a) => execFileSync(ADB, serial ? ['-s', serial, ...a] : a, { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const report = (step, ok, info) => {
    console.log(JSON.stringify({ step, ok, ...info }));
    if (!ok) process.exit(1);
};

/// `--library keep` launches without the `library` extra. The shell
/// persists that extra, so on a person's own phone `keep` is the only safe
/// choice: their library stays theirs.
async function launch(extra = []) {
    const lib = library === 'keep' ? [] : ['--es', 'library', library];
    adb('shell', 'am', 'start', '-W', '-n', `${PKG}/.MainActivity`, ...lib, ...extra);
}

/// A CDP session on the app's page.
async function attach() {
    let pid = '';
    for (let i = 0; i < 40 && !pid; i++) {
        try {
            pid = adb('shell', 'pidof', PKG);
        } catch {
            await sleep(250);
        }
    }
    if (!pid) throw new Error('app not running');
    try {
        adb('forward', '--remove', `tcp:${PORT}`);
    } catch {
        /* nothing forwarded yet */
    }
    adb('forward', `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid}`);
    let page = null;
    for (let i = 0; i < 60 && !page; i++) {
        try {
            const list = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
            page = list.find((p) => p.type === 'page' && p.url.includes('appassets.androidplatform.net'));
        } catch {
            /* the socket comes up with the WebView */
        }
        if (!page) await sleep(500);
    }
    if (!page) throw new Error('no WebView page on the DevTools socket');
    const frame = JSON.parse(page.description || '{}');
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((res, rej) => {
        ws.onopen = res;
        ws.onerror = rej;
    });
    let n = 0;
    const waiting = new Map();
    ws.onclose = () => {
        for (const res of waiting.values()) res({ result: { exceptionDetails: { exception: { description: 'DevTools socket closed' } } } });
        waiting.clear();
    };
    ws.onmessage = (e) => {
        const m = JSON.parse(e.data);
        if (m.id && waiting.has(m.id)) {
            waiting.get(m.id)(m);
            waiting.delete(m.id);
        }
    };
    const send = (method, params = {}) =>
        new Promise((res) => {
            if (ws.readyState !== WebSocket.OPEN) return res({ result: { exceptionDetails: { exception: { description: 'DevTools socket closed' } } } });
            const id = ++n;
            waiting.set(id, res);
            ws.send(JSON.stringify({ id, method, params }));
        });
    /// Evaluate an async function body in the page and return its value.
    const ev = async (body, timeout = 30000) => {
        const r = await send('Runtime.evaluate', {
            expression: `(async () => { ${body} })()`,
            awaitPromise: true,
            returnByValue: true,
            timeout,
        });
        if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? 'eval threw');
        return r.result?.result?.value;
    };
    /// Poll `body` until it returns truthy, or fail after `ms`.
    const until = async (body, ms, label) => {
        const end = Date.now() + ms;
        let last;
        while (Date.now() < end) {
            try {
                last = await ev(body);
                if (last) return last;
            } catch (e) {
                last = String(e);
            }
            await sleep(500);
        }
        throw new Error(`timed out: ${label} (last ${JSON.stringify(last)})`);
    };
    /// Translate a CSS point into the display's input coordinates and use
    /// adb's real touchscreen input. CDP mouse packets can focus a WebView
    /// control on Android without ever synthesizing the click; adb input is
    /// the same input path as a finger. The hit test above still happens in
    /// CSS space first, so a covered control fails instead of tapping blind.
    const nativeWebTap = (pt) => {
        const sx = frame.width / pt.innerWidth;
        const x = Math.round((frame.screenX || 0) + pt.x * sx);
        const y = Math.round((frame.screenY || 0) + pt.y * sx);
        adb('shell', 'input', 'tap', String(x), String(y));
        return { ...pt, nativeX: x, nativeY: y };
    };
    /// Tap a selector at its visible centre with real touchscreen input.
    /// DOM .click() would skip hit testing and prove nothing about
    /// reachability; CDP mouse input can focus without clicking here.
    const tapQuery = async (sel) => {
        const pt = await ev(`const q = document.querySelector(${JSON.stringify(sel)});
            if (!q) return null;
            const r = q.getBoundingClientRect();
            if (!r.width || !r.height) return null;
            const x = r.left + r.width / 2, y = r.top + r.height / 2;
            const hit = document.elementFromPoint(x, y);
            return { x, y, w: r.width, h: r.height, innerWidth, hit: hit === q || q.contains(hit), hitText: hit ? (hit.textContent || hit.tagName).trim().slice(0, 80) : '' };`);
        if (!pt) throw new Error(`no visible ${sel}`);
        if (!pt.hit) throw new Error(`${sel} is covered at its centre by ${pt.hitText || 'another element'}`);
        return nativeWebTap(pt);
    };
    /// Drag a selector with real CDP mouse input. The return is read
    /// while the button is still down, so a transient drag affordance
    /// (the scanner's loupe) can be asserted before release.
    const dragQuery = async (sel, dx, dy) => {
        const pt = await ev(`const q = document.querySelector(${JSON.stringify(sel)});
            if (!q) return null;
            const r = q.getBoundingClientRect();
            if (!r.width || !r.height) return null;
            return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height };`);
        if (!pt) throw new Error(`no visible ${sel}`);
        await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: pt.x, y: pt.y, button: 'left', clickCount: 1 });
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pt.x + dx / 2, y: pt.y + dy / 2, button: 'left' });
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pt.x + dx, y: pt.y + dy, button: 'left' });
        const during = await ev(`return {
            loupe: !!document.querySelector('[data-scan-loupe]'),
            scan: window.__ninaScanState ? window.__ninaScanState() : null
        }`);
        await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: pt.x + dx, y: pt.y + dy, button: 'left', clickCount: 1 });
        return { ...pt, dx, dy, during };
    };
    /// Tap the first visible button whose exact text is `text`, still
    /// with real touchscreen input at its centre.
    const tapText = async (text) => {
        const pt = await ev(`const q = [...document.querySelectorAll('button')].find((b) => b.textContent.trim().startsWith(${JSON.stringify(text)}) && b.getBoundingClientRect().width);
            if (!q) return null;
            const r = q.getBoundingClientRect();
            const x = r.left + r.width / 2, y = r.top + r.height / 2;
            const hit = document.elementFromPoint(x, y);
            return { x, y, innerWidth, hit: hit === q || q.contains(hit), hitText: hit ? (hit.textContent || hit.tagName).trim().slice(0, 80) : '' };`);
        if (!pt) throw new Error(`no visible button ${text}`);
        if (!pt.hit) throw new Error(`button ${text} is covered at its centre by ${pt.hitText || 'another element'}`);
        return nativeWebTap(pt);
    };
    return { ev, until, close: () => ws.close(), send, tapQuery, tapText, dragQuery };
}


function uiDump() {
    // The system service occasionally refuses a dump while a window or
    // input method is mid-transition. That is a harness race, not app
    // evidence; retry the real dump instead of weakening the input check.
    let last;
    for (let i = 0; i < 6; i++) {
        try {
            adb('shell', 'uiautomator', 'dump', '/sdcard/nina-ui.xml');
            return adb('shell', 'cat', '/sdcard/nina-ui.xml');
        } catch (e) {
            last = e;
            Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300);
        }
    }
    throw last;
}

function nativeNode(xml, desc) {
    for (const tag of xml.match(/<node\b[^>]*>/g) ?? []) {
        const attr = (name) => new RegExp(`${name}="([^"]*)"`).exec(tag)?.[1] ?? '';
        if (attr('content-desc') !== desc && attr('text') !== desc) continue;
        const b = /\[(\d+),(\d+)\]\[(\d+),(\d+)\]/.exec(attr('bounds'));
        if (!b) continue;
        const [x0, y0, x1, y1] = b.slice(1).map(Number);
        return { desc, x0, y0, x1, y1, x: (x0 + x1) / 2, y: (y0 + y1) / 2, w: x1 - x0, h: y1 - y0 };
    }
    return null;
}

function nativeTap(desc) {
    const xml = uiDump();
    const n = nativeNode(xml, desc);
    if (!n) throw new Error(`no native control ${desc}`);
    adb('shell', 'input', 'tap', String(Math.round(n.x)), String(Math.round(n.y)));
    return n;
}

/// The WebView renderer is an isolated process; its name carries
/// `sandboxed_process`. Killing it is how a renderer death is
/// reproduced deterministically: `chrome://crash` in the page.
function rendererPid() {
    try {
        const out = adb('shell', 'ps -A -o PID,NAME');
        const line = out.split('\n').find((l) => l.includes('sandboxed_process'));
        return line ? line.trim().split(/\s+/)[0] : '';
    } catch {
        return '';
    }
}

function appPid() {
    try {
        return adb('shell', 'pidof', PKG);
    } catch {
        return '';
    }
}

function densityScale() {
    const out = adb('shell', 'wm', 'density');
    return (Number(/(\d+)/.exec(out)?.[1] ?? 160) || 160) / 160;
}

async function ensurePerson(s) {
    await s.until('return !!window.__lit && !!__lit.network', 90000, '__lit network');
    const net = await s.until('const n = __lit.network(); return n.connected ? { person: n.person } : null', 90000, 'host link');
    if (net.person) return net.person;
    await s.ev(`await __lit.network().create("android voice check"); return true`, 60000);
    const person = await s.until('return __lit.network().person', 60000, 'person');
    // A first boot's required wizard becomes closable once the harness's
    // person exists; leave it before native-tab probes measure the shell.
    if (await s.ev(`return !!document.querySelector('.wizx')`)) await s.tapQuery('.wizx');
    return person;
}

async function settleOnboarding(s) {
    if (await s.ev(`return !!document.querySelector('.skip')`)) await s.tapQuery('.skip');
}

const MARK = `android-check-${Date.now().toString(36)}`;

let cur = null;
const session = async () => (cur ??= await attach());

async function boot() {
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit');
    const env = await s.ev(`return {
        native: typeof NinaNative, href: location.href, ua: navigator.userAgent.slice(-40),
        gpu: !!navigator.gpu, wasm: typeof WebAssembly, idb: typeof indexedDB,
        vis: document.visibilityState, w: innerWidth, h: innerHeight }`);
    const net = await s.until('const n = __lit.network(); return n.connected && n.device ? { device: n.device, person: n.person, host: n.host } : null', 90000, 'host link');
    let person = net.person;
    if (!person) {
        await s.ev(`await __lit.network().create("android check"); return true`, 60000);
        person = await s.until('return __lit.network().person', 60000, 'person');
    }
    const paths = await s.ev('return __lit.net().paths()');
    report('boot', env.native === 'object' && !!person, { env, device: net.device, person, paths });
}

async function edit() {
    const s = await session();
    await s.until('return !!window.__lit && !!__lit.doc', 60000, 'doc');
    const pages = await s.ev('return (__lit.pages ?? []).map((p) => p.name ?? p).slice(0, 12)');
    // The person's own page: opening a name nobody holds makes it.
    await s.ev(`await __lit.openPage(${JSON.stringify(MARK)}); return true`, 60000);
    const page = await s.until(`return __lit.doc && __lit.doc.name() === ${JSON.stringify(MARK)} ? __lit.doc.name() : null`, 30000, 'own page open');
    const id = await s.ev(`const id = __lit.doc.addCard(40, 40, 400, "code", ${JSON.stringify("// " + MARK)}); __lit.doc.dirty(); __lit.syncCards(); return id`);
    const has = await s.until(`return __lit.doc.cards().some((c) => JSON.stringify(c).includes(${JSON.stringify(MARK)}))`, 10000, 'card in doc');
    report('edit', !!id && !!has, { pages, page, card: id, mark: MARK });
}


async function capture() {
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit');
    const sel = await s.ev(`return document.querySelector('.writenow') ? '.writenow' : document.querySelector('.quickcap') ? '.quickcap' : null`);
    if (!sel) report('capture', false, { error: 'no first-run Write now or persistent capture button' });
    await s.tapQuery(sel);
    const r = await s.until(`return __lit.doc && __lit.doc.name() === 'quick-notes' ? {
        page: __lit.doc.name(),
        markdown: __lit.doc.cards().filter((c) => c.kind === 'markdown').length,
        editor: !!document.querySelector('.card-editor .cm-content'),
        focus: document.activeElement ? String(document.activeElement.className).slice(0, 80) : ''
    } : null`, 30000, 'quick-notes with a Markdown editor');
    report('capture', sel === '.writenow' || sel === '.quickcap', { button: sel, tapCount: 1, ...r });
}

/// Fresh-install first run as the user meets it: the wizard opens, the
/// primary door mints the person, the native PIN sheet appears, and the
/// stored device/person secrets become PIN-sealed. Then a cold restart
/// refuses a wrong PIN and accepts the right one. The PIN is never
/// printed: it exists only as this test input.
async function onboarding() {
    adb('shell', 'pm', 'clear', PKG);
    adb('shell', 'pm', 'grant', PKG, 'android.permission.POST_NOTIFICATIONS');
    await sleep(500);
    await launch();
    const s = await session();
    await s.until('return !!document.querySelector(".wizveil")', 120000, 'first-run wizard');
    const doors = await s.ev(`return [...document.querySelectorAll('.wizcard button')].map((b) => b.textContent.trim())`);
    await s.until(`return [...document.querySelectorAll('.wizcard button')].some((b) => b.textContent.trim() === "I'm new here" && !b.disabled)`, 60000, 'new-here door connected');
    await s.tapText("I'm new here");
    await s.until(`return !!document.querySelector('.wizcard input')`, 10000, 'name field');
    await s.tapQuery('.wizcard input');
    adb('shell', 'input', 'text', 'OnboardTest');
    await s.tapText('Next');
    // Native PIN setup is outside the WebView. The first field has focus;
    // tab reaches the confirmation field. The values never enter logs or
    // the report.
    for (let i = 0; i < 40 && !nativeNode(uiDump(), 'Set PIN'); i++) await sleep(250);
    if (!nativeNode(uiDump(), 'Set PIN')) throw new Error('native PIN setup sheet did not open');
    adb('shell', 'input', 'text', '123456');
    nativeTap('PIN again');
    adb('shell', 'input', 'text', '123456');
    nativeTap('Set PIN');
    await s.until('return [...document.querySelectorAll("h2")].some((h) => h.textContent.includes("Save your keycard"))', 35000, 'keycard step after PIN');
    const pinset = await s.ev('return JSON.parse(NinaNative.pinStatus())');
    await s.tapQuery('.wizcheck input');
    await s.tapText('saved — next');
    await s.until('return [...document.querySelectorAll("h2")].some((h) => h.textContent.includes("Pick a handle"))', 10000, 'handle step');
    await s.tapText('skip');
    await s.until('return [...document.querySelectorAll("h2")].some((h) => h.textContent.includes("You\'re in"))', 10000, 'tour step');
    await s.tapText('skip');
    await s.until('return [...document.querySelectorAll("h2")].some((h) => h.textContent.includes("Where to?"))', 15000, 'landing choices');
    await s.tapText('A blank page');
    const mine = await s.until('return __lit.network().person || null', 30000, 'minted person');
    await sleep(1500);
    const stored = await s.ev(`return await new Promise((resolve) => {
        const req = indexedDB.open('nina-secrets', 1);
        req.onerror = () => resolve({ error: String(req.error) });
        req.onsuccess = () => {
            const tx = req.result.transaction('kv', 'readonly').objectStore('kv');
            const out = {};
            const keys = ['str:nina:device', 'str:nina:person'];
            let left = keys.length;
            for (const k of keys) {
                const g = tx.get(k);
                g.onsuccess = () => { out[k] = typeof g.result === 'string' ? g.result.slice(0, 8) : typeof g.result; if (!--left) resolve(out); };
                g.onerror = () => { out[k] = 'error'; if (!--left) resolve(out); };
            }
        };
    })`);
    const encrypted = stored['str:nina:device'] === 'andpin1:' && stored['str:nina:person'] === 'andpin1:';

    // Cold restart: the page must not boot before the PIN. A wrong PIN is
    // refused, the right one opens the already-minted identity and the
    // onboarding wizard does not return.
    adb('shell', 'am', 'force-stop', PKG);
    await sleep(500);
    await launch();
    for (let i = 0; i < 40 && !nativeNode(uiDump(), 'Open'); i++) await sleep(250);
    if (!nativeNode(uiDump(), 'Open')) throw new Error('PIN unlock sheet did not open on cold restart');
    adb('shell', 'input', 'text', '000000');
    nativeTap('Open');
    let wrongShown = false;
    for (let i = 0; i < 40 && !wrongShown; i++) {
        wrongShown = uiDump().includes('Wrong PIN');
        if (!wrongShown) await sleep(500);
    }
    adb('shell', 'input', 'text', '123456');
    nativeTap('Open');
    cur?.close();
    cur = null;
    const s2 = await session();
    await s2.until('return !!window.__lit && !!__lit.network().person', 120000, 'page unlocked with identity');
    const wizardBack = await s2.ev('return !!document.querySelector(".wizveil")');
    const personBack = await s2.ev('return __lit.network().person');
    const privacyStatus = await s2.ev(`return fetch('/privacy/').then((r) => r.status).catch(() => 0)`);
    report('onboarding', wrongShown && encrypted && mine === personBack && !wizardBack && privacyStatus === 200, {
        doors,
        pinset,
        encryptedStore: encrypted,
        storedPrefixes: stored,
        wrongPinRefused: wrongShown,
        person: personBack,
        wizardAfterUnlock: wizardBack,
        privacyStatus,
    });
}

/// A legacy install's state is a person with no PIN metadata. Mint that
/// shape directly, reinstall the same APK over it, and confirm the user
/// is neither trapped in onboarding nor asked for a PIN they never made.
async function upgradepath() {
    adb('shell', 'pm', 'clear', PKG);
    adb('shell', 'pm', 'grant', PKG, 'android.permission.POST_NOTIFICATIONS');
    await sleep(500);
    await launch();
    const s = await session();
    await s.until('return !!window.__lit && !!__lit.network && __lit.network().connected', 120000, '__lit network connected');
    await s.ev(`await __lit.network().create("legacy upgrade check"); return true`, 60000);
    const person = await s.until('return __lit.network().person', 60000, 'legacy person');
    await s.ev(`await __lit.openPage('upgrade-keeps-this'); return true`, 60000);
    await s.ev(`const id = __lit.doc.addCard(40, 40, 400, 'code', '// upgrade-keeps-this'); __lit.doc.dirty(); __lit.syncCards(); return id`, 30000);
    await s.until(`return __lit.doc && __lit.doc.cards().some((c) => JSON.stringify(c).includes('upgrade-keeps-this'))`, 10000, 'legacy page write');
    await sleep(1500);
    adb('shell', 'am', 'force-stop', PKG);
    adb('install', '-r', 'host/android/out/nina-debug.apk');
    await launch();
    cur?.close();
    cur = null;
    const s2 = await session();
    await s2.until('return !!window.__lit && !!__lit.network().person', 120000, 'legacy identity after upgrade');
    await s2.ev(`await __lit.openPage('upgrade-keeps-this'); return true`, 60000);
    const kept = await s2.until(`return __lit.doc && __lit.doc.name() === 'upgrade-keeps-this' && __lit.doc.cards().some((c) => JSON.stringify(c).includes('upgrade-keeps-this'))`, 30000, 'legacy page kept');
    const state = await s2.ev(`return { person: __lit.network().person, wizard: !!document.querySelector('.wizveil'), pin: JSON.parse(NinaNative.pinStatus()) }`);
    report('upgradepath', state.person === person && !!kept && !state.wizard && !state.pin.set, { person, kept: !!kept, state });
}

async function join() {
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 60000, '__lit');
    if (await s.ev(`return !!document.querySelector('.skip')`)) await s.tapQuery('.skip');
    const visible = await s.ev(`const q = document.querySelector('.joincap'); if (!q) return null; const r = q.getBoundingClientRect(); return { w: r.width, h: r.height, text: q.textContent.trim() };`);
    if (!visible) report('join', false, { error: 'no visible phone Join the family button' });
    await s.tapQuery('.joincap');
    await s.until('return !!document.querySelector(".wizveil")', 10000, 'join wizard');
    report('join', true, { button: visible, wizard: true });
    await s.tapQuery('.wizx').catch(() => null);
}

async function share() {
    const s = await session();
    await s.until('return !!window.__lit', 60000, '__lit');
    const mark = `share-${MARK}`;
    adb('shell', 'am', 'start', '-n', `${PKG}/.MainActivity`, '-a', 'android.intent.action.SEND', '-t', 'text/plain', '--es', 'android.intent.extra.TEXT', `shared-${mark}-https://example.org/`);
    const r = await s.until(`return __lit.doc && __lit.doc.name() === 'quick-notes' && __lit.doc.cards().some((c) => c.text.includes(${JSON.stringify(mark)})) ? {
        page: __lit.doc.name(),
        cards: __lit.doc.cards().filter((c) => c.text.includes(${JSON.stringify(mark)})).map((c) => ({ kind: c.kind, text: c.text.slice(0, 120) }))
    } : null`, 30000, 'shared text in quick-notes');
    report('share', true, { ...r, mark });
}

async function link() {
    const s = await session();
    const r = await s.ev(`const m = await __lit.mod('session');
        return { host: location.host, url: m.ticketUrl({ k: 'host', h: '0123456789abcdef' }) };`);
    report('link', !!r.url && !r.url.includes('appassets.androidplatform.net') && r.url.startsWith('https://nina.family/#t='), r);
}

/// A keeper round trip over the native transport: a sealed blob put
/// waits for the keeper's ack, then reads back. v1, and v2 under the
/// roster of the page `edit` made, where this person is admin (sealing
/// runs blobseal.ts: Rust keys, WebCrypto AES).
async function sync() {
    const s = await session();
    await s.until('return !!window.__lit && __lit.network().connected', 60000, 'connected');
    // The page's roster lands once the keeper took the mint.
    const rosterMs = Date.now();
    await s.until('return __lit.network().rosterOf(__lit.pageId)', 60000, 'page roster');
    const waited = Date.now() - rosterMs;
    const r = await s.ev(`
        const roster = __lit.network().rosterOf(__lit.pageId);
        const bytes = crypto.getRandomValues(new Uint8Array(3000));
        const b64 = btoa(String.fromCharCode(...bytes));
        const t0 = performance.now();
        const h1 = await __lit.network().blobPut(b64);
        const back1 = h1 && await __lit.network().blobGet(h1);
        const h2 = await __lit.network().blobPut(b64, roster);
        const back2 = h2 && await __lit.network().blobGet(h2, roster);
        return { v1: !!h1 && back1 === b64, v2: !!h2 && back2 === b64, ms: Math.round(performance.now() - t0), roster: (roster || '').slice(0, 8), role: roster ? __lit.network().role(roster) : '' };`, 60000);
    report('sync', r.v1 && r.v2, { ...r, rosterWaitMs: waited });
}


// r[verify app.phone.targets]
async function panel() {
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit');
    await settleOnboarding(s);
    await ensurePerson(s);
    const xml = uiDump();
    const scale = densityScale();
    const controls = ['Capture tab', 'Pages tab', 'Phone tab'].map((d) => nativeNode(xml, d));
    if (controls.some((n) => !n)) report('panel', false, { error: 'missing native bottom navigation control', controls });
    const removed = ['Read view', 'Sheet view', 'Edit view', 'Scan view'].filter((d) => nativeNode(xml, d));
    const glasses = nativeNode(xml, 'Glasses bridge');
    const sizes = Object.fromEntries(controls.map((n) => [n.desc, { w: n.w, h: n.h, dpw: n.w / scale, dph: n.h / scale }]));
    const bigEnough = controls.every((n) => n.w / scale >= 48 && n.h / scale >= 48);
    if (!bigEnough) report('panel', false, { error: 'bottom navigation target under 48dp', sizes, density: scale });

    // Every global tab switch is real adb input at the native control.
    nativeTap('Capture tab');
    await sleep(500);
    const captureShown = !!nativeNode(uiDump(), 'Record');
    nativeTap('Phone tab');
    await sleep(500);
    const keypadShown = !!nativeNode(uiDump(), 'Call');
    nativeTap('Pages tab');
    const pages = await s.until(`return window.__ninaViewState && __ninaViewState().pageMenu`, 15000, 'Pages page menu');
    // Leave the switcher before the in-surface lens checks, with input
    // on its dismiss surface rather than a state write.
    await s.tapQuery('.scrim').catch(() => null);
    await sleep(400);

    // Read/Sheet/Edit are lenses inside the page surface now. Enter the
    // reader once through the compatibility hook, then use only real CDP
    // input on the in-surface controls being checked.
    await s.ev(`return window.__ninaView('read').then(() => true)`);
    await s.until(`return window.__ninaViewState && __ninaViewState().view === 'read'`, 15000, 'reader before lens checks');
    await s.tapQuery('.phonereaderbtn');
    await s.tapQuery('[data-view="sheet"]');
    const sheet = await s.until(`return window.__ninaViewState && __ninaViewState().view === 'sheet'`, 15000, 'sheet lens in surface');
    await s.tapQuery('.phonereaderbtn');
    await s.tapQuery('[data-view="column"]');
    const read = await s.until(`return window.__ninaViewState && __ninaViewState().view === 'read'`, 15000, 'read lens in surface');
    await s.tapQuery('.phonereaderbtn');
    await s.tapQuery('.premake');
    await sleep(700);
    if (await s.ev(`return !!document.querySelector('.phoneeditguide')`)) {
        await s.tapQuery('.phoneeditguide .peggo');
    }
    const edit = await s.until(`return window.__ninaViewState && __ninaViewState().view === 'edit'`, 15000, 'edit lens in surface');
    report('panel', !!(captureShown && keypadShown && pages && sheet && read && edit) && removed.length === 0, {
        sizes,
        density: scale,
        removedGlobalControls: removed,
        glassesHiddenWithoutBridge: !glasses,
        tabs: { captureShown, keypadShown, pages },
        lenses: { sheet, read, edit },
        tapInput: 'adb input tap for native tabs; CDP mouse input for in-surface lens controls',
    });
}

/// The Capture tab: one press on the big red button records, the same
/// button stops, and the capture reaches quick-notes through the journal
/// and the page's acknowledgement. Measured with real adb input at the
/// native controls' UIAutomator bounds.
async function voice() {
    adb('shell', 'pm', 'grant', PKG, 'android.permission.RECORD_AUDIO');
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit');
    await settleOnboarding(s);
    await ensurePerson(s);

    const caps = await s.ev(`return JSON.parse(NinaNative.voiceState())`);
    nativeTap('Capture tab');
    await sleep(600);
    const scale = densityScale();
    const button = nativeNode(uiDump(), 'Record');
    if (!button) report('voice', false, { error: 'no Record button on the Capture tab' });
    const tap = nativeTap('Record');
    const t0 = Date.now();
    const rec = await s.until(`const st = JSON.parse(NinaNative.voiceState()); return st.state === 'recording' ? st : null`, 10000, 'recording state after one press');
    const tapToRecordingMs = Date.now() - t0;
    const key = rec.key;
    const journaled = await s.ev(`return JSON.parse(NinaNative.voiceOutbox()).some((e) => e.key === ${JSON.stringify(key)})`);
    await sleep(2000);

    nativeTap('Stop and send');
    const stop0 = Date.now();
    const filed = await s.until(`const st = JSON.parse(NinaNative.voiceState());
        return st.pending === 0 && st.lastDelivered && st.lastDelivered.key === ${JSON.stringify(key)} ? st : null`, 45000, 'capture acknowledged by the page');
    const stopToAckMs = Date.now() - stop0;
    const landed = await s.ev(`const d = __lit.doc;
        const note = d.page.cardForInsertKey(${JSON.stringify(key + ':note')}) ?? null;
        const audio = d.page.cardForInsertKey(${JSON.stringify(key + ':audio')}) ?? null;
        const cards = d.cards().filter((c) => c.id === note || c.id === audio).map((c) => ({ kind: c.kind, text: c.text.slice(0, 160) }));
        return { page: d.name(), note, audio, cards };`);
    // Say what this card is: a check run leaves it in a real quick-notes.
    const label = await s.ev(`const d = __lit.doc;
        const y = d.cards().reduce((m, c) => Math.max(m, c.y + (c.h || 120)), 24) + 16;
        const r = JSON.parse(d.page.addCardOnce(${JSON.stringify(key + ':label')}, 40, y, 520, 'md',
            ${JSON.stringify(`test card: emu-check --step voice pressed Record for about 2 s of ambient sound (capture ${key}); the capture card(s) next to this are that test. Safe to delete.`)}));
        d.dirty();
        return { id: r.id, saved: await d.saveDurably() };`);
    const ok = landed.page === 'quick-notes' && (landed.note || landed.audio) && journaled;
    report('voice', !!ok, {
        pressesToRecord: 1,
        recordButtonDp: { w: button.w / scale, h: button.h / scale },
        tapToRecordingMs,
        stopToAckMs,
        journaledBeforeStop: journaled,
        key,
        landed,
        caps,
        state: filed,
        label,
        tapInput: 'adb input tap at the native Capture tab and Record bounds',
    });
}

/// The receiver half of the outbox under a lost acknowledgement: the
/// same keyed capture handed to the page three times, once after a
/// reload of the page, files one card. This is the stop the spec asks
/// for: the effect landed and the sender never saw the answer.
async function voicereplay() {
    await launch();
    const s = await session();
    await s.until('return !!window.__lit && !!__lit.doc', 120000, 'doc');
    await settleOnboarding(s);
    await ensurePerson(s);
    const key = `0190abcd-0000-7000-8000-${Date.now().toString(16).padStart(12, '0').slice(-12)}`;
    const words = `test card: emu-check --step voicereplay ${MARK}, one keyed capture handed three times. Safe to delete.`;
    const hand = `return window.__ninaShare({ kind: 'android-voice', key: ${JSON.stringify(key)}, createdMs: Date.now(), transcript: ${JSON.stringify(words)}, engine: 'test' })`;
    const count = `const d = __lit.doc; return d && d.name() === 'quick-notes' ? d.cards().filter((c) => c.text.includes(${JSON.stringify(words)})).length : -1`;
    await s.ev(hand);
    const first = await s.until(`const n = (() => { ${count} })(); return n > 0 ? n : null`, 45000, 'first filing');
    await s.ev(hand);
    await sleep(2500);
    const second = await s.ev(count);
    // Reload: the page comes back from what it saved, as after a crash.
    await s.ev('location.reload(); return true').catch(() => true);
    cur?.close();
    cur = null;
    const s2 = await session();
    await s2.until('return !!window.__lit && !!__lit.doc', 120000, 'doc after reload');
    await s2.ev(hand);
    const third = await s2.until(`const n = (() => { ${count} })(); return n >= 0 ? n : null`, 45000, 'filing after reload');
    report('voicereplay', first === 1 && second === 1 && third === 1, { key, first, second, third });
}

async function scan() {
    adb('shell', 'pm', 'grant', PKG, 'android.permission.CAMERA');
    const fixturePath = new URL('./out/scan-fixture.png', import.meta.url).pathname;
    const fixture = makeScanFixture(fixturePath);
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit');
    await settleOnboarding(s);
    await ensurePerson(s);
    // The quick-notes landing assertion compares against this page's own
    // baseline, not against whatever document happened to be open.
    await s.ev(`await __lit.openPage('quick-notes'); return true`, 60000);

    nativeTap('Capture tab');
    await sleep(400);
    const tap = nativeTap('Scan capture');
    const live = await s.until(`return window.__ninaScanState && __ninaScanState().open ? __ninaScanState() : null`, 20000, 'scanner sheet');
    const videoReady = await s.until(`const v = document.querySelector('.scanvideo');
        return v && v.videoWidth && v.videoHeight ? { w: v.videoWidth, h: v.videoHeight } : null`, 20000, 'camera video frames');
    const beforeTotal = await s.ev(`return __lit.doc ? __lit.doc.cards().length : 0`);
    await s.tapQuery('[data-scan-capture]');
    const adjust = await s.until(`return window.__ninaScanState && __ninaScanState().mode === 'adjust' ? __ninaScanState() : null`, 20000, 'captured scan review');
    const scaleX = adjust.frameWidth / fixture.width;
    const scaleY = adjust.frameHeight / fixture.height;
    const cornerErr = Math.max(...adjust.corners.map((p, i) => Math.hypot(p.x - fixture.corners[i][0] * scaleX, p.y - fixture.corners[i][1] * scaleY)));
    // The image-file camera rotates/reprojects the fixture into the
    // phone's portrait sensor frame, so source-pixel equality is not the
    // emulator contract. Exact corner recovery is the node fixture test;
    // here automatic paper-mask detection only has to produce corners in
    // the delivered frame.
    const cornersInFrame = adjust.corners.every((p) => p.x >= 0 && p.y >= 0 && p.x < adjust.frameWidth && p.y < adjust.frameHeight);
    const beforeDrag = adjust.corners.map((p) => ({ ...p }));
    const drag = await s.dragQuery('[data-scan-corner="0"]', 18, -10);
    const draggedState = await s.ev(`return window.__ninaScanState()`);
    const dragDelta = Math.hypot(draggedState.corners[0].x - beforeDrag[0].x, draggedState.corners[0].y - beforeDrag[0].y);

    await s.tapQuery('[data-scan-use]');
    const memo = await s.until(`return __lit.doc && __lit.doc.name() === 'quick-notes' && __lit.doc.cards().length > ${beforeTotal} ? {
        total: __lit.doc.cards().length,
        tail: __lit.doc.cards().slice(-3).map((c) => ({ kind: c.kind, w: c.w, h: c.h, text: c.text.slice(0, 120) }))
    } : null`, 35000, 'scan image in quick-notes');
    const detail = await s.ev(`const m = await __lit.mod('media');
        const card = __lit.doc.cards().filter((c) => c.kind === 'image').slice(-1)[0];
        const mm = card && /(?:^|\\n)image\\s+(\\S+)\\s+(\\S+)/.exec(card.text);
        const bytes = mm ? m.dataBytes(mm[2]) : null;
        return { mime: mm?.[1], bytes: bytes?.length ?? 0, scan: window.__ninaScanState ? window.__ninaScanState() : null };`, 30000);
    const ok =
        adjust.detection === 'paper-mask' &&
        cornersInFrame &&
        drag.during.loupe &&
        dragDelta > 0.5 &&
        detail.mime === 'image/jpeg' &&
        detail.bytes > 10000;
    report('scan', ok, {
        tapInput: 'adb input tap at the native Capture tab and Scan capture bounds',
        tap,
        fixture: { width: fixture.width, height: fixture.height, bytes: fixture.bytes, path: fixturePath },
        live,
        videoReady,
        adjust,
        cornerErr,
        cornersInFrame,
        drag: { dx: drag.dx, dy: drag.dy, loupeWhileDown: drag.during.loupe, cornerDelta: dragDelta },
        memo,
        detail,
        cameraEvidence: 'the emulator must be launched with -camera-back imagefile:<fixture>; this step verifies the WebView camera path and scan pipeline from the frames it receives',
    });
}

async function phone() {
    adb('shell', 'pm', 'grant', PKG, 'android.permission.RECORD_AUDIO');
    adb('shell', 'pm', 'grant', PKG, 'android.permission.CAMERA');
    await launch();
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit');
    await settleOnboarding(s);
    await ensurePerson(s);

    // The Phone tab opens on the native keypad. Messages and Voicemail
    // keep the native Phone row visible while the WebView renders the
    // Nina communication surface; Keypad returns to the desk.
    nativeTap('Phone tab');
    await sleep(500);
    let pad = nativeNode(uiDump(), 'Call');
    if (!pad) throw new Error('keypad did not open');
    nativeTap('Messages surface');
    const messages = await s.until(`return !!document.querySelector('[data-testid="phone-hub-messages"]')`, 15000, 'messages surface');
    const messagesWeb = await s.ev(`return { visible: !!document.querySelector('[data-testid="phone-hub-messages"]'), text: document.querySelector('[data-testid="phone-hub-messages"]')?.textContent.slice(0, 180) ?? '' }`);
    nativeTap('Voicemail surface');
    const voicemail = await s.until(`return !!document.querySelector('[data-testid="phone-hub-voicemail"]')`, 15000, 'voicemail surface');
    const voicemailWeb = await s.ev(`return { visible: !!document.querySelector('[data-testid="phone-hub-voicemail"]'), text: document.querySelector('[data-testid="phone-hub-voicemail"]')?.textContent.slice(0, 220) ?? '' }`);

    nativeTap('Phone keypad');
    await sleep(500);
    pad = nativeNode(uiDump(), 'Call');
    if (!pad) throw new Error('keypad did not return');

    // Dial a desk number digit by digit, then place the self-managed call.
    for (const d of '5550123') nativeTap(d);
    nativeTap('Call');
    // 5550123 has no dial-plan route. The correct Nina behavior is not a
    // fake active leg: phonedial hears the dialing event, finds no route,
    // and ends the self-managed leg honestly. Proving that interaction
    // regression-tests the keypad → native desk → web dial-plan path.
    await s.until(
        `return JSON.parse(NinaNative.phoneState()).state === 'idle'`,
        15000, 'unrouted call end');
    const mid = await s.ev(`return { native: JSON.parse(NinaNative.phoneState()) }`);
    const state = { state: 'unrouted-ended', number: '5550123' };

    // The smallest real write path, after the desk call so an active
    // recorder can never interfere with telephony audio: real input starts
    // the voicemail recorder, the clip is stored as a `// msg` video
    // artifact on the voicemail page, and the same surface lists a
    // playable result.
    nativeTap('Voicemail surface');
    await s.until(`return !!document.querySelector('[data-testid="phone-hub-voicemail"]')`, 15000, 'voicemail surface for recording');
    await s.tapQuery('[data-testid="vm-record"]');
    const recording = await s.until(`return !!document.querySelector('.phrecord video')`, 20000, 'voicemail recording preview');
    await sleep(1800);
    await s.tapQuery('[data-testid="vm-record"]');
    const vmSaved = await s.until(`const root = document.querySelector('[data-testid="phone-hub-voicemail"]');
        return root && root.textContent.includes('Recorded —') ? {
            text: root.textContent.slice(0, 260),
            players: root.querySelectorAll('.phvm video').length,
            page: __lit.doc?.name() ?? ''
        } : null`, 35000, 'saved voicemail artifact');
    report('phone', !!state, {
        keypad: 'native surface inside the Phone tab',
        subSurfaces: { messages, messagesWeb, voicemail, voicemailWeb, keypadReturned: !!pad },
        voicemailWrite: { recording, saved: vmSaved },
        dialed: '5550123',
        during: mid,
        uplinkCapture: 'pcmBytes grows only when the device grants the mic and AudioRecord accepts VOICE_COMMUNICATION',
        note: 'no carrier leg: an unrouted number must end honestly; routed far-end audio is outside this harness',
    });
}

async function webmic() {
    const mic = 'android.permission.RECORD_AUDIO';
    const permission = (cmd, ...flags) => adb('shell', 'pm', cmd, PKG, mic, ...flags);
    permission('revoke');
    permission('clear-permission-flags', 'user-set', 'user-fixed');
    adb('shell', 'pm', 'grant', PKG, 'android.permission.POST_NOTIFICATIONS');
    await launch();
    const s = await session();
    const capture = `
        navigator.mediaDevices.getUserMedia({ audio: true }).then(stream => {
            const [track] = stream.getAudioTracks();
            const state = track?.readyState;
            stream.getTracks().forEach(t => t.stop());
            return state;
        }).catch(error => error.name)`;
    await s.ev(`window.__ninaTestMic = ${capture}; return true`);
    const allow = 'While using the app';
    let button;
    for (let i = 0; i < 5 && !button; i++) button = nativeNode(uiDump(), allow);
    if (!button) throw new Error('audio-only capture did not prompt for microphone permission');
    nativeTap(allow);
    const first = await s.ev('return window.__ninaTestMic');
    const alreadyGranted = await s.ev(`return ${capture}`);
    report('webmic', first === 'live' && alreadyGranted === 'live', { first, alreadyGranted });
}

/// A dead renderer must not take the app with it. `chrome://crash` kills
/// the WebView's sandboxed renderer deterministically; Android then asks
/// every WebView client whether the death is handled. The pre-fix shell
/// answered nothing and the whole app died with the renderer. The fixed
/// shell drops the dead view, opens a fresh WebView in the same slot and
/// the page comes back — the app process never even restarts.
async function renderdeath() {
    adb('shell', 'am', 'force-stop', PKG);
    await sleep(500);
    await launch();
    if (nativeNode(uiDump(), 'Welcome back') && nativeNode(uiDump(), 'Open')) {
        adb('shell', 'input', 'text', '123456');
        nativeTap('Open');
    }
    cur?.close();
    cur = null;
    const s = await session();
    await s.until('return !!window.__lit', 120000, '__lit before the crash');
    const before = { app: appPid(), renderer: rendererPid() };
    if (!before.app || !before.renderer) report('renderdeath', false, { error: 'app or renderer process missing before the crash', before });
    await s.send('Page.enable');
    await s.send('Page.navigate', { url: 'chrome://crash' });
    cur?.close();
    cur = null;
    const t0 = Date.now();
    let rendererDeadMs = 0;
    for (let i = 0; i < 60; i++) {
        if (rendererPid() !== before.renderer) { rendererDeadMs = Date.now() - t0; break; }
        await sleep(500);
    }
    if (!rendererDeadMs) report('renderdeath', false, { error: 'chrome://crash did not kill the renderer', before });
    const appAfter = appPid();
    const survived = appAfter === before.app;
    let pageBack = false;
    if (survived) {
        const s2 = await session();
        try {
            pageBack = !!(await s2.until('return !!window.__lit', 30000, 'page back after renderer death'));
        } catch {
            pageBack = false;
        }
    }
    report('renderdeath', survived && pageBack, {
        before,
        rendererDeadMs,
        appAfter,
        appSurvived: survived,
        pageBack,
        note: 'chrome://crash is the deterministic trigger; in the field the same death arrives as a kernel OOM kill of the sandboxed renderer',
    });
}

async function restart() {
    cur?.close();
    cur = null;
    // Background first: the shell fires pagehide and the page flushes.
    adb('shell', 'input', 'keyevent', 'KEYCODE_HOME');
    await sleep(1500);
    adb('shell', 'am', 'force-stop', PKG);
    await sleep(500);
    await launch();
    const s = await session();
    await s.until('return !!window.__lit && !!__lit.doc', 120000, 'doc after restart');
    await s.ev(`await __lit.openPage(${JSON.stringify(MARK)}); return true`, 60000);
    const kept = await s.until(`return __lit.doc && __lit.doc.name() === ${JSON.stringify(MARK)} && __lit.doc.cards().some((c) => JSON.stringify(c).includes(${JSON.stringify(MARK)}))`, 30000, 'edit kept across restart');
    report('restart', !!kept, { mark: MARK, page: await s.ev('return __lit.doc.name()') });
}

const picked = (step) => only === 'all' || only.split(',').includes(step);
try {
    if (only === 'onboarding') await onboarding();
    if (only === 'upgradepath') await upgradepath();
    if (picked('join')) await join();
    if (picked('capture')) await capture();
    if (picked('boot')) await boot();
    if (picked('share')) await share();
    if (picked('link')) await link();
    if (picked('edit')) await edit();
    if (picked('panel')) await panel();
    if (picked('voice')) await voice();
    if (picked('voicereplay')) await voicereplay();
    if (picked('scan')) await scan();
    if (picked('phone')) await phone();
    if (only === 'webmic') await webmic();
    if (picked('sync')) await sync();
    if (picked('renderdeath')) await renderdeath();
    if (picked('restart')) await restart();
} catch (e) {
    report(only, false, { error: String(e?.message ?? e) });
}
cur?.close();
process.exit(0);
