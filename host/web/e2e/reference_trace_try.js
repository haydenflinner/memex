// Tracing a picture: a dropped image goes under the ink as a plate, fades
// with the stack's slider, and takes pen strokes over it that keep their
// own strength. Hiding the picture leaves the drawing alone, on the print
// too. Every step is the input a person makes: a file drop, clicks on the
// stack's own controls, a slider drag, a pen stroke.
//
// The picture is a flat blue square made here. No real photograph is part
// of this test.
// r[verify ink.reference] r[verify ink.reference.fade]
// r[verify ink.reference.under] r[verify ink.reference.alone]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { deflateSync, crc32 } from 'node:zlib';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

/// A w×h PNG of one colour.
function flatPng(w, h, [r, g, b]) {
    const chunk = (type, data) => {
        const len = Buffer.alloc(4);
        len.writeUInt32BE(data.length);
        const body = Buffer.concat([Buffer.from(type), data]);
        const crc = Buffer.alloc(4);
        crc.writeUInt32BE(crc32(body) >>> 0);
        return Buffer.concat([len, body, crc]);
    };
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(w, 0);
    ihdr.writeUInt32BE(h, 4);
    ihdr.set([8, 2, 0, 0, 0], 8); // 8 bits, RGB
    const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: w }, () => [r, g, b]).flat())]);
    const raw = Buffer.concat(Array.from({ length: h }, () => row));
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

