// Gradient strokes E2E: the pen's gradient panel edits the stops; a
// three-stop start-to-end stroke shows red at its start, green half way and
// blue at its end, live (darkly settles it at its true length when the pen
// lifts), after a reload, and in print; a replay sets the stops before a
// gradient stroke and clears them before a stroke of one colour.
// r[verify ink.gradient-stroke] r[verify ink.gradient-stroke.replay]
// r[verify ink.gradient-stroke.settle] r[verify ink.gradient-stroke.editor]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const json = async (body) => JSON.parse(await d.eval(`(async () => JSON.stringify(await (async () => { ${body} })()))()`, true));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const PAGE = 'gradient-e2e';
// the merged picture's colour at a plane point, as bytes
const PICK = `async (x, y) => { const e = __lit.engine; e.api.pickColor({ x, y, id: -1 });
    for (let i = 0; i < 60; i++) { e.render(performance.now() / 1000); if (!(await e.api.hasPendingColorPick())) break; await new Promise(r => setTimeout(r, 16)); }
    return [...(await e.api.lastPickedColor()).bytes]; }`;
// is `px` (bytes) mostly `want` (0..1 channels)?
const is = (px, want, tol = 70) => Array.isArray(px) && want.every((v, i) => Math.abs(px[i] - v * 255) <= tol);
const RED = [1, 0, 0],
    GREEN = [0, 1, 0],
    BLUE = [0, 0, 1];
const CMAP = { stops: [[0, 1, 0, 0, 1], [0.5, 0, 1, 0, 1], [1, 0, 0, 1, 1]], by: 'progress', space: 'srgb' };
// the stroke, in plane units: 800 long, longer than the pen's first guess
const Y = 600,
    X0 = 300,
    X1 = 1100;
const SAMPLES = [
    ['start', X0 + 6, RED],
    ['middle', (X0 + X1) / 2, GREEN],
    ['end', X1 - 6, BLUE],
];
// a plane point in viewport pixels: p2s is relative to the canvas
const SCR = `(x, y) => { const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const p = __lit.p2s(x, y); return [p[0] + r.left, p[1] + r.top]; }`;
const pickAll = () => json(`const pick = ${PICK}; return [${SAMPLES.map(([, x]) => `await pick(${x}, ${Y})`).join(', ')}]`);

