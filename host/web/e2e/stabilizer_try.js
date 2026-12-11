// The pen stabilizer: a shaky line drawn with the stabilizer on stores a
// smoother line than the same line drawn with it off, starts where the pen
// went down and ends where it stopped, by mouse, finger and pen. The
// strength is the reader's (localStorage), never the page's. `--reduced`
// runs the same checks with no WebGPU.
//
//   node e2e/stabilizer_try.js [--reduced] [--shots <dir>]
//
// r[verify ink.stabilizer]
// r[verify ink.stabilizer.slider]
// r[verify ink.stabilizer.per-reader]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const reduced = process.argv.includes('--reduced');
const shotsAt = process.argv.indexOf('--shots');
const SHOTS = shotsAt > 0 ? process.argv[shotsAt + 1] : null;
const { mkdirSync, writeFileSync } = await import('node:fs');
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const r = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOTS}/${name}`, Buffer.from(r.data, 'base64'));
}
const at = (x, y) => json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]]`);
// remove every stroke and replay the layers, as the app's own delete does
const CLEAR = `const doc = __lit.doc; const ids = doc.strokes().map((s) => s.id); if (ids.length) doc.page.deleteStrokes(JSON.stringify(ids)); doc.dirty(); if (__lit.engine) for (const l of doc.layers()) await doc.replayLayer(__lit.engine, l.id); await new Promise(r => setTimeout(r, 300));`;
const setStrength = (n) => json(`const r = document.querySelector('input[aria-label="stabilizer"]'); if (!r) return null; r.value = "${n}"; r.dispatchEvent(new Event("input", { bubbles: true })); await new Promise(r => setTimeout(r, 100)); return localStorage.getItem("lit.stabilize")`);
const lastStroke = () => json(`const s = __lit.doc.strokes().at(-1); return s ? s.points.map((p) => [p[0], p[1]]) : null`);

// a shaky line in page units: left to right, seeded wobble of ±7
let seed = 11;
const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648) * 2 - 1;
const SHAKY = [];
for (let i = 0; i <= 60; i++) SHAKY.push([300 + i * 6, 500 + rnd() * 7]);


// the drawn ink's left and right ends on screen (CSS px), from a
// screenshot: the first and last columns in the band y0..y1 with a pixel
// well under the white paper
async function inkSpan(y0, y1) {
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    return JSON.parse(await ev(`(async () => {
        const bmp = await createImageBitmap(await (await fetch('data:image/png;base64,${shot.data}')).blob());
        const c = new OffscreenCanvas(bmp.width, bmp.height); const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
        const k = bmp.width / innerWidth; const left = Math.round(240 * k), right = Math.round(1040 * k);
        const top = Math.round(${y0} * k), h = Math.max(1, Math.round((${y1} - ${y0}) * k));
        const px = g.getImageData(left, top, right - left, h).data; const w = right - left;
        const bgR = px[0], bgG = px[1], bgB = px[2];
        let lo = -1, hi = -1;
        for (let x = 0; x < w; x++) for (let y = 0; y < h; y++) { const i = (y * w + x) * 4; if (Math.abs(px[i] - bgR) + Math.abs(px[i + 1] - bgG) + Math.abs(px[i + 2] - bgB) > 80) { if (lo < 0) lo = x; hi = x; break; } }
        return JSON.stringify(lo < 0 ? null : [(left + lo) / k, (left + hi) / k]);
    })()`));
}

function turning(pts) {
    let t = 0;
    for (let i = 2; i < pts.length; i++) {
        const a = Math.atan2(pts[i - 1][1] - pts[i - 2][1], pts[i - 1][0] - pts[i - 2][0]);
        const b = Math.atan2(pts[i][1] - pts[i - 1][1], pts[i][0] - pts[i - 1][0]);
        let dd = Math.abs(b - a);
        if (dd > Math.PI) dd = 2 * Math.PI - dd;
        t += dd;
    }
    return t;
}
const near = (a, b, e = 1.5) => Math.hypot(a[0] - b[0], a[1] - b[1]) <= e;

// one stroke by mouse, finger or pen through page points
async function draw(kind, pts) {
    const s = [];
    for (const [x, y] of pts) s.push(await at(x, y));
    if (kind === 'touch') {
        const t = (type, x, y) => d.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y, id: 1, radiusX: 1, radiusY: 1, force: 0.5 }] });
        await t('touchStart', s[0][0], s[0][1]);
        for (const [x, y] of s.slice(1)) { await t('touchMove', x, y); await sleep(6); }
        await t('touchEnd');
    } else {
        const extra = kind === 'pen' ? { pointerType: 'pen', force: 0.6, tiltX: 10, tiltY: -5 } : {};
        const m = (type, x, y, buttons) => d.send('Input.dispatchMouseEvent', { type, x, y, button: type === 'mouseMoved' ? 'none' : 'left', buttons, clickCount: 1, ...extra });
        await m('mousePressed', s[0][0], s[0][1], 1);
        for (const [x, y] of s.slice(1)) { await m('mouseMoved', x, y, 1); await sleep(6); }
        await m('mouseReleased', s.at(-1)[0], s.at(-1)[1], 0);
    }
    await sleep(500);
    return lastStroke();
}

