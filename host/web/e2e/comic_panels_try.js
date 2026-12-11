// Comic panels: the cutter splits the sheet into panels with a gutter, a
// pen stroke that starts in a panel stays inside it (live, on reload and
// in print), a card in a panel is clipped to it, and one undo takes back
// one cut. `--reduced` runs the same with no WebGPU.
//
//   node e2e/comic_panels_try.js [--reduced] [--shots <dir>]
//
// r[verify comic.panels]
// r[verify comic.panels.cut]
// r[verify comic.panels.undo]
// r[verify comic.panels.clip]
// r[verify comic.panels.cards]
// r[verify comic.panels.borders]
// r[verify comic.panels.tool]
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
const CLEAR = `const doc = __lit.doc; const ids = doc.strokes().map((s) => s.id); if (ids.length) doc.page.deleteStrokes(JSON.stringify(ids)); const gone = doc.page.metaKeys().filter((k) => k.startsWith("panel:")); if (gone.length) doc.page.metaEdit(JSON.stringify({ delete: gone })); doc.dirty(); if (__lit.engine) for (const l of doc.layers()) await doc.replayLayer(__lit.engine, l.id); __lit.syncCards(); await new Promise(r => setTimeout(r, 300));`;
const panels = () => json(`return __lit.doc.page.metaKeys().filter((k) => k.startsWith("panel:")).map((k) => ({ id: k.slice(6), pts: JSON.parse(__lit.doc.page.metaGet(k)).pts }))`);
const inside = (pts, x, y) => {
    let ins = false;
    for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
        const [xi, yi] = pts[i], [xj, yj] = pts[j];
        if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) ins = !ins;
    }
    return ins;
};

// one drag through page points by mouse, finger or pen
async function drag(kind, pts) {
    const s = [];
    for (const [x, y] of pts) s.push(await at(x, y));
    if (kind === 'touch') {
        const t = (type, x, y) => d.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y, id: 1, radiusX: 1, radiusY: 1, force: 0.5 }] });
        await t('touchStart', s[0][0], s[0][1]);
        for (const [x, y] of s.slice(1)) { await t('touchMove', x, y); await sleep(8); }
        await t('touchEnd');
    } else {
        const extra = kind === 'pen' ? { pointerType: 'pen', force: 0.6 } : {};
        const m = (type, x, y, buttons) => d.send('Input.dispatchMouseEvent', { type, x, y, button: type === 'mouseMoved' ? 'none' : 'left', buttons, clickCount: 1, ...extra });
        await m('mousePressed', s[0][0], s[0][1], 1);
        for (const [x, y] of s.slice(1)) { await m('mouseMoved', x, y, 1); await sleep(8); }
        await m('mouseReleased', s.at(-1)[0], s.at(-1)[1], 0);
    }
    await sleep(600);
}
// a straight line as many points
const line = (a, b, n = 16) => Array.from({ length: n + 1 }, (_, i) => [a[0] + ((b[0] - a[0]) * i) / n, a[1] + ((b[1] - a[1]) * i) / n]);

