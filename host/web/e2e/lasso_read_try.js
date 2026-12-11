// The lasso reads handwriting in the browser. A word is written with real
// pen input, a Shift-drag goes around it, and the in-browser handwriting
// model turns the ink into a code card. No helper program answers on the
// companion port, so the read can only come from the browser. The page runs
// under the deployed Content-Security-Policy (LIT_CSP=1), which allows
// scripts only from the app's own origin: the model's runtime must load from
// there, and the page must log no CSP violation.
//
//     node e2e/lasso_read_try.js
//     LIT_BASE=http://127.0.0.1:5826/ node e2e/lasso_read_try.js   (a vite started with LIT_CSP=1)
//
// The model (SmolVLM-500M, about 300 MB) downloads once into the browser
// cache. Port and profile default to handwriting_page_try.js's, so the two
// tests share that cache.
// r[verify ocr.lasso]
// r[verify ocr.lasso.browser]
// r[verify ocr.lasso.progress]
// r[verify app.model-runtime-origin]
import { mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { serve } from './serve.js';
import { Driver } from './drive.js';
import { handText, sleep } from '../../../film/foil/strokes.mjs';
import { performHumanStrokes } from '../../../film/lib/humanink.mjs';

// The spawned vite (no LIT_BASE) serves the production CSP. A borrowed
// vite must have been started with LIT_CSP=1; the check below says so.
process.env.LIT_CSP ??= '1';

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const clip = (v) => JSON.stringify(v)?.slice(0, 500);
const squash = (s) => String(s ?? '').toUpperCase().replace(/[^A-Z0-9]+/g, '');

const WORD = 'HELLO';
const PORT = Number(process.env.LIT_HWR_PORT ?? 5818);
const PROFILE = process.env.LIT_HWR_PROFILE ?? join(homedir(), '.cache', 'literate-hwr-e2e-profile');
mkdirSync(PROFILE, { recursive: true });

// Nothing may answer on the companion port: a helper program there would
// take the read away from the browser.
const companion = await fetch('http://127.0.0.1:7347/health', { signal: AbortSignal.timeout(1500) }).then(
    (r) => r.status,
    () => null,
);

const { base: BASE, close: closeVite } = await serve({ port: PORT });
const d = await Driver.launch({ headless: true, profile: PROFILE, args: ['--window-size=1600,1100', '--enable-unsafe-webgpu'] });

const planeToScreen = async () => {
    const m = await d.eval(`(()=>{const c=document.querySelector('.canvas-wrap canvas'); if(!c)return null; const r=c.getBoundingClientRect(); const a=__lit.p2s(0,0), b=__lit.p2s(100,100); return {x:r.left,y:r.top,ax:a[0],ay:a[1],sx:(b[0]-a[0])/100,sy:(b[1]-a[1])/100}})()`);
    if (!m) throw new Error('no canvas-wrap canvas');
    return ([x, y]) => [m.x + m.ax + x * m.sx, m.y + m.ay + y * m.sy];
};

try {
    check('no helper program answers on the companion port', companion === null, `127.0.0.1:7347 answered ${companion}`);
    // Every CSP refusal the page sees, from the first script on.
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `window.__cspv = []; document.addEventListener('securitypolicyviolation', (e) => window.__cspv.push({ blocked: e.blockedURI, directive: e.violatedDirective }));`,
    });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc`, { timeout: 180000, label: 'app up' });
    const csp = await d.eval(`document.querySelector('meta[http-equiv="Content-Security-Policy"]')?.content ?? ''`);
    check('the page runs under the production CSP', /script-src 'self'/.test(csp), csp ? csp.slice(0, 120) : 'no CSP meta: start the vite with LIT_CSP=1');

    const PAGE = `lasso-read-${Date.now() % 1000000}`;
    await d.openPage(PAGE);
    await d.eval(`(() => { for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); return 1 })()`, true);
    // `__lit` appears before the wasm view matrices do; until then p2s
    // answers [0,0] and pen input lands at the canvas origin.
    await d.waitFor(`(()=>{const a=__lit.p2s(0,0),b=__lit.p2s(100,100); return Math.hypot(b[0]-a[0],b[1]-a[1]) > 1})()`, { timeout: 30000, label: 'plane projection ready' });
    await d.eval(`__lit.mode = 'draw'; __lit.tool = 'draw'; __lit.pen.set({ brush: 'Ink Pen', size: 0.014 }); __lit.setView(0, 0, 1); __lit.centerOn(700, 420); 1`, true);
    await sleep(600);

    // The word, as real trusted pen input with human pressure, tilt and timing.
    const [wx, wy, size] = [600, 400, 3.0];
    const map = await planeToScreen();
    await performHumanStrokes(d, handText(WORD, wx, wy, size), map, { seed: 7, sampleStep: 2.6, speed: 430, wander: 0.2, tremor: 0.04, pressure: 0.43, tiltWander: 4, pauseMs: 65 });
    await sleep(800);
    const ink = await d.eval(`__lit.doc.codeInk().length`);
    check(`the word lands as ink (${ink} strokes)`, ink >= 7, String(ink));

    // The lasso: hold Shift and drag a rectangle around the word.
    const pad = 30;
    const [x0, y0] = map([wx - pad, wy - pad]);
    const [x1, y1] = map([wx + WORD.length * 12.2 * size + pad, wy + 14 * size + pad]);
    const SHIFT = 8;
    const shiftKey = { key: 'Shift', code: 'ShiftLeft', windowsVirtualKeyCode: 16, modifiers: SHIFT };
    await d.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...shiftKey });
    await d.mouse('mousePressed', x0, y0, { modifiers: SHIFT });
    for (let k = 1; k <= 12; k++) {
        await d.mouse('mouseMoved', x0 + ((x1 - x0) * k) / 12, y0 + ((y1 - y0) * k) / 12, { modifiers: SHIFT });
        await sleep(16);
    }
    await d.mouse('mouseReleased', x1, y1, { modifiers: SHIFT });
    await d.send('Input.dispatchKeyEvent', { type: 'keyUp', ...shiftKey, modifiers: 0 });

    // The first read downloads the model; the status line shows progress.
    const t0 = Date.now();
    let last = '';
    let card = null;
    const seen = [];
    while (Date.now() - t0 < 270000) {
        const s = await d.eval(`JSON.stringify({ status: __lit.status, card: __lit.cards.find((c) => c.kind === 'code' && c.text.trim()) ?? null })`).then(JSON.parse);
        if (s.status !== last) {
            console.log(`  ${((Date.now() - t0) / 1000).toFixed(1)}s ${s.status}`);
            last = s.status;
            seen.push(s.status);
        }
        if (s.card) {
            card = s.card;
            break;
        }
        await sleep(500);
    }
    const hwr = await d.eval(`__lit.mod('hwr').then((m) => JSON.stringify({ phase: m.hwr.phase, device: m.hwr.device, detail: m.hwr.detail }))`, true).then(JSON.parse);
    console.log(`  read in ${((Date.now() - t0) / 1000).toFixed(1)}s on ${hwr.device}: ${JSON.stringify(card?.text ?? null)}`);
    check('the status line says the browser is reading', seen.some((s) => /in the browser/.test(s)), clip(seen));
    check('the lasso makes a card with text', !!card, `status ${JSON.stringify(last)}; model ${clip(hwr)}`);
    check(`the card reads ${WORD}`, squash(card?.text).includes(WORD), JSON.stringify(card?.text ?? null));
    check('the browser model read it', hwr.phase === 'ready', clip(hwr));

    const violations = await d.eval(`JSON.stringify(window.__cspv)`).then(JSON.parse);
    check('the page logs no CSP violation', violations.length === 0, clip(violations));
    const refused = (d.consoleErrors ?? []).filter((m) => /Content Security Policy|Refused to (load|execute|connect)/i.test(m));
    check('the console has no CSP refusal', refused.length === 0, clip(refused));
} catch (e) {
    check('run', false, String(e?.stack ?? e).slice(0, 800));
}

await d.close().catch(() => {});
try {
    await closeVite();
} catch {}
console.log(fails ? `lasso read: ${fails} FAILED` : 'lasso read: all passed');
process.exit(fails ? 1 : 0);
