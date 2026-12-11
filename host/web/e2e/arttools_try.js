// Artist tooling: Fine Ink is a real brush, the colour picker sets an
// arbitrary colour, a plate pick reads the reference's unfaded colour, and
// a linked plate moves its tracing with it. All user actions are real
// pointer/key input; page reads and arrangement use __lit.
// r[verify ink.brush.fine] r[verify ink.colour-picker]
// r[verify ink.pick.reference] r[verify ink.plate.link] r[verify ink.layer.group]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { deflateSync, crc32 } from 'node:zlib';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

function flatPng(w, h, [r, g, b]) {
    const chunk = (type, data) => {
        const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
        const body = Buffer.concat([Buffer.from(type), data]);
        const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(body) >>> 0);
        return Buffer.concat([len, body, crc]);
    };
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr.set([8, 2, 0, 0, 0], 8);
    const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: w }, () => [r, g, b]).flat())]);
    const raw = Buffer.concat(Array.from({ length: h }, () => row));
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}
const dir = mkdtempSync(join(tmpdir(), 'arttools-'));
const file = join(dir, 'blue.png');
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
const near255 = (c, rgb, tol = 3) => c && rgb.every((v, i) => Math.abs(Math.round(c[i] * 255) - v) <= tol);
const p2s = async (x, y) => json(`const c = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const s = __lit.p2s(${x}, ${y}); return [s[0] + c.left, s[1] + c.top];`);
const picRow = `[...document.querySelectorAll(".layerli")].find((li) => li.querySelector(".platetag code")?.textContent.startsWith("▤"))`;