try {
    if (reduced) {
        await d.navigate(`${BASE}favicon.ico`).catch(() => {});
        await d.eval(`localStorage.setItem('literate:gpu-reduced','1')`).catch(() => {});
    }
    await d.boot(BASE);
    await d.waitFor(reduced ? `window.__lit && __lit.doc && __lit.gpuReduced` : `window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: reduced ? 'reduced' : 'engine' });
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await json(`const b = [...document.querySelectorAll('.lensbtn')].find((x) => x.textContent.trim().endsWith('draw') || x.title.startsWith('draw')); b?.click(); await new Promise(r => setTimeout(r, 400)); return !!b`);
    await json(`
        await __lit.openPage("stabilizer-e2e${reduced ? '-r' : ''}"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        ${CLEAR}
        const layer = doc.layers().find((l) => l.id === "canvas")?.id ?? doc.layers()[0].id;
        __lit.activeLayer = layer;
        __lit.mode = "draw"; __lit.tool = "draw"; __lit.paintTool = "pen";
        __lit.setView(0, 0, 1); __lit.centerOn(480, 500);
        await new Promise(r => setTimeout(r, 800));
        return 1;`);

    // ── the slider is in the rail and stores the reader's strength ──
    const off = await setStrength(0);
    check('the rail has the stabilizer slider', off !== null, String(off));
    const strokeOff = await draw('mouse', SHAKY);
    const tOff = turning(strokeOff ?? []);
    if (process.env.STAB_DUMP) console.log('  dump off', strokeOff.length, JSON.stringify(strokeOff[0]), JSON.stringify(strokeOff.at(-1)), tOff.toFixed(2), 'want', JSON.stringify(SHAKY.at(-1)));
    check('off: the stroke keeps every wobble', !!strokeOff && strokeOff.length >= SHAKY.length - 2, String(strokeOff?.length));
    if (!reduced) {
        const [a, b] = [await at(strokeOff[0][0], strokeOff[0][1]), await at(strokeOff.at(-1)[0], strokeOff.at(-1)[1])];
        const span = await inkSpan(a[1] - 40, a[1] + 40);
        check('off: the engine draws it where its points are', !!span && Math.abs(span[0] - a[0]) < 30 && Math.abs(span[1] - b[0]) < 30, JSON.stringify({ span, from: a[0], to: b[0] }));
    }
    await shot('stabilizer_off.png');

    const stored = await setStrength(10);
    check('the strength is kept in this browser', stored === '10', String(stored));
    await json(`${CLEAR} return 1`);
    for (const kind of ['mouse', 'touch', 'pen']) {
        const pts = await draw(kind, SHAKY);
        const t = turning(pts ?? []);
        if (process.env.STAB_DUMP) console.log('  dump', kind, pts?.length, JSON.stringify(pts?.[0]), JSON.stringify(pts?.at(-1)), t.toFixed(2));
        check(`${kind}: strong gives a smoother line than off`, !!pts && t < tOff / 3, `${t.toFixed(2)} vs off ${tOff.toFixed(2)}`);
        check(`${kind}: the line starts where the pen went down`, !!pts && near(pts[0], SHAKY[0]), JSON.stringify(pts?.[0]));
        check(`${kind}: …and ends where the pen stopped`, !!pts && near(pts.at(-1), SHAKY.at(-1)), JSON.stringify(pts?.at(-1)));
        if (!reduced) {
            // the engine draws the line where its points are: the ink ends
            // within a brush width of the first and last stored points
            const [a, b] = [await at(pts[0][0], pts[0][1]), await at(pts.at(-1)[0], pts.at(-1)[1])];
            const span = await inkSpan(a[1] - 40, a[1] + 40);
            check(`${kind}: the engine draws it where its points are`, !!span && Math.abs(span[0] - a[0]) < 30 && Math.abs(span[1] - b[0]) < 30, JSON.stringify({ span, from: a[0], to: b[0] }));
        }
        if (kind === 'mouse') await shot('stabilizer_strong.png');
        await json(`${CLEAR} return 1`);
    }

    // ── the page holds no stabilizer setting; the line is ordinary points ──
    const meta = await json(`return JSON.stringify(__lit.doc.page.metaGet ? (__lit.doc.page.metaGet("stabilize") ?? null) : null)`);
    check('the page holds no stabilizer setting', meta === 'null', String(meta));

    // ── the phone column: the slider is there and can be reached ──
    if (!reduced) {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
        await d.eval(`localStorage.setItem('literate:mobile-edit', '1'); localStorage.setItem('literate:lens', 'draw'); localStorage.setItem('literate:chrome', '1')`);
        await d.boot(BASE);
        await d.waitFor(`window.__lit && __lit.doc && (__lit.engine || __lit.gpuReduced)`, { timeout: 120000, label: 'phone app' });
        await json(`await __lit.openPage("stabilizer-e2e"); await new Promise(r => setTimeout(r, 1500)); __lit.mode = "draw"; __lit.tool = "draw"; return 1`);
        const phone = await json(`const r = document.querySelector('input[aria-label="stabilizer"]'); if (!r) return { none: true }; r.scrollIntoView({ block: 'center' }); await new Promise(r => setTimeout(r, 150)); const b = r.getBoundingClientRect(); const top = document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2); return { w: b.width, x: b.x, vw: innerWidth, onTop: !!top && (top === r || r.contains(top)), kept: r.value }`);
        check('the phone column has the slider, uncovered', !!phone && phone.w > 40 && phone.onTop && phone.x + phone.w <= phone.vw, JSON.stringify(phone));
        check('…and the strength came back with the reload', phone.kept === '10', JSON.stringify(phone));
        await shot('stabilizer_phone.png');
    }
} catch (e) {
    check('threw', false, e instanceof Error ? e.message : String(e));
} finally {
    console.log(`stabilizer${reduced ? ' (reduced)' : ''}: ${ok ? 'all passed' : 'FAILED'}`);
    await d.close?.();
    await close();
    process.exit(ok ? 0 : 1);
}