try {
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`await __lit.openPage(${JSON.stringify(PAGE)}); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards();
        __lit.tool = "draw"; __lit.pen.reset(); __lit.pen.set({ brush: "Ink Pen", size: 0.3 });
        __lit.setView(__lit.pan[0], __lit.pan[1], 0.6); __lit.centerOn(${(X0 + X1) / 2}, ${Y}); await new Promise(r => setTimeout(r, 1200)); return 1`);

    // 1. the panel (in the ink pop): three stops on the strip, a tap adds
    // one, ✕ takes it away
    const INK_POP = `[...document.querySelectorAll(".rslot")].find(s => s.querySelector("[data-gradient-pen]"))?.querySelector(".rprim")?.click()`;
    await json(`__lit.pen.setCmap({ on: true, cmap: ${JSON.stringify(CMAP)} }); __lit.pen.gradOpen = true; await new Promise(r => setTimeout(r, 300)); ${INK_POP}; await new Promise(r => setTimeout(r, 300)); return 1`);
    const stops0 = await json(`return document.querySelectorAll("[data-gradient-pen] .stop").length`);
    check('the strip shows the three stops', stops0 === 3, String(stops0));
    const strip = await json(`const r = document.querySelector("[data-gradient-pen] .strip").getBoundingClientRect(); return [r.left, r.top, r.width, r.height]`);
    await d.click(strip[0] + strip[2] * 0.25, strip[1] + 4);
    await wait(200);
    const added = await json(`return __lit.pen.cmap.cmap.stops`);
    check('a tap on the strip adds a stop there', added.length === 4 && added.some((s) => Math.abs(s[0] - 0.25) < 0.05), JSON.stringify(added));
    await json(`document.querySelector('[data-gradient-pen] button[aria-label="remove stop"]').click(); await new Promise(r => setTimeout(r, 200)); return 1`);
    const removed = await json(`return __lit.pen.cmap.cmap.stops.length`);
    check('✕ removes the picked stop', removed === 3, String(removed));
    const presets = await json(`return [...document.querySelectorAll("[data-gradient-pen] [data-preset]")].map(b => b.dataset.preset)`);
    check('the presets include Rainbow', presets.includes('Rainbow'), JSON.stringify(presets));
    await json(`__lit.pen.setCmap({ on: true, cmap: ${JSON.stringify(CMAP)} }); __lit.pen.gradOpen = false; ${INK_POP}; await new Promise(r => setTimeout(r, 300)); return document.querySelector(".rslot.open") ? 0 : 1`);

    // 2. a live start-to-end stroke, 800 units long: darkly drew it with a
    // 600-unit guess, then settles it at its true length as the pen lifts
    const pts = await json(`const scr = ${SCR}; return Array.from({ length: 41 }, (_, i) => scr(${X0} + i * ${(X1 - X0) / 40}, ${Y}))`);
    await d.stroke(pts, { stepMs: 12 });
    await wait(1200);
    const st = await json(`const s = __lit.doc.strokes(); return s[s.length - 1] ?? null`);
    check('the stroke keeps its stops', st && st.cmap?.by === 'progress' && st.cmap.stops.length === 3, JSON.stringify(st?.cmap));
    const live = await pickAll();
    SAMPLES.forEach(([name, , want], i) => check(`live: ${name} is ${want}`, is(live[i], want), JSON.stringify(live[i])));

    // 3. a replay sets the stops, measured, and a plain stroke clears them
    await json(`__lit.pen.setCmap({ on: false, cmap: ${JSON.stringify(CMAP)} }); return 1`);
    const plainPts = await json(`const scr = ${SCR}; return Array.from({ length: 8 }, (_, i) => scr(${X0} + i * 20, ${Y + 200}))`);
    await d.stroke(plainPts);
    await wait(600);
    const plain = await json(`const s = __lit.doc.strokes(); return s[s.length - 1]`);
    check('a stroke with the gradient off keeps no stops', plain.cmap === undefined, JSON.stringify(plain.cmap));
    const spy = await json(`const api = __lit.engine.api, log = [];
        const keep = { s: api.setColorMap, c: api.clearColorMap, b: api.beginStroke };
        api.setColorMap = (r) => (log.push(["set", r.map.driver]), keep.s.call(api, r));
        api.clearColorMap = () => (log.push(["clear"]), keep.c.call(api));
        api.beginStroke = (r) => (log.push(["begin"]), keep.b.call(api, r));
        try { await __lit.doc.replayLayer(__lit.engine, ${JSON.stringify(st.layer)}); } finally { Object.assign(api, { setColorMap: keep.s, clearColorMap: keep.c, beginStroke: keep.b }); }
        return log`);
    const begins = spy.map((e, i) => [e, i]).filter(([e]) => e[0] === 'begin').map(([, i]) => i);
    const before = (i) => spy.slice(0, i).reverse().find((e) => e[0] !== 'begin');
    const g = before(begins[begins.length - 2] ?? 0),
        p = before(begins[begins.length - 1] ?? 0);
    check('a replay sets the stops before the gradient stroke, its length measured', g?.[0] === 'set' && g[1].by === 'progress' && Math.abs(g[1].length - 800) < 40, JSON.stringify(spy));
    check('and clears them before the plain stroke', p?.[0] === 'clear', JSON.stringify(spy));
    await wait(500);
    const replayed = await pickAll();
    SAMPLES.forEach(([name, , want], i) => check(`replayed: ${name} is ${want}`, is(replayed[i], want), JSON.stringify(replayed[i])));

    // 4. a reload draws the same colours
    await json(`__lit.doc.flush?.(); await new Promise(r => setTimeout(r, 800)); return 1`);
    await d.send('Page.reload', {});
    await wait(3000);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'reboot' });
    await json(`await __lit.openPage(${JSON.stringify(PAGE)}); await new Promise(r => setTimeout(r, 2500)); __lit.centerOn(${(X0 + X1) / 2}, ${Y}); await new Promise(r => setTimeout(r, 800)); return 1`);
    const back = await pickAll();
    SAMPLES.forEach(([name, , want], i) => check(`after a reload: ${name} is ${want}`, is(back[i], want), JSON.stringify(back[i])));

    // 5. print: the first sheet at 300 dpi, 1.5 sheet pixels per unit
    const printed = await json(`const sh = await __lit.printSheets(); const c = sh[0]; const g = c.getContext("2d");
        return [${SAMPLES.map(([, x]) => `[...g.getImageData(${Math.round(x * 1.5)}, ${Math.round(Y * 1.5)}, 1, 1).data]`).join(', ')}]`);
    SAMPLES.forEach(([name, , want], i) => check(`in print: ${name} is ${want}`, is(printed[i], want), JSON.stringify(printed[i])));
    const errs = await json(`return (__lit.status || '')`);
    check('no engine error on the status line', !/error|failed/i.test(errs), errs);
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'gradient: all passed' : 'gradient: FAILED');
process.exit(ok ? 0 : 1);
