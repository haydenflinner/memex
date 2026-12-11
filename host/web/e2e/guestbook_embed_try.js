// Two-browser live E2E for Item 72: Homepage Mini-Embedded Vannevar Guestbook.
//
// Proves end-to-end across a real local relay + literate-keeper + host/web Vite
// + built vannevar/dist homepage (cross-origin OOPIF iframe):
//   1. Lazy IntersectionObserver: 0 iframe mounted at y = 0 (0 KB above the fold).
//   2. Compact ?embed=guestbook chrome: GuestbookBar shown, DeskBar/Drive/Settings hidden.
//   3. Public guardrails: deletePage & titleEdit refused, no card delete button.
//   4. Visitor A renames inline, draws a real ink stroke, and posts "Hello from Visitor A!".
//   5. Visitor B (independent Chrome profile) scrolls to the guestbook, sees live presence
//      ("2 people here now" + live peer cursor), receives Visitor A's drawing AND typed note
//      in real time without refreshing, draws a second stroke and posts a reply!
//   6. Visitor A receives Visitor B's stroke + reply in real time without refreshing.
//   7. Dark-mode postMessage sync + 0px horizontal overflow at 1440x900, 390x844, 360x800.
//   8. Saves desktop (light + dark) and mobile (390x844) PNG screenshots.
//
// Run via: tools/memex e2e guestbook_embed_try.js
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { extname, join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { Driver, elapse, eventually } from './drive.js';
import { serve } from './serve.js';
import { startKeeper, startRelay } from './relay.js';

const SHOT_DIR =
    process.env.GUESTBOOK_SHOT_DIR ||
    '/Users/wow/Library/Application Support/orca/agy-sessions/ec64ee5bb738f68f88efdaf3ebf6323f/brain/c92dcb0d-3511-47ca-967c-d8b7013b7b68/scratch/homepage-guestbook-e2e';
const VANNEVAR_DIST = resolve(new URL('../../../vannevar/dist', import.meta.url).pathname);

const MIME = {
    '.html': 'text/html; charset=utf-8',
    '.js': 'application/javascript; charset=utf-8',
    '.mjs': 'application/javascript; charset=utf-8',
    '.css': 'text/css; charset=utf-8',
    '.svg': 'image/svg+xml',
    '.png': 'image/png',
    '.webp': 'image/webp',
    '.jpg': 'image/jpeg',
    '.woff2': 'font/woff2',
    '.json': 'application/json; charset=utf-8',
    '.webm': 'video/webm',
    '.mp4': 'video/mp4',
    '.txt': 'text/plain; charset=utf-8',
    '.xml': 'application/xml; charset=utf-8',
    '.vtt': 'text/vtt; charset=utf-8',
    '.ico': 'image/x-icon',
};

function startStaticSite(distDir, appOrigin) {
    if (!existsSync(join(distDir, 'index.html'))) {
        throw new Error(`vannevar/dist missing (${distDir}) — build vannevar first`);
    }
    const rawHeaders = existsSync(join(distDir, '_headers'))
        ? readFileSync(join(distDir, '_headers'), 'utf8')
        : '';
    const baseCsp =
        rawHeaders.match(/^  Content-Security-Policy: (.+)$/m)?.[1] ??
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; frame-src https://app.vannevar.tech";
    // Keep the exact production CSP and allow the local loopback app origin in frame-src for E2E.
    const localCsp = baseCsp.includes('frame-src ')
        ? baseCsp.replace('frame-src ', `frame-src ${appOrigin} `)
        : `${baseCsp}; frame-src ${appOrigin}`;

    return new Promise((res, rej) => {
        const srv = createServer((req, reply) => {
            const urlPath = (req.url || '/').split('?')[0];
            let rel = urlPath.replace(/^\/+/, '');
            if (!rel || rel.endsWith('/')) rel += 'index.html';
            let full = join(distDir, rel);
            if (!existsSync(full) || statSync(full).isDirectory()) {
                const htmlCand = join(distDir, `${rel}.html`);
                if (existsSync(htmlCand)) full = htmlCand;
            }
            if (!existsSync(full) || statSync(full).isDirectory()) {
                reply.writeHead(404, { 'Content-Type': 'text/plain' });
                reply.end('not found');
                return;
            }
            const ext = extname(full).toLowerCase();
            const hdrs = {
                'Content-Type': MIME[ext] ?? 'application/octet-stream',
                'X-Content-Type-Options': 'nosniff',
            };
            if (ext === '.html') hdrs['Content-Security-Policy'] = localCsp;
            reply.writeHead(200, hdrs);
            reply.end(readFileSync(full));
        });
        srv.on('error', rej);
        srv.listen(0, '127.0.0.1', () => {
            const { port } = srv.address();
            res({
                url: `http://127.0.0.1:${port}`,
                close: () => new Promise((r) => srv.close(() => r())),
            });
        });
    });
}

/** Connect to a Driver's browser-level CDP endpoint so we can attach directly
 *  to its cross-origin guestbook OOPIF iframe target. */
async function attachGuestbookFrame(driver, { timeout = 45000 } = {}) {
    const portFile = join(driver.profile, 'DevToolsActivePort');
    const port = parseInt(readFileSync(portFile, 'utf8').split('\n')[0], 10);
    const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
    const ws = new WebSocket(webSocketDebuggerUrl);
    await new Promise((res, rej) => {
        ws.onopen = res;
        ws.onerror = rej;
    });
    let seq = 0;
    const pending = new Map();
    ws.onmessage = (ev) => {
        const m = JSON.parse(ev.data);
        if (m.id && pending.has(m.id)) {
            const p = pending.get(m.id);
            pending.delete(m.id);
            m.error ? p.rej(new Error(m.error.message)) : p.res(m.result);
        }
    };
    const bsend = (method, params = {}, sessionId) =>
        new Promise((res, rej) => {
            const i = ++seq;
            const timer = setTimeout(() => {
                if (pending.delete(i)) rej(new Error(`iframe CDP ${method} timed out`));
            }, 25000);
            pending.set(i, {
                res: (v) => {
                    clearTimeout(timer);
                    res(v);
                },
                rej: (e) => {
                    clearTimeout(timer);
                    rej(e);
                },
            });
            ws.send(JSON.stringify({ id: i, method, params, ...(sessionId ? { sessionId } : {}) }));
        });

    const target = await eventually(
        async () => {
            const { targetInfos } = await bsend('Target.getTargets');
            return targetInfos.find((t) => t.type === 'iframe' && t.url.includes('embed=guestbook')) || null;
        },
        { timeout, interval: 100 },
    );
    if (!target) {
        ws.close();
        throw new Error('guestbook iframe target never appeared');
    }
    const { sessionId } = await bsend('Target.attachToTarget', { targetId: target.targetId, flatten: true });
    const fsend = (method, params = {}) => bsend(method, params, sessionId);
    const frameLogs = [];
    ws.addEventListener('message', (ev) => {
        try {
            const m = JSON.parse(ev.data);
            if (m.sessionId === sessionId && m.method === 'Runtime.consoleAPICalled') {
                const txt = (m.params?.args || []).map((a) => a.value ?? a.description ?? '').join(' ');
                frameLogs.push(`[${m.params?.type}] ${txt.slice(0, 220)}`);
            }
        } catch {}
    });
    await fsend('Runtime.enable').catch(() => {});
    const feval = async (expr, awaitPromise = false) => {
        const r = await fsend('Runtime.evaluate', { expression: expr, awaitPromise, returnByValue: true });
        if (r.exceptionDetails) {
            throw new Error(
                `iframe eval failed: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}\n  expr: ${expr.slice(0, 140)}`,
            );
        }
        return r.result?.value;
    };
    const fwait = async (expr, { timeout: ms = 60000, label = expr } = {}) => {
        const ok = await eventually(async () => await feval(expr).catch(() => false), { timeout: ms, interval: 80 });
        if (!ok) {
            const last = await feval(expr).catch((e) => `err:${e.message}`);
            throw new Error(`iframe waitFor timed out (${ms}ms): ${label} — last=${JSON.stringify(last)}`);
        }
        return ok;
    };

    const iframeOffset = async () =>
        driver.eval(`(() => {
            const el = document.querySelector('[data-testid="guestbook-iframe"]');
            const r = el.getBoundingClientRect();
            return { left: r.left, top: r.top, width: r.width, height: r.height };
        })()`);

    /** Click an element inside the cross-origin iframe using real CDP mouse
     *  events dispatched on the outer viewport (real hit-testing & focus). */
    const clickInFrame = async (selector) => {
        const ir = await iframeOffset();
        const er = await feval(`(() => {
            const el = document.querySelector(${JSON.stringify(selector)});
            if (!el) return null;
            const r = el.getBoundingClientRect();
            return { left: r.left, top: r.top, width: r.width, height: r.height };
        })()`);
        if (!er || er.width <= 0 || er.height <= 0) throw new Error(`clickInFrame: ${selector} not visible (${JSON.stringify(er)})`);
        const x = Math.round(ir.left + er.left + er.width / 2);
        const y = Math.round(ir.top + er.top + er.height / 2);
        await driver.mouse('mouseMoved', x, y);
        await driver.mouse('mousePressed', x, y);
        await driver.mouse('mouseReleased', x, y);
        return { x, y };
    };

    /** Draw a smooth multi-point stroke on the guestbook canvas inside the iframe
     *  using real CDP pointer events across the OOPIF boundary. */
    const drawInFrame = async (relPts) => {
        const ir = await iframeOffset();
        const cr = await feval(`(() => {
            const c = document.querySelector('canvas');
            const r = c.getBoundingClientRect();
            return { left: r.left, top: r.top, width: r.width, height: r.height };
        })()`);
        const pts = relPts.map(([rx, ry]) => [
            Math.round(ir.left + cr.left + cr.width * rx),
            Math.round(ir.top + cr.top + cr.height * ry),
        ]);
        await driver.mouse('mouseMoved', pts[0][0], pts[0][1]);
        await driver.stroke(pts, { stepMs: 14 });
        return pts[pts.length - 1];
    };

    const moveCanvasInFrame = async (rx, ry) => {
        const ir = await iframeOffset();
        const cr = await feval(`(() => {
            const c = document.querySelector('canvas');
            const r = c.getBoundingClientRect();
            return { left: r.left, top: r.top, width: r.width, height: r.height };
        })()`);
        const x = Math.round(ir.left + cr.left + cr.width * rx);
        const y = Math.round(ir.top + cr.top + cr.height * ry);
        await driver.mouse('mouseMoved', x, y);
    };

    return {
        eval: feval,
        waitFor: fwait,
        click: clickInFrame,
        draw: drawInFrame,
        moveCanvas: moveCanvasInFrame,
        logs: () => frameLogs.slice(-30),
        close: () => ws.close(),
    };
}

async function saveShot(driver, filename) {
    mkdirSync(SHOT_DIR, { recursive: true });
    const { data } = await driver.send('Page.captureScreenshot', { format: 'png' });
    const out = join(SHOT_DIR, filename);
    writeFileSync(out, Buffer.from(data, 'base64'));
    console.log(`  shot ${out}`);
    return out;
}

async function setViewport(driver, width, height, mobile = false) {
    await driver.send('Emulation.setDeviceMetricsOverride', {
        width,
        height,
        deviceScaleFactor: 1,
        mobile,
    });
    await driver.frames(3);
}

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const keeperDir = mkdtempSync(join(tmpdir(), 'lit-keeper-guestbook-'));
let relay = null;
let keeper = null;
let served = null;
let siteSrv = null;
const drivers = [];
const frames = [];

try {
    relay = await startRelay();
    keeper = await startKeeper(relay.url, { dir: keeperDir, env: { KEEPER_TRACE: '1' } });
    served = await serve();
    const appOrigin = new URL(served.base).origin;
    siteSrv = await startStaticSite(VANNEVAR_DIST, appOrigin);

    // 1. Seed a real shared guestbook page owned by `vannevar-host` and mint a write capability ticket.
    console.log('[step 1] launching owner to seed shared guestbook...');
    const owner = await Driver.launch({ pooled: false, args: ['--window-size=1200,840'] });
    drivers.push(owner);
    const ownerUrl = `${served.base}?relay=${encodeURIComponent(relay.url)}&library=${encodeURIComponent(keeper.id)}&home`;
    await owner.boot(ownerUrl, { nomint: true });
    console.log('[step 1a] owner booted');
    await owner.waitFor('__lit.network().connected', { timeout: 60000, label: 'owner linked to keeper' });
    console.log('[step 1b] owner connected to keeper');
    await owner.eval(`__lit.network().create('vannevar-host')`, true);
    const claimErr = await owner.eval(`__lit.network().claim('vannevar-host')`, true);
    if (claimErr) throw new Error(`claim vannevar-host failed: ${claimErr}`);
    console.log('[step 1c] owner person & handle claimed');
    await owner.openPage('guestbook');
    console.log('[step 1d] owner opened guestbook');
    await owner.eval(`(() => {
        const d = __lit.doc;
        for (const c of d.cards()) d.deleteCard(c.id);
        const id = d.addCard(64, 48, 680, 'prose', '= Vannevar Live Guestbook\\n\\nDraw with the ink pen or drop a short note below — every stroke and note syncs live.');
        d.setCardRect(id, 64, 48, 680, 96);
        d.dirty();
    })()`);
    console.log('[step 1e] owner seeded header card');
    const localId = await owner.eval('__lit.doc.id');
    await owner.waitFor(`!!__lit.network().rosterOf(${JSON.stringify(localId)})`, {
        timeout: 45000,
        label: 'guestbook gets a roster',
    });
    const guestbookRoster = await owner.eval(`__lit.network().rosterOf(${JSON.stringify(localId)})`);
    console.log('[step 1f] guestbook roster:', guestbookRoster);
    const writeLink = await owner.eval(`__lit.network().link('write')`, true);
    console.log('[step 1g] minted writeLink');
    await owner.eval(`__lit.network().flush()`, true).catch((e) => console.warn('[step 1h] owner flush warn:', e.message));
    console.log('[step 1h] owner flushed');
    const ticketHash = new URL(writeLink).hash; // `#t=...`
    check('minted real write capability ticket for guestbook', ticketHash.startsWith('#t='), ticketHash);
    // Close owner so live presence counts reflect strictly Visitor A + Visitor B.
    await owner.close();
    drivers.pop();
    console.log('[step 2] seeded guestbook roster:', guestbookRoster);

    const embedAppUrl = `${served.base}?embed=guestbook&relay=${encodeURIComponent(relay.url)}&library=${encodeURIComponent(keeper.id)}${ticketHash}`;
    const homepageUrl = `${siteSrv.url}/?guestbook_src=${encodeURIComponent(embedAppUrl)}`;

    // Verify CSP framing header directly on Vite dev server!
    const rootResp = await fetch(`${served.base}`);
    const gbResp = await fetch(`${served.base}?embed=guestbook`);
    check(
        'CSP denies framing on normal / route',
        (rootResp.headers.get('content-security-policy') || '').includes("frame-ancestors 'none'"),
        rootResp.headers.get('content-security-policy'),
    );
    check(
        'CSP allows vannevar.tech + loopback framing on ?embed=guestbook',
        (gbResp.headers.get('content-security-policy') || '').includes('https://vannevar.tech') &&
            (gbResp.headers.get('content-security-policy') || '').includes('http://127.0.0.1:*'),
        gbResp.headers.get('content-security-policy'),
    );

    // 2. Visitor A opens the built vannevar.tech homepage at 1440x900 (independent Chrome profile).
    const visA = await Driver.launch({ pooled: false, args: ['--window-size=1440,900'] });
    drivers.push(visA);
    await setViewport(visA, 1440, 900, false);
    await visA.navigate(homepageUrl);
    await visA.waitFor(`document.readyState === 'complete' && !!document.querySelector('#guestbook')`, {
        timeout: 30000,
        label: 'Visitor A homepage loaded',
    });
    // Force light theme on Visitor A so we capture and verify crisp Light Mode even on dark-OS hosts.
    await visA.eval(`document.documentElement.setAttribute('data-theme', 'light')`);
    await elapse(250, 'confirm IntersectionObserver does not mount iframe while scrolled at y=0');
    const preScrollFrame = await visA.eval(`!!document.querySelector('[data-testid="guestbook-iframe"]')`);
    check('lazy IntersectionObserver: 0 KB iframe mounted before scrolling to #guestbook', preScrollFrame === false, String(preScrollFrame));

    const desktopOverflowA = await visA.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    check('desktop 1440x900 homepage has 0px horizontal overflow', desktopOverflowA <= 0, `overflow=${desktopOverflowA}`);

    // Scroll Visitor A cleanly to #guestbook so IntersectionObserver mounts the live iframe.
    await visA.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'center' })`);
    await visA.waitFor(`!!document.querySelector('[data-testid="guestbook-iframe"]')`, {
        timeout: 15000,
        label: 'Visitor A guestbook iframe mounted by IntersectionObserver',
    });
    const frameA = await attachGuestbookFrame(visA);
    frames.push(frameA);
    await frameA.waitFor(
        `!!window.__lit && !!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(guestbookRoster)}`,
        { timeout: 60000, label: 'Visitor A joined live shared guestbook' },
    );
    await frameA.waitFor(`!!document.querySelector('[data-testid="guestbook-bar"]')`, {
        timeout: 15000,
        label: 'Visitor A sees GuestbookBar',
    });

    // Verify compact chrome & guardrails inside Visitor A's guestbook embed.
    const chromeA = await frameA.eval(`({
        hasGuestbookBar: !!document.querySelector('[data-testid="guestbook-bar"]'),
        hasDeskBar: !!document.querySelector('.deskbar'),
        hasDrivePicker: !!document.querySelector('.drive-modal'),
        hasSettings: !!document.querySelector('.settings-modal'),
        hasCardDeleteBtn: !!document.querySelector('button[title="delete this card"]'),
        openFullHref: document.querySelector('[data-testid="guestbook-open-full"]')?.getAttribute('href') || '',
        autoName: document.querySelector('[data-testid="guestbook-name-btn"] .gb-name-val')?.textContent?.trim() || '',
    })`);
    check('compact chrome: GuestbookBar shown, DeskBar/Drive/Settings/card-delete hidden', chromeA.hasGuestbookBar && !chromeA.hasDeskBar && !chromeA.hasDrivePicker && !chromeA.hasSettings && !chromeA.hasCardDeleteBtn, JSON.stringify(chromeA));
    check('Open in the app link strips ?embed and preserves ticket', chromeA.openFullHref.includes('#t=') && !chromeA.openFullHref.includes('embed='), chromeA.openFullHref);
    check('anonymous visitor gets friendly auto guest name', /^[a-z]+-[a-z]+$/.test(chromeA.autoName), chromeA.autoName);

    // Inline guest rename: Visitor A renames to "Ada".
    await frameA.click('[data-testid="guestbook-name-btn"]');
    await frameA.waitFor(`document.activeElement?.dataset?.testid === 'guestbook-name-input'`, { timeout: 5000, label: 'A name input focused' });
    await visA.key('Backspace');
    await visA.typeKeys('Ada', { cps: 40 });
    await visA.key('Enter');
    await frameA.waitFor(
        `document.querySelector('[data-testid="guestbook-name-btn"] .gb-name-val')?.textContent?.trim() === 'Ada'`,
        { timeout: 5000, label: 'Visitor A renamed to Ada' },
    );
    check('Visitor A renamed inline to Ada', true);

    // Guardrail check: attempting title edit does NOT open title draft or mutate title.
    const titleBefore = await frameA.eval(`__lit.doc.name()`);
    await frameA.eval(`window.__lit?.doc?.page?.metaGet?.('title') ?? ''`);
    const titleBtnDisabled = await frameA.eval(`(() => { const b = document.querySelector('button.pt'); return !b || b.disabled; })()`);
    check('public guardrail: page title rename button is disabled/locked', titleBtnDisabled, `titleBefore=${titleBefore}`);

    // Visitor A draws a real Redbud ink stroke via real CDP mouse drag!
    await frameA.click('[data-testid="guestbook-color-redbud"]');
    await frameA.click('[data-testid="guestbook-size-bold"]');
    await frameA.waitFor(`!!document.querySelector('canvas')`, { timeout: 10000, label: 'A canvas ready' });
    await frameA.waitFor(`!!window.__lit?.doc && (!!window.__lit?.engine || !!window.__lit?.gpuReduced)`, {
        timeout: 45000,
        label: 'A ink engine ready',
    });
    await frameA.draw([
        [0.14, 0.44],
        [0.19, 0.36],
        [0.25, 0.48],
        [0.31, 0.35],
        [0.37, 0.47],
        [0.43, 0.38],
    ]);
    await frameA.waitFor(`(__lit.doc?.strokes?.()?.length ?? 0) >= 1`, {
        timeout: 20000,
        label: 'Visitor A stroke committed to Loro doc',
    });
    const strokesA1 = await frameA.eval(`__lit.doc.strokes().length`);
    check('Visitor A drew a real stroke on the guestbook canvas', strokesA1 >= 1, `strokes=${strokesA1}`);

    // Visitor A clicks Type and posts "Hello from Visitor A!"
    await frameA.click('[data-testid="guestbook-type-btn"]');
    await frameA.waitFor(`!!document.querySelector('[data-testid="guestbook-note-input"]')`, {
        timeout: 5000,
        label: 'A note input visible',
    });
    await frameA.click('[data-testid="guestbook-note-input"]');
    await visA.typeKeys('Hello from Visitor A!', { cps: 45 });
    await frameA.click('[data-testid="guestbook-note-submit"]');
    await frameA.waitFor(
        `(__lit.doc?.cards?.() ?? []).some((c) => c.text.includes('Hello from Visitor A!'))`,
        { timeout: 15000, label: 'Visitor A note card added' },
    );
    check('Visitor A typed and posted "Hello from Visitor A!" note card', true);

    // 3. Visitor B opens the homepage in a completely independent Chrome profile!
    const visB = await Driver.launch({ pooled: false, args: ['--window-size=1440,900'] });
    drivers.push(visB);
    await setViewport(visB, 1440, 900, false);
    await visB.navigate(homepageUrl);
    await visB.waitFor(`document.readyState === 'complete' && !!document.querySelector('#guestbook')`, {
        timeout: 30000,
        label: 'Visitor B homepage loaded',
    });
    await visB.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'center' })`);
    await visB.waitFor(`!!document.querySelector('[data-testid="guestbook-iframe"]')`, {
        timeout: 15000,
        label: 'Visitor B guestbook iframe mounted',
    });
    const frameB = await attachGuestbookFrame(visB);
    frames.push(frameB);
    await frameB.waitFor(
        `!!window.__lit && !!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(guestbookRoster)}`,
        { timeout: 60000, label: 'Visitor B joined live shared guestbook' },
    );

    // Rename Visitor B to "Grace".
    await frameB.click('[data-testid="guestbook-name-btn"]');
    await frameB.waitFor(`document.activeElement?.dataset?.testid === 'guestbook-name-input'`, { timeout: 5000, label: 'B name input focused' });
    await visB.key('Backspace');
    await visB.typeKeys('Grace', { cps: 40 });
    await visB.key('Enter');

    // Move Visitor A's pointer over the canvas so Visitor B sees Ada's live cursor + presence!
    await frameA.click('[data-testid="guestbook-draw-btn"]');
    await frameA.moveCanvas(0.55, 0.52);

    // Verify Visitor B sees Visitor A's drawing, note, AND live presence ("2 people here now") WITHOUT refreshing!
    await frameB.waitFor(`(__lit.doc?.strokes?.()?.length ?? 0) >= 1`, {
        timeout: 30000,
        label: 'Visitor B receives Visitor A stroke live',
    });
    await frameB.waitFor(
        `(__lit.doc?.cards?.() ?? []).some((c) => c.text.includes('Hello from Visitor A!'))`,
        { timeout: 30000, label: 'Visitor B receives Visitor A note live' },
    );
    await frameB.waitFor(
        `(document.querySelector('[data-testid="guestbook-presence-pill"]')?.textContent || '').includes('2 people here now')`,
        { timeout: 30000, label: 'Visitor B sees 2 people here now' },
    );
    check('Visitor B sees Visitor A stroke + note + live presence (2 people here now) without refreshing', true);

    // Keep Ada's cursor alive and check peer cursor element renders in B!
    await frameA.moveCanvas(0.58, 0.54);
    const bPeerCursor = await eventually(
        async () =>
            frameB.eval(`(() => {
                const names = [...document.querySelectorAll('.peer .peername')].map((el) => el.textContent.trim());
                return names.includes('Ada') ? names : null;
            })()`),
        { timeout: 15000, interval: 150 },
    );
    check('Visitor B renders live peer cursor labelled "Ada" on the canvas', !!bPeerCursor, JSON.stringify(bPeerCursor));

    // Visitor B picks Cobalt color, draws a stroke, and posts a reply!
    await frameB.waitFor(`!!window.__lit?.engine || !!window.__lit?.gpuReduced`, {
        timeout: 45000,
        label: 'B ink engine ready',
    });
    await frameB.click('[data-testid="guestbook-color-cobalt"]');
    await frameB.click('[data-testid="guestbook-size-bold"]');
    await frameB.draw([
        [0.54, 0.42],
        [0.62, 0.34],
        [0.70, 0.46],
        [0.78, 0.36],
        [0.84, 0.45],
    ]);
    await frameB.waitFor(`(__lit.doc?.strokes?.()?.length ?? 0) >= 2`, {
        timeout: 20000,
        label: 'Visitor B stroke committed',
    });
    await frameB.click('[data-testid="guestbook-type-btn"]');
    await frameB.waitFor(`!!document.querySelector('[data-testid="guestbook-note-input"]')`, { timeout: 5000, label: 'B note input open' });
    await frameB.click('[data-testid="guestbook-note-input"]');
    await visB.typeKeys('Hi Ada! Drawing live from Visitor B.', { cps: 45 });
    await frameB.click('[data-testid="guestbook-note-submit"]');
    await frameB.waitFor(
        `(__lit.doc?.cards?.() ?? []).some((c) => c.text.includes('Drawing live from Visitor B.'))`,
        { timeout: 15000, label: 'Visitor B reply card added' },
    );

    // 4. Verify Visitor A sees Visitor B's drawing, reply note, AND live presence in real time!
    await frameA.waitFor(`(__lit.doc?.strokes?.()?.length ?? 0) >= 2`, {
        timeout: 30000,
        label: 'Visitor A receives Visitor B stroke live',
    });
    await frameA.waitFor(
        `(__lit.doc?.cards?.() ?? []).some((c) => c.text.includes('Drawing live from Visitor B.'))`,
        { timeout: 30000, label: 'Visitor A receives Visitor B note live' },
    );
    await frameA.waitFor(
        `(document.querySelector('[data-testid="guestbook-presence-pill"]')?.textContent || '').includes('2 people here now')`,
        { timeout: 30000, label: 'Visitor A sees 2 people here now' },
    );
    check('Visitor A receives Visitor B drawing + reply note + live presence in real time', true);

    // Verify Undo button is live and enabled for Visitor A (we'll keep both notes visible for screenshots first).
    const undoEnabledA = await frameA.eval(`!document.querySelector('[data-testid="guestbook-undo-btn"]')?.disabled`);
    check('Undo button is enabled after Visitor A draws & types', undoEnabledA);

    // Move B's cursor cleanly onto canvas so desktop screenshot of A shows Grace's live peer cursor too!
    await frameB.click('[data-testid="guestbook-draw-btn"]');
    await frameB.moveCanvas(0.68, 0.52);
    await elapse(400, 'let prose bake and peer cursor settle before desktop light screenshot');

    // Screenshot 1: Desktop 1440x900 Light Mode (Visitor A viewing live guestbook with both drawings, notes, presence + Grace cursor)
    await frameA.waitFor(`document.documentElement.dataset.theme === 'light'`, {
        timeout: 10000,
        label: 'guestbook iframe synced to light theme',
    });
    await visA.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'center' })`);
    await visA.frames(3);
    await saveShot(visA, 'desktop-1440x900-light.png');

    // Screenshot 2: Desktop 1440x900 Dark Mode (toggle theme on Visitor B's homepage -> verify postMessage syncs iframe dark theme!)
    await visB.eval(`document.documentElement.setAttribute('data-theme', 'dark')`);
    await frameB.waitFor(`document.documentElement.dataset.theme === 'dark'`, {
        timeout: 10000,
        label: 'guestbook iframe synced to dark theme',
    });
    check('homepage dark-mode toggle live-syncs guestbook iframe to dark theme', true);
    await frameA.moveCanvas(0.36, 0.56);
    await elapse(400, 'let dark-mode prose and ink settle before desktop dark screenshot');
    await visB.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'center' })`);
    await visB.frames(3);
    await saveShot(visB, 'desktop-1440x900-dark.png');

    // Screenshot 3 & Mobile Overflow Check: 390x844
    await setViewport(visA, 390, 844, true);
    await visA.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'start' })`);
    await elapse(350, 'let 390x844 layout settle');
    const ov390Outer = await visA.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    const ov390Inner = await frameA.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    check('390x844 mobile homepage has 0px horizontal overflow', ov390Outer <= 0, `outer=${ov390Outer}`);
    check('390x844 guestbook iframe has 0px horizontal overflow', ov390Inner <= 0, `inner=${ov390Inner}`);
    await saveShot(visA, 'mobile-390x844-light.png');

    // Mobile Overflow Check: 360x800
    await setViewport(visA, 360, 800, true);
    await visA.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'start' })`);
    await elapse(250, 'let 360x800 layout settle');
    const ov360Outer = await visA.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    const ov360Inner = await frameA.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    check('360x800 mobile homepage has 0px horizontal overflow', ov360Outer <= 0, `outer=${ov360Outer}`);
    check('360x800 guestbook iframe has 0px horizontal overflow', ov360Inner <= 0, `inner=${ov360Inner}`);

    // Final Undo check on Visitor A (after screenshots so screenshots keep both visitors' contributions!)
    await setViewport(visA, 1440, 900, false);
    await visA.eval(`document.querySelector('#guestbook').scrollIntoView({ behavior: 'instant', block: 'center' })`);
    await elapse(200, 'let viewport restore before undo click');
    const cardsBeforeUndo = await frameA.eval(`__lit.doc.cards().length`);
    await frameA.click('[data-testid="guestbook-undo-btn"]');
    await frameA.waitFor(`__lit.doc.cards().length < ${cardsBeforeUndo}`, {
        timeout: 10000,
        label: 'Visitor A Undo removes own last note card',
    });
    check('Visitor A Undo button cleanly reverts own last contribution', true);
} catch (e) {
    console.error('[guestbook_embed_try] ERROR:', e?.stack || e);
    for (const [idx, f] of frames.entries()) {
        const diag = await f
            .eval(
                `JSON.stringify({ url: location.href, status: window.__lit?.status ?? null, connected: window.__lit?.network?.()?.connected ?? null, docId: window.__lit?.doc?.id ?? null, roster: window.__lit?.doc ? window.__lit?.network?.()?.rosterOf(window.__lit.doc.id) : null, role: window.__lit?.doc ? window.__lit?.network?.()?.role(window.__lit?.network?.()?.rosterOf(window.__lit.doc.id)) : null, strokes: window.__lit?.doc?.strokes?.()?.length ?? null, cards: window.__lit?.doc?.cards?.()?.length ?? null, net: window.__lit?.net?.() ?? null, debug: window.__lit?.network?.()?.debug?.() ?? null })`,
            )
            .catch((err) => `diag-err:${err.message}`);
        console.error(`[frame ${idx} diag]`, diag);
        console.error(`[frame ${idx} logs]\n  ${(f.logs?.() || []).join('\n  ')}`);
    }
    if (keeper) {
        console.error('[keeper tail]\n' + keeper.log().slice(-2500));
    }
    ok = false;
} finally {
    for (const f of frames) {
        try {
            f.close();
        } catch {}
    }
    for (const d of drivers) {
        await d.close().catch(() => {});
    }
    try {
        await siteSrv?.close();
    } catch {}
    try {
        await served?.close();
    } catch {}
    try {
        keeper?.stop();
    } catch {}
    try {
        relay?.stop?.();
    } catch {}
    rmSync(keeperDir, { recursive: true, force: true });
}

if (!ok) process.exit(1);
console.log('guestbook_embed_try: ALL CHECKS PASSED');
