// Symmetry for the pen: a stroke drawn with symmetry on lays its mirror or
// turned copies as plain page strokes, shows them while the pen moves,
// undoes them with the stroke in one step, and turns them about a centre
// that a press drags. `--reduced` runs the same checks with no WebGPU.
//
//   node e2e/symmetry_try.js [--reduced]
//
// r[verify ink.symmetry]
// r[verify ink.symmetry.copies]
// r[verify ink.symmetry.ordinary]
// r[verify ink.symmetry.one-undo]
// r[verify ink.symmetry.live]
// r[verify ink.symmetry.centre]
// r[verify ink.symmetry.per-reader]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const reduced = process.argv.includes('--reduced');
const shotsAt = process.argv.indexOf('--shots');
const SHOTS = shotsAt > 0 ? process.argv[shotsAt + 1] : null;
const { mkdirSync, writeFileSync } = await import('node:fs');
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const r = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOTS}/${name}`, Buffer.from(r.data, 'base64'));
}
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
const T0 = Date.now();
const lap = (s) => { if (process.env.SYM_LAP) console.log(`  lap ${s} ${Date.now() - T0}ms`); };
const near = (a, b, e = 1.5) => Math.abs(a - b) <= e;
const at = (x, y) => json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]]`);
// press at the first page point, move through the rest; `mid` runs
// before the release, while the pen is still down
async function drag(pts, mid) {
    const s = await Promise.all(pts.map(([x, y]) => at(x, y)));
    await d.mouse('mousePressed', s[0][0], s[0][1]);
    for (let i = 1; i < s.length; i++) {
        const [x0, y0] = s[i - 1],
            [x1, y1] = s[i];
        for (let k = 1; k <= 4; k++) await d.mouse('mouseMoved', x0 + ((x1 - x0) * k) / 4, y0 + ((y1 - y0) * k) / 4);
        await d.frames(1);
    }
    const seen = mid ? await mid() : null;
    await d.mouse('mouseReleased', s.at(-1)[0], s.at(-1)[1]);
    await sleep(600);
    return seen;
}
// inked pixels (any channel well under the white paper) on screen in a 17×17 window around page point (x, y): the
// live canvas as the reader sees it, so the copy must be in the engine
async function inkOnScreen(pts) {
    const scr = await Promise.all(pts.map(([x, y]) => at(x, y)));
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    if (process.env.SYM_SHOT) (await import('node:fs')).writeFileSync(process.env.SYM_SHOT, Buffer.from(shot.data, 'base64'));
    return JSON.parse(await ev(`(async () => {
        const bmp = await createImageBitmap(await (await fetch('data:image/png;base64,${shot.data}')).blob());
        const c = new OffscreenCanvas(bmp.width, bmp.height);
        const g = c.getContext('2d');
        g.drawImage(bmp, 0, 0);
        const k = bmp.width / innerWidth;
        return JSON.stringify(${JSON.stringify(scr)}.map(([x, y]) => {
            const px = g.getImageData(Math.round(x * k) - 8, Math.round(y * k) - 8, 17, 17).data;
            let n = 0;
            for (let i = 0; i < px.length; i += 4) if (Math.min(px[i], px[i + 1], px[i + 2]) < 200) n++;
            return n;
        }));
    })()`, true));
}
const STROKES = `__lit.doc.strokes().map((s) => ({ id: s.id, layer: s.layer, n: s.points.length, p0: s.points[0].slice(0, 2), pl: s.points.at(-1).slice(0, 2), seed: s.seed ?? null, brush: s.brush, size: s.size }))`;
const CLEAR = `const doc = __lit.doc; const ids = doc.strokes().map((s) => s.id); if (ids.length) doc.page.deleteStrokes(JSON.stringify(ids)); doc.dirty(); if (__lit.engine) for (const l of doc.layers()) await doc.replayLayer(__lit.engine, l.id); await new Promise(r => setTimeout(r, 300));`; // replay as the app's own delete does (strokeselect.ts selEdit), or the engine keeps the old pixels
try {
    if (reduced) {
        await d.navigate(`${BASE}favicon.ico`).catch(() => {});
        await d.eval(`localStorage.setItem('literate:gpu-reduced','1')`).catch(() => {});
    }
    await d.boot(BASE);
    await d.waitFor(reduced ? `window.__lit && __lit.doc && __lit.gpuReduced` : `window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: reduced ? 'reduced' : 'engine' });
    await json(`
        await __lit.openPage("symmetry-e2e${reduced ? '-r' : ''}"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        ${CLEAR}
        const layer = doc.layers().find((l) => l.id === "canvas")?.id ?? doc.layers()[0].id;
        __lit.activeLayer = layer;
        __lit.mode = "draw"; __lit.tool = "draw"; __lit.paintTool = "pen";
        __lit.setView(0, 0, 0.5); __lit.centerOn(500, 500);
        await new Promise(r => setTimeout(r, 800));
        return 1;`);

    // ── mirror left-right about x = 500 ──
    await json(`__lit.symSet("v"); __lit.symPlace(500, 500); return 1`);
    const sym0 = await json(`return __lit.symmetry`);
    check('turning symmetry on sets the mode and the centre', sym0.sym.mode === 'v' && near(sym0.center[0], 500, 0.01), JSON.stringify(sym0));
    const guide = await json(`return !!document.querySelector("svg.symguide")`);
    check('the guide shows while the pen is out', guide);
    const live = await drag([[300, 300], [360, 330], [400, 420]], () => json(`return { preview: __lit.symmetry.preview, open: __lit.doc.strokes().length }`));
    check('the copy shows while the pen moves', reduced ? live.open === 2 : live.preview === 1 && live.open === 2, JSON.stringify(live));
    const v = await json(`return ${STROKES}`);
    check('one stroke lays two strokes', v.length === 2, JSON.stringify(v));
    if (v.length === 2) {
        const [a, b] = v;
        check('the copy is the stroke flipped across x = 500', near(b.p0[0], 1000 - a.p0[0]) && near(b.p0[1], a.p0[1]) && near(b.pl[0], 1000 - a.pl[0]) && near(b.pl[1], a.pl[1]), JSON.stringify(v));
        check('the copy has every point, the layer, brush, size and seed', a.n === b.n && a.layer === b.layer && a.brush === b.brush && a.size === b.size && a.seed === b.seed, JSON.stringify(v));
    }
    const after = await json(`return __lit.symmetry.preview`);
    check('the outlines go at the lift', after === 0, String(after));
    await sleep(reduced ? 900 : 400);
    // the stroke's middle (360, 330), its copy's (640, 330), and empty sheet (450, 200)
    const [own, copy, blank] = await inkOnScreen([[360, 330], [640, 330], [450, 200]]);
    check(reduced ? 'the ink canvas shows the copy after the lift' : 'the engine draws the copy at the lift', own > 5 && copy > 5 && blank === 0, JSON.stringify({ own, copy, blank }));

    // ── one undo takes both ──
    await d.key('z');
    await sleep(800);
    const undone = await json(`return __lit.doc.strokes().length`);
    check('one undo takes the stroke and its copy', undone === 0, String(undone));

    // ── both mirrors: four strokes ──
    await json(`__lit.symSet("vh"); return 1`);
    await drag([[320, 380], [380, 420]]);
    const vh = await json(`return ${STROKES}`);
    check('both mirrors lay four strokes', vh.length === 4, JSON.stringify(vh));
    if (vh.length === 4) {
        const xs = vh.map((s) => Math.round(s.p0[0])).sort((p, q) => p - q);
        const ys = vh.map((s) => Math.round(s.p0[1])).sort((p, q) => p - q);
        check('the four sit at (±dx, ±dy) about the centre', near(xs[0] + xs[3], 1000, 2) && near(ys[0] + ys[3], 1000, 2), JSON.stringify({ xs, ys }));
    }

    // ── radial, 6 spokes mirrored: twelve strokes on one circle ──
    await json(`${CLEAR} __lit.symSet("radial", 6, true); return 1`);
    await drag([[500, 300], [540, 260], [560, 230]]);
    const rad = await json(`return ${STROKES}`);
    check('radial 6 mirrored lays twelve strokes', rad.length === 12, String(rad.length));
    const r0 = rad.map((s) => Math.hypot(s.p0[0] - 500, s.p0[1] - 500));
    check('every copy starts on the stroke\'s circle', r0.every((r) => near(r, r0[0], 1)), JSON.stringify(r0.map((r) => r.toFixed(1))));

    // ── the centre drags, and a press on it draws nothing ──
    const n0 = rad.length;
    await drag([[500, 500], [550, 520], [600, 550]]);
    const moved = await json(`return { c: __lit.symmetry.center, n: __lit.doc.strokes().length }`);
    check('dragging the handle moves the centre', near(moved.c[0], 600, 3) && near(moved.c[1], 550, 3), JSON.stringify(moved));
    check('a press on the handle draws nothing', moved.n === n0, JSON.stringify(moved));
    const kept = await json(`return JSON.parse(localStorage.getItem("lit.symmetry.c." + __lit.doc.id))`);
    check('the centre is kept for the reader and page, outside the page', near(kept[0], 600, 3), JSON.stringify(kept));
    const pageHas = await json(`return JSON.stringify(__lit.doc.layers()).includes("symmetry") || __lit.doc.cards?.().some?.((c) => (c.text ?? "").includes("lit.symmetry"))`);
    check('the page holds no symmetry setting', !pageHas, String(pageHas));

    // ── print draws the copies (they are page strokes); print needs the GPU engine ──
    if (!reduced) await json(`${CLEAR} __lit.symSet("v"); __lit.symPlace(800, 600); return 1`);
    if (!reduced) await drag([[700, 500], [700, 700]]);
    const print = reduced ? null : await json(`
        const [s] = await __lit.printSheets();
        const k = s.width / 1654; const g = s.getContext("2d");
        const dark = (x, y) => { const p = g.getImageData(Math.round(x * k), Math.round(y * k), 1, 1).data; return p[0] < 128; };
        return { left: dark(700, 600), right: dark(900, 600), gap: dark(800, 600) };`);
    if (!reduced) check('print draws the stroke and its copy', print.left && print.right && !print.gap, JSON.stringify(print));

    // ── a desktop picture: a mirrored 8-spoke flower, the toolbar showing ──
    if (!reduced) {
        lap('desktop');
        await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
        // the draw lens puts the pen's rail (and the symmetry button) on screen
        await json(`const b = [...document.querySelectorAll('.lensbtn')].find((x) => x.textContent.trim().endsWith('draw') || x.title.startsWith('draw')); b?.click(); await new Promise(r => setTimeout(r, 400)); return !!b`);
        lap('lens');
        // strokes start well off the centre's handle (a press on it drags it)
        const FLOWER = [[[500, 440], [525, 400], [500, 330]], [[500, 330], [475, 400], [500, 440]], [[540, 380], [600, 340], [640, 360]], [[500, 300], [560, 250], [520, 210]]];
        if (SHOTS) {
            // the "before" picture for the devlog: the same four strokes, symmetry off
            await json(`${CLEAR} __lit.symSet("off"); __lit.centerOn(500, 500); return 1`);
            await sleep(600);
            for (const pts of FLOWER) await drag(pts);
            await sleep(600);
            await shot('symmetry_before.png');
        }
        await json(`${CLEAR} __lit.symSet("radial", 8, true); __lit.symPlace(500, 500); __lit.centerOn(500, 500); return 1`);
        await sleep(600);
        for (const pts of FLOWER) { await drag(pts); lap('stroke'); }
        await sleep(600);
        const bar = await json(`const b = document.querySelector('button[aria-label="symmetry"]'); if (!b) return null; const r = b.getBoundingClientRect(); const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return { x: r.x, y: r.y, w: r.width, h: r.height, vw: innerWidth, vh: innerHeight, mode: b.dataset.sym, onTop: !!top && b.contains(top) }`);
        check('the toolbar shows the symmetry button on a desktop, uncovered', !!bar && bar.w > 0 && bar.x >= 0 && bar.x + bar.w <= bar.vw && bar.mode === 'radial' && bar.onTop, JSON.stringify(bar));
        const n8 = await json(`return __lit.doc.strokes().length`);
        check('four strokes at 8 mirrored spokes lay 64', n8 === 64, String(n8));
        await shot('symmetry_desktop.png');

        // ── the phone column: the button is there and cycles the mode ──
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
        // a phone is a reader until editing is allowed; the draw lens holds the pen
        await d.eval(`localStorage.setItem('literate:mobile-edit', '1'); localStorage.setItem('literate:lens', 'draw'); localStorage.setItem('literate:chrome', '1')`);
        await d.boot(BASE);
        await d.waitFor(`window.__lit && __lit.doc && (__lit.engine || __lit.gpuReduced)`, { timeout: 120000, label: 'phone app' });
        await json(`await __lit.openPage("symmetry-e2e"); await new Promise(r => setTimeout(r, 1500)); __lit.mode = "draw"; __lit.tool = "draw"; __lit.setView(0, 0, 0.35); __lit.centerOn(500, 500); await new Promise(r => setTimeout(r, 800)); return 1`);
        const phone = await json(`const b = document.querySelector('button[aria-label="symmetry"]'); if (!b) return { none: true, lens: localStorage.getItem('literate:lens'), aside: !!document.querySelector('aside'), html: document.querySelector('aside')?.className ?? null }; b.scrollIntoView({ block: 'center', inline: 'nearest' }); await new Promise(r => setTimeout(r, 150)); const r = b.getBoundingClientRect(); const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); const onTop = !!top && b.contains(top); const was = b.dataset.sym; b.click(); await new Promise(r => setTimeout(r, 200)); return { w: r.width, x: r.x, vw: innerWidth, onTop, was, now: __lit.symmetry.sym.mode, kept: __lit.symmetry.center }`);
        check('the phone column has the button, and a tap cycles the mode', !!phone && phone.w >= 24 && phone.onTop && phone.was === 'radial' && phone.now === 'off', JSON.stringify(phone));
        check('the reader\'s centre comes back with the page', !!phone && near(phone.kept?.[0] ?? 0, 500, 1), JSON.stringify(phone));
        await json(`__lit.symSet("radial", 8, true); return 1`);
        await sleep(500);
        await shot('symmetry_phone.png');
    }
    await json(`__lit.symSet("off"); localStorage.setItem('literate:lens', 'everything'); localStorage.removeItem('literate:chrome'); localStorage.removeItem('literate:mobile-edit'); return 1`);
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? `symmetry${reduced ? ' (reduced)' : ''}: all passed` : `symmetry${reduced ? ' (reduced)' : ''}: FAILED`);
process.exit(ok ? 0 : 1);
