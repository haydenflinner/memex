// The paint tools beside the pen (src/paintops.ts, src/quickshape.ts):
// a fill tap floods a closed square and the fill replays after a reload,
// under the ink drawn after it. The eyedropper takes the fill's colour.
// A colour drop fills where it lands and its slide changes the tolerance
// in one undo step. A held stroke snaps to an ellipse, a quick one stays
// as drawn. A gradient drag lays a gradient that prints.
// r[verify ink.paint-op] r[verify ink.fill] r[verify ink.pick] r[verify ink.colour-drop] r[verify ink.quickshape] r[verify ink.gradient]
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
const PAGE = 'paint-tools-e2e';
// the merged picture's colour at a plane point, as bytes
const PICK = `async (x, y) => { const e = __lit.engine; e.api.pickColor({ x, y, id: -1 });
    for (let i = 0; i < 60; i++) { e.render(performance.now() / 1000); if (!(await e.api.hasPendingColorPick())) break; await new Promise(r => setTimeout(r, 16)); }
    return [...(await e.api.lastPickedColor()).bytes]; }`;
// a closed square stroke through the page's stroke API
const square = (x0, y0, s) => `{ const doc = __lit.doc; const id = doc.page.beginStroke("canvas", 0.1, 0.1, 0.1, 1, 0.05, "Ink Pen", false);
    const c = [[${x0},${y0}],[${x0 + s},${y0}],[${x0 + s},${y0 + s}],[${x0},${y0 + s}],[${x0},${y0}]]; let t = 0;
    for (let i = 1; i < c.length; i++) for (let k = 0; k < 20; k++) doc.page.pushPoint(id, c[i-1][0] + (c[i][0]-c[i-1][0])*k/20, c[i-1][1] + (c[i][1]-c[i-1][1])*k/20, 0.6, t += 8);
    doc.page.endStroke(id); doc.dirty(); __lit.pokeRemote(); }`;