try {
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1500, height: 1000, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`await __lit.openPage("arttools-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        for (const s of __lit.doc.strokes()) __lit.doc.page.deleteStrokes(JSON.stringify([s.id]));
        __lit.doc.dirty(); __lit.syncCards();
        const p = __lit.pan; __lit.setView(p[0], p[1], 1.0); __lit.centerOn(700, 500); return 1`);
    await d.clickEl('.lensbar button[title^="draw"]');
    await d.clickEl('.lensleft button[title^="draw ink"]');

    // Fine Ink through the brush list, then an arbitrary hex colour through the picker.
    await d.clickQuery(`[...document.querySelectorAll('.brushrow')].find((b) => b.textContent.includes('Fine Ink'))`);
    await d.clickEl('.lensleft button[aria-label="colour picker"]');
    await d.clickEl('[data-color-picker] input.hex');
    await d.key('End');
    for (let i = 0; i < 6; i++) await d.key('Backspace');
    await d.typeKeys('7a4c9f');
    const chosen = await json(`return { c: [...__lit.inkColor], hex: document.activeElement?.value ?? null, pen: __lit.pen.state() }`);
    check('the colour picker writes the arbitrary hex colour', near255(chosen.c, [122, 76, 159]), JSON.stringify(chosen));
    check('Fine Ink takes its fine working size', chosen.pen.brush === 'Fine Ink' && Math.abs(chosen.pen.brushSize - 0.01) < 1e-9, JSON.stringify(chosen.pen));

    let a = await p2s(520, 360), b = await p2s(690, 390);
    await d.stroke(Array.from({ length: 12 }, (_, i) => [a[0] + ((b[0] - a[0]) * i) / 11, a[1] + ((b[1] - a[1]) * i) / 11]));
    await d.waitFor(`__lit.doc.strokes().length === 1`, { label: 'the fine stroke' });
    const st0 = await json(`const s = __lit.doc.strokes().at(-1); return { brush: s.brush, size: s.size, color: s.color, n: s.points.length }`);
    check('a real-input stroke stores Fine Ink at the fine size', st0.brush === 'Fine Ink' && Math.abs(st0.size - 0.01) < 1e-9, JSON.stringify(st0));
    check('the stroke keeps the picked colour', near255(st0.color, [122, 76, 159]), JSON.stringify(st0));

    // A flat blue reference under the ink, faded to a quarter.
    const data = { items: [], files: [file], dragOperationsMask: 1 };
    for (const type of ['dragEnter', 'dragOver', 'drop']) await d.send('Input.dispatchDragEvent', { type, x: 700, y: 520, data });
    await d.waitFor(`__lit.doc.cards().some((c) => c.kind === "image")`, { label: 'the dropped reference' });
    await json(`const c = __lit.doc.cards().find((c) => c.kind === "image"); __lit.doc.setCardKind(c.id, "plate"); c.kind = "plate"; __lit.doc.setCardOpacity(c.id, 0.25); c.opacity = 0.25; __lit.doc.dirty(); __lit.syncCards(); return 1`);
    await d.waitFor(`__lit.doc.engineLayers.has("plate:" + __lit.doc.cards().find((c) => c.kind === "plate").id)`, { label: 'the plate layer' });
    const plate = await json(`const c = __lit.doc.cards().find((c) => c.kind === "plate"); return { id: c.id, x: c.x, y: c.y, w: c.w, h: c.h, opacity: c.opacity }`);
    const cx = plate.x + plate.w / 2, cy = plate.y + plate.h / 2;

    // Ink across the reference, then a plate pick at the same point.
    a = await p2s(cx - 50, cy); b = await p2s(cx + 50, cy);
    await d.stroke(Array.from({ length: 10 }, (_, i) => [a[0] + ((b[0] - a[0]) * i) / 9, a[1]]));
    await d.waitFor(`__lit.doc.strokes().length === 2`, { label: 'ink over the reference' });
    await d.clickEl('.lensleft button[aria-label="eyedropper"]');
    await d.clickEl('button[aria-label="pick from plate"]');
    const at = await p2s(cx, cy);
    await d.click(at[0], at[1]);
    await d.waitFor(`__lit.status.includes('from the plate')`, { label: 'the plate pick' });
    const picked = await json(`return { c: __lit.inkColor, status: __lit.status }`);
    check('a plate pick reads the unfaded reference, not the faded ink-covered sheet', near255(picked.c, [32, 64, 128], 5), JSON.stringify(picked));

    // Link the active ink layer to the plate through the layer strip, then drag the plate.
    await d.clickQuery(`${picRow}.querySelector(".platetag")`);
    await d.clickEl('[data-plate-link]');
    const linked = await json(`const c = __lit.doc.cards().find((c) => c.id === ${JSON.stringify(plate.id)}); const s = __lit.doc.strokes().at(-1); const groups = Array.from(__lit.doc.page.metaKeys()).filter((k) => k.startsWith('inkgroup.')).map((k) => JSON.parse(__lit.doc.page.metaGet(k))); return { groups, layer: s.layer, off: __lit.doc.layerOffset(s.layer), x: c.x, y: c.y }`);
    check('the strip groups the tracing layer with the plate', linked.groups.some((g) => g.members.includes(`card:${plate.id}`) && g.members.includes(linked.layer)), JSON.stringify(linked));
    await d.clickEl('button[title^="move a layer"]');
    const p0 = await p2s(cx, cy);
    await d.mouse('mousePressed', p0[0], p0[1]);
    for (let i = 1; i <= 8; i++) {
        await sleep(20);
        await d.mouse('mouseMoved', p0[0] + i * 8, p0[1] + i * 5, { button: 'left', buttons: 1 });
    }
    await d.mouse('mouseReleased', p0[0] + 64, p0[1] + 40);
    await sleep(1000);
    const moved = await json(`const c = __lit.doc.cards().find((c) => c.id === ${JSON.stringify(plate.id)}); return { x: c.x, y: c.y, off: __lit.doc.layerOffset(${JSON.stringify(linked.layer)}) }`);
    const dx = moved.x - linked.x, dy = moved.y - linked.y;
    check('dragging the plate moves the grouped tracing the same delta', Math.abs(moved.off[0] - dx) < 1 && Math.abs(moved.off[1] - dy) < 1 && Math.hypot(dx, dy) > 20, JSON.stringify({ linked, moved, dx, dy }));

    // The group's affine controls rotate and scale the plate card itself;
    // stampPlate re-renders those pixels from the source under the affine.
    const wh0 = await json(`const c = __lit.doc.cards().find((c) => c.id === ${JSON.stringify(plate.id)}); return { rot: c.rot ?? 0, w: c.w, h: c.h }`);
    await d.clickQuery(`document.querySelector('[data-group-rot]')`);
    await sleep(700);
    await d.clickQuery(`document.querySelector('[data-group-scale]')`);
    await sleep(1000);
    const affine = await json(`const c = __lit.doc.cards().find((c) => c.id === ${JSON.stringify(plate.id)}); return { rot: c.rot ?? 0, w: c.w, h: c.h, status: __lit.status }`);
    check('group rotate and scale apply to the plate', Math.abs(affine.rot - wh0.rot - 15) < 0.5 && affine.w > wh0.w * 1.05, JSON.stringify({ wh0, affine }));

    // General grouping: two arbitrary ink rows selected with real Ctrl-clicks
    // become one group, visible in the panel, and a stroke drag moves both.
    await d.clickEl('button[aria-label="new ink layer"]');
    await d.waitFor(`__lit.doc.layers().some((l) => l.id === 'ink-1') && document.querySelector('[data-layer-row=\"ink-1\"]')`, { label: 'the second ink layer row' });
    const off0 = await json(`return { canvas: __lit.doc.layerOffset('canvas'), ink1: __lit.doc.layerOffset('ink-1') }`);
    await d.clickEl('[data-layer-row="canvas"]');
    await d.clickEl('[data-layer-row="ink-1"]', { modifiers: 4 });
    await d.clickEl('[data-group-create]');
    await d.waitFor(`Array.from(__lit.doc.page.metaKeys()).some((k) => k.startsWith('inkgroup.') && JSON.parse(__lit.doc.page.metaGet(k)).members.includes('canvas') && JSON.parse(__lit.doc.page.metaGet(k)).members.includes('ink-1'))`, { label: 'the ink group write' });
    const grouped = await json(`const groups = Array.from(__lit.doc.page.metaKeys()).filter((k) => k.startsWith('inkgroup.')).map((k) => JSON.parse(__lit.doc.page.metaGet(k))); return { groups, heads: document.querySelectorAll('.grouphead').length, rows: [...document.querySelectorAll('.groupbar code')].map((e) => e.textContent) }`);
    check('ctrl-clicked arbitrary layers form a visible group', grouped.heads > 0 && grouped.groups.some((g) => g.members.includes('canvas') && g.members.includes('ink-1')), JSON.stringify(grouped));
    const q0 = await p2s(520, 360);
    await d.mouse('mousePressed', q0[0], q0[1]);
    for (let i = 1; i <= 6; i++) {
        await sleep(20);
        await d.mouse('mouseMoved', q0[0] + i * 6, q0[1] + i * 4, { button: 'left', buttons: 1 });
    }
    await d.mouse('mouseReleased', q0[0] + 36, q0[1] + 24);
    await sleep(800);
    const offs = await json(`return { canvas: __lit.doc.layerOffset('canvas'), ink1: __lit.doc.layerOffset('ink-1') }`);
    check('dragging one grouped ink layer moves every member together', offs.canvas.every((v, i) => Math.abs(v - off0.canvas[i] - [36, 24][i]) < 2) && offs.ink1.every((v, i) => Math.abs(v - off0.ink1[i] - [36, 24][i]) < 2), JSON.stringify({ off0, offs }));
} finally {
    rmSync(dir, { recursive: true, force: true });
    await close();
    await d.close();
}
if (!ok) throw new Error('arttools e2e failed');
console.log('arttools: ok');