// inked pixels in a 9×9 window around each page point, from a screenshot
async function inkAt(pts) {
    const scr = [];
    for (const [x, y] of pts) scr.push(await at(x, y));
    const shotData = await d.send('Page.captureScreenshot', { format: 'png' });
    return JSON.parse(await ev(`(async () => {
        const bmp = await createImageBitmap(await (await fetch('data:image/png;base64,${shotData.data}')).blob());
        const c = new OffscreenCanvas(bmp.width, bmp.height); const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
        const k = bmp.width / innerWidth;
        return JSON.stringify(${JSON.stringify(scr)}.map(([x, y]) => {
            const px = g.getImageData(Math.round(x * k) - 4, Math.round(y * k) - 4, 9, 9).data;
            let n = 0;
            for (let i = 0; i < px.length; i += 4) if (px[i + 1] - px[i] > 60) n++; // the pen's teal, not paper, not a black border
            return n;
        }));
    })()`));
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
    const page = `comic-panels-e2e${reduced ? '-r' : ''}`;
    await json(`
        await __lit.openPage("${page}"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        ${CLEAR}
        const layer = doc.layers().find((l) => l.id === "canvas")?.id ?? doc.layers()[0].id;
        __lit.activeLayer = layer;
        __lit.mode = "draw"; __lit.tool = "draw"; __lit.paintTool = "pen";
        await new Promise(r => setTimeout(r, 300));
        return 1;`);
    const [W, H] = await json(`return [__lit.paperW, __lit.paperH]`);
    // the whole sheet in view
    await json(`__lit.setView(0, 0, ${Math.min(1100 / W, 700 / H).toFixed(3)}); __lit.centerOn(${W / 2}, ${H / 2}); await new Promise(r => setTimeout(r, 600)); return 1`);

    // ── the cutter: a straight drag across the sheet makes two panels ──
    const armed = await json(`const b = document.querySelector('button[aria-label="cut panels"]'); if (!b) return null; b.click(); await new Promise(r => setTimeout(r, 150)); return b.classList.contains('active')`);
    check('the rail has the panel cutter, and it arms', armed === true, String(armed));
    const midY = Math.round(H * 0.45);
    await drag('mouse', line([10, midY], [W - 10, midY]));
    let ps = await panels();
    check('a mouse cut across the sheet makes two panels', ps.length === 2, JSON.stringify(ps.map((p) => p.pts.length)));
    if (process.env.PAN_DUMP) console.log('  dump', W, H, midY, JSON.stringify(ps));
    const top = ps.find((p) => inside(p.pts, W / 2, midY - 100));
    const bot = ps.find((p) => inside(p.pts, W / 2, midY + 100));
    const gutterY = midY;
    check('…a gutter between them, in neither panel', !!top && !!bot && !inside(top.pts, W / 2, gutterY) && !inside(bot.pts, W / 2, gutterY));
    // a finger cut splits the lower panel
    await drag('touch', line([W / 2, midY + 20], [W / 2, H - 10]));
    ps = await panels();
    check('a finger cut splits the panel under it: three panels', ps.length === 3, String(ps.length));
    const borders = await json(`return document.querySelectorAll('svg.panelguide polygon').length`);
    check('each panel shows its border', borders === 3, String(borders));
    await shot('panels_cut.png');

    // ── one undo takes back one cut ──
    await json(`const b = document.querySelector('button[aria-label="cut panels"]'); b.click(); return 1`);
    await d.key('z');
    await sleep(800);
    ps = await panels();
    check('one undo takes back the last cut: two panels', ps.length === 2, String(ps.length));

    // ── a stroke that starts in the top panel stays inside it ──
    const topP = ps.find((p) => inside(p.pts, W / 2, midY - 100));
    const x0 = Math.round(W * 0.3);
    // draw and look at one unit a pixel, so the 12-unit gutter is wide on screen
    await json(`__lit.setView(0, 0, 1); __lit.centerOn(${x0}, ${midY}); await new Promise(r => setTimeout(r, 600)); return 1`);
    const path = line([x0, midY - 160], [x0, midY + 160], 24);
    await drag('pen', path);
    const st = await json(`const s = __lit.doc.strokes().at(-1); return s ? { n: s.points.length, panel: s.panel ?? null } : null`);
    check('the pen stroke keeps its panel', !!st && Array.isArray(st.panel) && st.panel.length >= 3, JSON.stringify(st));
    const [inTop, inGutter, inBottom] = await inkAt([[x0, midY - 100], [x0, midY], [x0, midY + 100]]);
    check('it paints inside its panel', inTop > 10, String(inTop));
    check('…and not in the gutter or the next panel', inGutter === 0 && inBottom === 0, JSON.stringify({ inGutter, inBottom }));
    await shot('panels_stroke.png');

    // ── a card in a panel is clipped to it ──
    const cardClip = await json(`
        const c = __lit.doc.addCard(${Math.round(W * 0.55)}, ${midY - 120}, 300, 'prose', 'a caption that runs past its panel into the gutter and below');
        __lit.syncCards(); await new Promise(r => setTimeout(r, 800));
        const el = [...document.querySelectorAll('[data-card-id]')].find((e) => e.getAttribute('data-card-id') === c) ?? document.querySelector('.card:last-of-type');
        return el ? getComputedStyle(el).clipPath : null`);
    check('a card in a panel is clipped to it', typeof cardClip === 'string' && cardClip.startsWith('polygon('), String(cardClip));

    // ── the page keeps it all: reload ──
    await d.boot(BASE);
    await d.waitFor(reduced ? `window.__lit && __lit.doc && __lit.gpuReduced` : `window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'reload' });
    await json(`await __lit.openPage("${page}"); await new Promise(r => setTimeout(r, 1500)); __lit.setView(0, 0, 1); __lit.centerOn(${x0}, ${midY}); await new Promise(r => setTimeout(r, 1200)); return 1`);
    ps = await panels();
    check('after a reload the panels are still there', ps.length === 2, String(ps.length));
    const [rTop, rGutter, rBottom] = await inkAt([[x0, midY - 100], [x0, midY], [x0, midY + 100]]);
    check('…and the stroke still stops at its panel', rTop > 10 && rGutter === 0 && rBottom === 0, JSON.stringify({ rTop, rGutter, rBottom }));

    // ── print draws the stroke clipped (print needs the GPU engine) ──
    if (!reduced) {
        const pr = await json(`
            const [s] = await __lit.printSheets();
            const k = s.width / ${W}; const g = s.getContext("2d");
            const ink = (x, y) => { let n = 0; for (let dx = -2; dx <= 2; dx++) { const p = g.getImageData(Math.round(x * k) + dx, Math.round(y * k), 1, 1).data; if (p[1] - p[0] > 60) n++; } return n > 0; };
            return { top: ink(${x0}, ${midY - 100}), gutter: ink(${x0}, ${midY}), bottom: ink(${x0}, ${midY + 100}) };`);
        check('print paints the stroke inside its panel only', pr.top && !pr.gutter && !pr.bottom, JSON.stringify(pr));

        // ── the phone column has the cutter ──
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
        await d.eval(`localStorage.setItem('literate:mobile-edit', '1'); localStorage.setItem('literate:lens', 'draw'); localStorage.setItem('literate:chrome', '1')`);
        await d.boot(BASE);
        await d.waitFor(`window.__lit && __lit.doc && (__lit.engine || __lit.gpuReduced)`, { timeout: 120000, label: 'phone app' });
        await json(`await __lit.openPage("${page}"); await new Promise(r => setTimeout(r, 1500)); __lit.mode = "draw"; __lit.tool = "draw"; return 1`);
        const phone = await json(`const b = document.querySelector('button[aria-label="cut panels"]'); if (!b) return { none: true }; b.scrollIntoView({ block: 'center' }); await new Promise(r => setTimeout(r, 150)); const r = b.getBoundingClientRect(); const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return { w: r.width, onTop: !!top && b.contains(top) }`);
        check('the phone column has the cutter, uncovered', !!phone && phone.w >= 24 && phone.onTop, JSON.stringify(phone));
        await shot('panels_phone.png');
    }
} catch (e) {
    check('threw', false, e instanceof Error ? e.message : String(e));
} finally {
    console.log(`comic panels${reduced ? ' (reduced)' : ''}: ${ok ? 'all passed' : 'FAILED'}`);
    await d.close?.();
    await close();
    process.exit(ok ? 0 : 1);
}