const near = (a, b, tol = 6) => a.slice(0, 3).every((v, i) => Math.abs(v - b[i]) <= tol);
try {
    // The checks read white paper and the stored ink colours. Under the
    // system theme a machine in dark mode shows dark paper, and the
    // script failed there (at night, on a machine that follows the sun).
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    // A desktop window. In the driver's own 756 px window the ribbon's ink
    // pop lies over the square the colour drop aims at, and a drop on the
    // pop is not a drop on the sheet.
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1500, height: 1000, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`await __lit.openPage("${PAGE}"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards();
        const p = __lit.pan; __lit.setView(p[0], p[1], 1.0); __lit.centerOn(600, 450);
        ${square(300, 300, 200)} ${square(700, 300, 200)}
        await new Promise(r => setTimeout(r, 2000)); return 1`);
    // plane → client px
    const scr = async (x, y) => json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const [sx, sy] = __lit.p2s(${x}, ${y}); return [r.left + sx, r.top + sy]`);

    const cancelPaint = (tool, start, end) => json(`
        const tool = ${JSON.stringify(tool)};
        __lit.paintTool = tool;
        const canvas = document.querySelector('.canvas-wrap canvas');
        const send = (type, [clientX, clientY]) => canvas.dispatchEvent(new PointerEvent(type, {
            pointerType: 'touch', pointerId: 42, isPrimary: true, bubbles: true, clientX, clientY,
        }));
        const start = ${JSON.stringify(start)}, end = ${JSON.stringify(end ?? null)};
        send('pointerdown', start);
        if (end) send('pointermove', end);
        send('pointercancel', end ?? start);
        return __lit.doc.strokes().some(s => s.op === tool);
    `);
    await json(`__lit.tool = 'draw'; __lit.mode = 'draw'; return 1`);
    const paintStart = await scr(400, 400);
    check('cancelling a fill touch leaves the page unchanged', !(await cancelPaint('fill', paintStart)));
    check('cancelling a gradient drag leaves the page unchanged', !(await cancelPaint('gradient', paintStart, await scr(470, 450))));

    // ── fill ──
    await json(`__lit.tool = "draw"; __lit.mode = "draw"; __lit.paintTool = "fill"; __lit.fillTol = 32; __lit.inkColor = [0.9, 0.1, 0.1, 1]; return 1`);
    let [cx, cy] = await scr(400, 400);
    await d.click(cx, cy);
    await wait(1200);
    const f = await json(`const s = __lit.doc.strokes(); const pick = ${PICK}; return { s: s.map(q => ({ op: q.op ?? null, tol: q.tol ?? null, n: q.points.length })), inside: await pick(400, 400), outside: await pick(600, 600) }`);
    const fill = f.s.find((q) => q.op === 'fill');
    check('a fill tap stores a fill entry with its seed', !!fill && fill.n === 1 && fill.tol === 32, JSON.stringify(f.s));
    check('the square fills with the ink colour', near(f.inside, [229, 26, 26]), JSON.stringify(f.inside));
    check('the fill stays inside the square', near(f.outside, [255, 255, 255]), JSON.stringify(f.outside));

    // ── a stroke over the fill, then a reload ──
    await json(`const doc = __lit.doc; const id = doc.page.beginStroke("canvas", 0.1, 0.3, 0.9, 1, 0.05, "Ink Pen", false);
        for (let i = 0; i <= 20; i++) doc.page.pushPoint(id, 340 + i * 6, 400, 0.6, i * 8); doc.page.endStroke(id); doc.dirty(); __lit.pokeRemote();
        await new Promise(r => setTimeout(r, 1500)); __lit.doc.flush?.(); await new Promise(r => setTimeout(r, 800)); return 1`);
    await d.send('Page.reload', {});
    await wait(3000);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'reboot' });
    const back = await json(`await __lit.openPage("${PAGE}"); await new Promise(r => setTimeout(r, 2500)); const pick = ${PICK};
        return { ops: __lit.doc.strokes().map(q => q.op ?? 'ink'), fill: await pick(400, 450), stroke: await pick(400, 400) }`);
    check('after a reload the fill is in its place among the strokes', JSON.stringify(back.ops) === '["ink","ink","fill","ink"]', JSON.stringify(back.ops));
    check('after a reload the fill replays', near(back.fill, [229, 26, 26]), JSON.stringify(back.fill));
    check('ink drawn after the fill lies over it', near(back.stroke, [26, 77, 229]), JSON.stringify(back.stroke));

    // ── the sharp zoom view: a fill seeded outside its window leaves it to the live canvas ──
    const SHOWN = `[...document.querySelectorAll(".inkdetail canvas")].filter(c => c.style.display === "block").length`;
    const view = (x, y) => json(`__lit.tool = "cursor"; __lit.setView(0, 0, 3); __lit.centerOn(${x}, ${y}); return 1`);
    await view(400, 420);
    check('zoomed in on the fill, the sharp view shows it', (await d.poll(SHOWN, (n) => n > 0, { timeout: 10000 })).ok);
    // the old window rides the pan until the settle: give it time to go
    await view(480, 560);
    await wait(3000);
    // r[verify ink.paint-op.window]
    check('a window that cuts the seed off draws no sharp view', (await json(`return ${SHOWN}`)) === 0);

    // ── eyedropper ──
    await json(`const p = __lit.pan; __lit.setView(p[0], p[1], 1.0); __lit.centerOn(600, 450); __lit.tool = "draw"; __lit.mode = "draw"; __lit.inkColor = [0, 0, 0, 1]; __lit.paintTool = "pick"; await new Promise(r => setTimeout(r, 800)); return 1`);
    [cx, cy] = await scr(400, 460);
    await d.click(cx, cy);
    await wait(800);
    const pk = await json(`return { st: __lit.status, tool: __lit.paintTool }`);
    check('the eyedropper takes the colour the sheet shows', pk.st === 'picked #e51a1a', JSON.stringify(pk));
    check('one pick, then the pen again', pk.tool === 'pen', JSON.stringify(pk));

    // ── colour drop ──
    const chip = await json(`const b = [...document.querySelectorAll("button.rprim")].find(b => (b.title || "").startsWith("ink")); b?.click();
        await new Promise(r => setTimeout(r, 300)); __lit.inkColor = [0.95, 0.78, 0.22, 1]; __lit.fillTol = 10; await new Promise(r => setTimeout(r, 200));
        const c = document.querySelector("button.cdrop:not(.gend)").getBoundingClientRect(); return [c.x + c.width / 2, c.y + c.height / 2, __lit.doc.undoLen()]`);
    [cx, cy] = await scr(800, 400);
    await d.mouse('mousePressed', chip[0], chip[1]);
    for (let i = 1; i <= 6; i++) await d.mouse('mouseMoved', chip[0] + ((cx - chip[0]) * i) / 6, chip[1] + ((cy - chip[1]) * i) / 6);
    await wait(1000); // hold still: it drops
    const dropped = await json(`const s = __lit.doc.strokes().at(-1); return { op: s.op, tol: s.tol }`);
    for (let i = 1; i <= 5; i++) {
        await d.mouse('mouseMoved', cx + i * 20, cy);
        await wait(120);
    }
    await d.mouse('mouseReleased', cx + 100, cy);
    await wait(1200);
    const cd = await json(`const s = __lit.doc.strokes().at(-1); const pick = ${PICK}; return { op: s.op, tol: s.tol, undo: __lit.doc.undoLen(), px: await pick(800, 400) }`);
    check('holding still drops the colour', dropped.op === 'fill' && dropped.tol === 10, JSON.stringify(dropped));
    check('the slide changes the tolerance', cd.op === 'fill' && cd.tol === 70, JSON.stringify(cd));
    check('the drop and its slide are one undo step', cd.undo === chip[2] + 1, `${chip[2]} → ${cd.undo}`);
    check('the drop fills where it lands', near(cd.px, [242, 199, 56]), JSON.stringify(cd.px));
    await json(`document.querySelector("button.rprim[title^=ink]")?.click(); return 1`);

    // ── QuickShape ──
    await json(`__lit.paintTool = "pen"; __lit.tool = "draw"; __lit.mode = "draw"; __lit.inkColor = [0.2, 0.42, 0.86, 1]; __lit.centerOn(600, 750); await new Promise(r => setTimeout(r, 800)); return 1`);
    const ring = async (ox, oy) => {
        const pts = [];
        for (let k = 0; k <= 64; k++) {
            const t = (2 * Math.PI * k) / 60;
            pts.push(await scr(ox + 90 * Math.cos(t) + Math.sin(k * 7) * 3, oy + 60 * Math.sin(t) + Math.cos(k * 5) * 3));
        }
        return pts;
    };
    const drawRing = async (pts, holdMs) => {
        await d.mouse('mousePressed', pts[0][0], pts[0][1]);
        for (const [x, y] of pts.slice(1)) {
            await d.mouse('mouseMoved', x, y);
            await wait(6);
        }
        await wait(holdMs);
        const at = pts[pts.length - 1];
        await d.mouse('mouseReleased', at[0], at[1]);
        await wait(900);
    };
    // the centre and radii of what the stroke stored, and how far its points stray
    const shapeOf = `const s = __lit.doc.strokes().at(-1); const p = s.points; if (p.length < 6) return { n: p.length, op: s.op ?? null, worst: -1, st: __lit.status, tool: __lit.tool, pt: __lit.paintTool }; let cx = 0, cy = 0; for (const q of p) { cx += q[0] / p.length; cy += q[1] / p.length; }
        let x0 = 1e9, x1 = -1e9, y0 = 1e9, y1 = -1e9; for (const q of p) { x0 = Math.min(x0, q[0]); x1 = Math.max(x1, q[0]); y0 = Math.min(y0, q[1]); y1 = Math.max(y1, q[1]); }
        const rx = (x1 - x0) / 2, ry = (y1 - y0) / 2, mx = (x0 + x1) / 2, my = (y0 + y1) / 2;
        let worst = 0; for (const q of p) worst = Math.max(worst, Math.abs(Math.hypot((q[0] - mx) / rx, (q[1] - my) / ry) - 1));
        return { n: p.length, worst, st: __lit.status, pressure: p[5][2] };`;
    await drawRing(await ring(400, 750), 900);
    const held = await json(shapeOf);
    check('a held stroke snaps to an ellipse', /QuickShape: ellipse/.test(held.st) && held.worst < 0.03, JSON.stringify(held));
    check('the snapped stroke keeps the pen pressure', Math.abs(held.pressure - 0.5) < 1e-6, JSON.stringify(held));
    await drawRing(await ring(800, 750), 0);
    const quick = await json(shapeOf);
    check('a quick lift never snaps', quick.worst > 0.03, JSON.stringify(quick));

    // ── gradient, printed ──
    await json(`__lit.paintTool = "gradient"; __lit.gradEnd = [0.2, 0.42, 0.86, 1]; __lit.inkColor = [0.18, 0.72, 0.55, 1]; __lit.centerOn(500, 1100); await new Promise(r => setTimeout(r, 800)); return 1`);
    const [gx0, gy0] = await scr(200, 1100);
    const [gx1] = await scr(800, 1100);
    await d.stroke(Array.from({ length: 11 }, (_, i) => [gx0 + ((gx1 - gx0) * i) / 10, gy0]), { stepMs: 16 });
    await wait(1200);
    const g = await json(`const s = __lit.doc.strokes().at(-1); return { op: s.op, to: s.to, n: s.points.length }`);
    check('a gradient drag stores its two ends and end colour', g.op === 'gradient' && g.n === 2 && Math.abs(g.to[2] - 0.86) < 1e-3, JSON.stringify(g));
    const pr = await json(`__lit.tool = "cursor"; const sh = await __lit.printSheets(); const c = sh[0]; const k = c.width / 1654;
        const at = (x, y) => [...c.getContext("2d").getImageData(Math.round(x * k), Math.round(y * k), 1, 1).data];
        return { left: at(120, 1300), right: at(900, 1300) }`);
    check('the gradient prints from its start colour', near(pr.left, [46, 184, 140], 10), JSON.stringify(pr));
    check('the gradient prints to its end colour', near(pr.right, [51, 107, 219], 10), JSON.stringify(pr));
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'paint tools: all passed' : 'paint tools: FAILED');
process.exit(ok ? 0 : 1);