const dir = mkdtempSync(join(tmpdir(), 'reftrace-'));
const file = join(dir, 'blue-square.png');
writeFileSync(file, flatPng(240, 240, [32, 64, 128]));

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
// the picture card, and its engine layer's row in darkly's tree
const CARD = `const card = () => __lit.doc.cards().find((c) => c.kind === "image" || c.kind === "plate");`;
const ROW = `const row = async () => { const id = __lit.doc.engineLayers.get("plate:" + card().id); if (id === undefined) return null; const t = await __lit.engine.api.layerTree(); const f = (ns) => { for (const n of ns) { if (n.id === id) return n; const c = n.children && f(n.children); if (c) return c; } return null; }; const n = f(t.layers); return n && { opacity: n.opacity, visible: n.visible }; };`;
// the first printed sheet's [r, g, b] at page points
const PRINT = `const rgb = async (pts) => { const [s] = await __lit.printSheets(); const k = s.width / 1654; const g = s.getContext("2d"); return pts.map(([x, y]) => [...g.getImageData(Math.round(x * k), Math.round(y * k), 1, 1).data].slice(0, 3)); };`;
// a page point on the screen
const p2s = async (x, y) => json(`const c = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const s = __lit.p2s(${x}, ${y}); return [s[0] + c.left, s[1] + c.top];`);
const picRow = `[...document.querySelectorAll(".layerli")].find((li) => li.querySelector(".platetag code")?.textContent.startsWith("▤"))`;
/// Drag the picture strip's slider to `pct` with the mouse.
async function fadeTo(pct) {
    const [x, y, w, h, cur] = await json(`const e = document.querySelector("[data-card-look] input.opacity"); const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height, Number(e.value)];`);
    const at = (p) => x + 8 + ((w - 16) * p) / 100;
    // a range input follows only moves that carry the left button
    const cy = y + h / 2;
    await d.mouse('mouseMoved', at(cur), cy);
    await d.mouse('mousePressed', at(cur), cy);
    for (let i = 1; i <= 8; i++) {
        await sleep(20);
        await d.mouse('mouseMoved', at(cur) + ((at(pct) - at(cur)) * i) / 8, cy, { button: 'left', buttons: 1 });
    }
    await d.mouse('mouseReleased', at(pct), cy);
    await sleep(400);
}
try {
    // a desktop window: the draw lens docks a rail on each side, and the
    // driver's own window is 756 px wide
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1500, height: 1000, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await ev(`(async () => { await __lit.openPage("reference-trace-e2e"); await new Promise(r => setTimeout(r, 1500)); for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id); for (const s of __lit.doc.strokes()) __lit.doc.page.deleteStrokes(JSON.stringify([s.id])); __lit.doc.dirty(); __lit.syncCards(); })()`);
    await d.clickEl('.lensbar button[title^="draw"]');
    await d.waitForEl('.lensright .layerli');

    // 1. place: a file dropped on the sheet is a picture card there
    const data = { items: [], files: [file], dragOperationsMask: 1 };
    for (const type of ['dragEnter', 'dragOver', 'drop']) await d.send('Input.dispatchDragEvent', { type, x: 700, y: 520, data });
    await d.waitFor(`__lit.doc.cards().some((c) => c.kind === "image")`, { label: 'the dropped picture' });
    const placed = await json(`${CARD} const c = card(); const at = __lit.s2p(700 - document.querySelector(".canvas-wrap canvas").getBoundingClientRect().left, 520 - document.querySelector(".canvas-wrap canvas").getBoundingClientRect().top); return { kind: c.kind, opacity: c.opacity, x: c.x, y: c.y, w: c.w, h: c.h, at };`);
    check('a dropped file is an image card at the drop point', placed.kind === 'image' && Math.abs(placed.x - placed.at[0]) < 4 && Math.abs(placed.y - placed.at[1]) < 4, JSON.stringify(placed));
    check('a fresh picture paints at full strength', placed.opacity === 1, JSON.stringify(placed));

    // 2. the stack row opens the picture's strip, and a picture in view stays put
    const view0 = await json(`return [__lit.zoom, ...__lit.pan];`);
    await d.clickQuery(`${picRow}.querySelector(".platetag")`);
    await d.waitForEl('[data-card-look]');
    const view1 = await json(`return [__lit.zoom, ...__lit.pan];`);
    check('a click on the row of a picture in view does not move the camera', view0.every((v, i) => Math.abs(v - view1[i]) < 1e-6), JSON.stringify([view0, view1]));

    // 3. under the ink: the strip's place button makes it a plate
    await d.clickEl('[data-card-look] [data-place]');
    await d.waitFor(`__lit.doc.cards().some((c) => c.kind === "plate") && __lit.doc.engineLayers.has("plate:" + __lit.doc.cards().find((c) => c.kind === "plate").id)`, { label: 'the plate layer' });
    check('the place button reads under ink', (await ev(`document.querySelector("[data-place]").dataset.place`)) === 'under');

    // 4. fade: a slider drag is the card's opacity, the engine layer's, and one undo step
    const undo0 = await ev(`__lit.doc.undoLen()`);
    await fadeTo(30);
    const faded = await json(`${CARD} ${ROW} return { card: card().opacity, engine: await row(), pct: document.querySelector("[data-card-look] .pct").textContent, undo: __lit.doc.undoLen() };`);
    check('the drag stores the opacity on the card', faded.card > 0.22 && faded.card < 0.38, JSON.stringify(faded));
    check('the plate layer takes it at once', faded.engine && Math.abs(faded.engine.opacity - faded.card) < 1e-3, JSON.stringify(faded));
    check('the whole drag is one undo step', faded.undo === undo0 + 1, `${undo0} -> ${faded.undo}`);
    await d.clickQuery(`document.querySelector(".canvas-wrap canvas")`, { through: true });
    await d.key('z');
    await d.waitFor(`__lit.doc.cards().find((c) => c.kind === "plate").opacity === 1`, { label: 'undo of the fade' });
    await sleep(400);
    const undone = await json(`${CARD} ${ROW} return { card: card().opacity, engine: await row() };`);
    check('undo puts the plate layer back to full strength', undone.engine && Math.abs(undone.engine.opacity - 1) < 1e-3, JSON.stringify(undone));
    await d.key('y');
    await d.waitFor(`__lit.doc.cards().find((c) => c.kind === "plate").opacity < 1`, { label: 'redo of the fade' });
    await sleep(400);
    const redone = await json(`${CARD} ${ROW} return { card: card().opacity, engine: await row() };`);
    check('redo fades it again', redone.engine && Math.abs(redone.engine.opacity - faded.card) < 1e-3, JSON.stringify(redone));

    // 5. draw: a pen stroke on a fresh ink layer, across the plate
    await d.clickEl('.lensright button[title="new ink layer"]');
    await sleep(600);
    await d.clickEl('.lensleft button[title^="draw ink"]');
    await d.clickQuery(`document.querySelectorAll(".lensleft .swatch")[6]`);
    const c0 = await json(`${CARD} const c = card(); return [c.x, c.y, c.w, c.h];`);
    const mid = [c0[0] + c0[2] / 2, c0[1] + c0[3] / 2];
    const a = await p2s(c0[0] + 20, mid[1]), b = await p2s(c0[0] + c0[2] - 20, mid[1]);
    await d.mouse('mouseMoved', a[0], a[1]);
    await d.stroke(Array.from({ length: 31 }, (_, i) => [a[0] + ((b[0] - a[0]) * i) / 30, a[1]]), { stepMs: 12 });
    await d.waitFor(`__lit.doc.strokes().length === 1`, { label: 'the stroke' });
    const drawn = await json(`const s = __lit.doc.strokes()[0]; return { layer: s.layer, strip: !!document.querySelector("[data-card-look]"), strokes: JSON.stringify(__lit.doc.strokes()) };`);
    check('the stroke is ink on its own layer, not on the picture', drawn.layer.startsWith('ink-'), drawn.layer);
    check('the picture strip stays through a pen stroke', drawn.strip);

    // the look strips follow what is active: a strip added after the first
    // run of its each block once never attached under the dev server
    await d.clickQuery(`[...document.querySelectorAll(".layerli .layerrow")].find((b) => b.querySelector("code")?.textContent.trim() === "canvas")`);
    await d.waitFor(`document.querySelector(".look[data-layer]")?.dataset.layer === "canvas"`, { label: 'the layer strip for canvas' });
    await d.clickQuery(`[...document.querySelectorAll(".layerli .layerrow")].find((b) => b.querySelector("code")?.textContent.trim() === ${JSON.stringify(drawn.layer)})`);
    await d.waitFor(`document.querySelector(".look[data-layer]")?.dataset.layer === ${JSON.stringify(drawn.layer)}`, { label: 'the layer strip for the ink layer' });
    check('the layer strip follows the active layer', true);

    // 6. the ink keeps its strength over the faded plate: on the print the
    // stroke is dark and the plate beside it is the blue mixed toward white
    await ev(`(async () => { __lit.pokeRemote?.(); await new Promise(r => setTimeout(r, 800)); })()`);
    const pts = `[[${mid[0]}, ${mid[1]}], [${mid[0]}, ${c0[1] + c0[3] * 0.2}], [${c0[0] - 60}, ${mid[1]}]]`;
    const shown = await json(`${PRINT} const [ink, plate, paper] = await rgb(${pts}); return { ink, plate, paper };`);
    check('print: the stroke over the plate is at full strength', shown.ink[0] < 90 && shown.ink[2] < 90, JSON.stringify(shown));
    check('print: the faded plate is its blue mixed toward the paper', shown.plate[2] > shown.plate[0] + 15 && shown.plate[0] > 150 && shown.plate[0] < 235, JSON.stringify(shown));
    check('print: paper beside the plate is white', shown.paper.every((v) => v > 240), JSON.stringify(shown));

    // 7. alone: the row's eye hides the picture, and no stroke changes
    await d.clickQuery(`${picRow}.querySelector('button[title="show/hide card"]')`);
    await d.waitFor(`__lit.doc.cards().find((c) => c.kind === "plate").hidden === true`, { label: 'the hidden plate' });
    await sleep(400);
    const hidden = await json(`${CARD} ${ROW} ${PRINT} const [ink, plate] = await rgb(${pts}); return { engine: await row(), ink, plate, same: JSON.stringify(__lit.doc.strokes()) === ${JSON.stringify(drawn.strokes)}, opacity: card().opacity };`);
    check('the hidden plate does not paint', hidden.engine && hidden.engine.visible === false, JSON.stringify(hidden.engine));
    check('hiding the picture changes no stroke', hidden.same);
    check('print: the drawing alone, ink dark on white paper', hidden.ink[0] < 90 && hidden.plate.every((v) => v > 240), JSON.stringify(hidden));
    check('a hidden picture keeps its fade', Math.abs(hidden.opacity - faded.card) < 1e-9, String(hidden.opacity));

    // 8. shown again after a rebuild from the page: the fade is page state
    await d.clickQuery(`${picRow}.querySelector('button[title="show/hide card"]')`);
    await d.waitFor(`__lit.doc.cards().find((c) => c.kind === "plate").hidden !== true`, { label: 'the shown plate' });
    const rebuilt = await json(`${CARD} ${ROW} const d = __lit.doc; const loaded = d.cards().find((c) => c.kind === "plate").opacity; await d.resync(__lit.engine); __lit.syncCards(); await new Promise(r => setTimeout(r, 1200)); return { loaded, engine: await row() };`);
    check('a rebuild keeps the plate faded', rebuilt.engine && rebuilt.engine.visible !== false && Math.abs(rebuilt.engine.opacity - faded.card) < 1e-3, JSON.stringify(rebuilt));

    // 9. back over the ink: an image card's frame takes the same fade
    await d.clickEl('[data-card-look] [data-place]');
    await d.waitFor(`__lit.doc.cards().some((c) => c.kind === "image")`, { label: 'the image card again' });
    await d.waitForEl('.imageframe');
    const over = await json(`return { frame: Number(getComputedStyle(document.querySelector(".imageframe")).opacity), place: document.querySelector("[data-place]").dataset.place };`);
    check('over the ink, the image frame shows the fade', Math.abs(over.frame - faded.card) < 0.01 && over.place === 'over', JSON.stringify(over));

    // 10. the draw rail: every pen control takes its own click, and the
    // paint tools sit above the brush list, on screen without a scroll
    const rail = await json(`const hit = (s) => { const b = document.querySelector(s); if (!b) return "missing"; const r = b.getBoundingClientRect(); const t = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return t === b || b.contains(t) ? "ok" : "covered by " + (t?.className ?? "nothing"); }; const list = document.querySelector(".lensleft .brushlist").getBoundingClientRect(); const pick = document.querySelector('.lensleft button[aria-label="eyedropper"]').getBoundingClientRect(); return { erase: hit('.lensleft button[title^="erase ink"]'), settings: hit('.lensleft button[title^="brush settings"]'), gradient: hit('.lensleft button[title^="gradient stroke"]'), edit: hit('.lensleft button[title^="edit last stroke"]'), pick: hit('.lensleft button[aria-label="eyedropper"]'), pickAboveList: pick.bottom <= list.top, pickOnScreen: pick.bottom < innerHeight };`);
    check('eraser, brush settings, gradient and edit-stroke buttons are not covered', [rail.erase, rail.settings, rail.gradient, rail.edit].every((v) => v === 'ok'), JSON.stringify(rail));
    check('the eyedropper is above the brush list and on screen', rail.pick === 'ok' && rail.pickAboveList && rail.pickOnScreen, JSON.stringify(rail));
    await d.clickEl('.lensleft button[title^="erase ink"]');
    check('a click on the eraser arms it', await ev(`document.querySelector('.lensleft button[title^="erase ink"]').classList.contains("active")`));
    await d.clickEl('.lensleft button[title^="erase ink"]');

    // 11. the status chip keeps off the tool rail
    await d.clickEl('.lensright button[title="new ink layer"]');
    await d.waitForEl('.status');
    const chip = await json(`const s = document.querySelector(".status").getBoundingClientRect(), r = document.querySelector(".lensleft").getBoundingClientRect(); return { chip: s.left, rail: r.right, text: document.querySelector(".status").textContent };`);
    check('the status chip does not lie over the tool rail', chip.chip >= chip.rail, JSON.stringify(chip));
    await d.clickEl('.lensleft button[title^="draw ink"]');
    check('the pen arms while a status shows', (await ev(`__lit.tool`)) === 'draw');
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
    rmSync(dir, { recursive: true, force: true });
}
console.log(ok ? 'reference trace: all passed' : 'reference trace: FAILED');
process.exit(ok ? 0 : 1);
