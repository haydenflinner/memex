/** The heat page (`fields/heat`, lessons/heat.memex) in the browser: a
 *  temperature field drawn as an `Img::Raster` that refines as walks on
 *  spheres accumulate, with the walks themselves drawn over it.
 *
 *  (1) The kit pages compile and their checks pass: the compiled walk is
 *  the interpreter's walk to the bit (`fields/sdf-heat-fast-kit`), and it
 *  finds the devlog's closed forms again (`fields/heat-play`).
 *  (2) The chapter compiles, its checks pass, and its still figures
 *  paint: hot colours by the hot wall, cold by the cold wall, clear
 *  outside the solid.
 *  (3) The game card runs and its raster paints on the canvas.
 *  (4) The picture refines: the walk count rises, the pixels change, the
 *  grain falls, and the error against the exact answer falls.
 *  (5) The pixels are the solver's values: a pixel's colour, read back
 *  through the colour scale, is the hollow ball's closed form at that
 *  cell, within the noise of the walks taken.
 *  (6) The walks are drawn, and they follow the pointer.
 *  (7) The keys work: 2 picks the cube, b cuts the scale into bands.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/heat_try.js
 */
// r[verify page.jit.map]
// r[verify page.jit.grid]
// r[verify page.jit.exact]
import { mkdirSync, writeFileSync } from 'node:fs';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
// HEAT_SHOTS=<dir> keeps pictures of the figures and of the card as it settles
const SHOTS = process.env.HEAT_SHOTS ?? '';
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const shot = async (name, clip = null) => {
    if (!SHOTS) return;
    const png = await d.send('Page.captureScreenshot', { format: 'png', ...(clip ? { clip: { ...clip, scale: 1 } } : {}) });
    writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(png.data, 'base64'));
};
/** A picture of the still figure under `let name`. The sheet scrolls by
 *  the wheel, so wheel until the figure is on screen. */
const shotOfPin = async (name) => {
    if (!SHOTS) return;
    const BOX = `JSON.stringify((() => { const el = document.querySelector('.vizbody[aria-label="${name}, a picture"]'); if (!el) return null; const b = el.getBoundingClientRect(); return { x: b.left, y: b.top, width: b.width, height: b.height, vh: innerHeight }; })())`;
    for (let i = 0; i < 40; i++) {
        const b = await ev(BOX).then(JSON.parse);
        if (!b) return;
        if (b.y >= 120 && b.y + b.height <= b.vh - 20) {
            await elapse(400, 'the scroll settles');
            await shot(`fig-${name}`, { x: Math.max(0, b.x - 12), y: b.y - 12, width: b.width + 24, height: b.height + 24 });
            return;
        }
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 700, y: 600, deltaX: 0, deltaY: Math.max(-500, Math.min(500, b.y - 160)), button: 'none', buttons: 0 });
        await elapse(120, 'the wheel lands');
    }
};
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
// Infra noise every e2e filters: the local health probes, WebGPU in headless.
const NOISE = /WebGPU|webgpu|favicon|7347|__diff\/health|pkg-lite is stale|ERR_CONNECTION_REFUSED/i;

/** Open `page`, run its checks, and answer the report. */
async function openAndCheck(page, minChecks) {
    await ev(`window.__heatPrev = __lit.report ?? null`);
    await d.openPage(page, { listed: true, timeout: 60000 });
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__heatPrev && ((r.results ?? []).length >= ${minChecks} || !!r.compileError); })()`, { timeout: 240000, label: `${page} checks` });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok) }; })()))`);
    check(`${page} compiles`, rep.compileError == null, rep.compileError);
    check(`${page} runs ${minChecks}+ checks, all pass`, rep.count >= minChecks && rep.passed === rep.count, JSON.stringify(rep).slice(0, 900));
}

/** In-page: the canvas of the picture under `let name` and the map from
 *  spec space (y down) to its pixels (raster_try.js has the same reader). */
const PIN = `(name) => {
    const cp = __lit.cardPins;
    const pin = (cp instanceof Map ? [...cp.values()] : Object.values(cp ?? {})).flat().find((p) => p.name === name);
    const cnv = document.querySelector('.vizbody[aria-label="' + name + ', a picture"] canvas');
    if (!pin || !cnv) return null;
    const k = cnv.width / pin.w;
    return { pin, cnv, k, at: (x, y) => [Math.floor((x - pin.vx) * k), Math.floor((y - pin.vy) * k)] };
}`;
const pinPixel = (name, x, y) =>
    ev(`JSON.stringify((() => {
        const p = (${PIN})(${JSON.stringify(name)});
        if (!p) return null;
        const [px, py] = p.at(${x}, ${y});
        return [...p.cnv.getContext('2d').getImageData(px, py, 1, 1).data];
    })())`).then(JSON.parse);

// The colour scale of sdf-heat-fast-kit's `ramp`: five stops, cold to hot.
const STOPS = [[13, 8, 135], [126, 3, 168], [204, 71, 120], [248, 149, 64], [240, 249, 33]];
const ramp = (t) => {
    const s = Math.min(1, Math.max(0, t)) * 4;
    const k = Math.min(3, Math.floor(s));
    return STOPS[k].map((lo, c) => Math.floor(lo + (STOPS[k + 1][c] - lo) * (s - k) + 0.5));
};
/** The temperature a pixel's colour stands for, 0 to 100. */
const unramp = ([r, g, b]) => {
    let best = 0, bd = Infinity;
    for (let i = 0; i <= 1000; i++) {
        const c = ramp(i / 1000);
        const dd = (c[0] - r) ** 2 + (c[1] - g) ** 2 + (c[2] - b) ** 2;
        if (dd < bd) { bd = dd; best = i / 10; }
    }
    return best;
};

const PRIMS = '((__lit.game.rep() || {}).prims || [])';
/** The slice raster of the current frame: its RGBA bytes, top row first.
 *  A frame holds them as a buffer (`bytes`, the bulk feed) or, on the
 *  text wire, as base64 (`data`). */
const slice = async () => {
    const im = await ev(`JSON.stringify((() => {
        const p = ${PRIMS}.find((p) => p.kind === 'image' && p.px_w === p.px_h && p.px_w >= 64);
        if (!p) return null;
        let data = typeof p.data === 'string' ? p.data : null;
        const u8 = p.bytes?.u8;
        if (!data && u8 instanceof Uint8Array) {
            let s = '';
            for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000));
            data = btoa(s);
        }
        return data ? { n: p.px_w, w: p.w, x: p.x, y: p.y, data, smooth: p.smooth ?? null, wire: u8 ? 'bytes' : 'text' } : null;
    })())`).then(JSON.parse);
    if (!im) return null;
    return { ...im, rgba: Buffer.from(im.data, 'base64') };
};
/** Cell (i, j), row 0 at the bottom, of a slice. */
const cell = (s, i, j) => { const o = ((s.n - 1 - j) * s.n + i) * 4; return [s.rgba[o], s.rgba[o + 1], s.rgba[o + 2], s.rgba[o + 3]]; };
/** The grain of a slice: the mean colour step between neighbours inside the solid. */
const grain = (s) => {
    let sum = 0, n = 0;
    for (let j = 0; j < s.n; j++) for (let i = 0; i + 1 < s.n; i++) {
        const a = cell(s, i, j), b = cell(s, i + 1, j);
        if (a[3] !== 255 || b[3] !== 255) continue;
        sum += Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
        n++;
    }
    return n ? sum / n : NaN;
};
const texts = () => ev(`JSON.stringify(${PRIMS}.filter((p) => p.text).map((p) => p.text))`).then(JSON.parse);
const readout = async () => {
    const ts = await texts();
    const num = (re) => { for (const t of ts) { const m = t.match(re); if (m) return Number(m[1].replace(/,/g, '')); } return NaN; };
    return {
        walks: num(/^([0-9,]+) walks a cell/),
        pass: num(/^pass ([0-9,]+)/),
        rms: num(/^now ([0-9.]+)°/),
        at: ts.find((t) => /^at \(/.test(t)) ?? '',
        ts,
    };
};

try {
    // a desk-sized window, so the pictures HEAT_SHOTS keeps show the page
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 960, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);

    // (1) the kits
    await openAndCheck('fields/sdf-heat-fast-kit', 15);
    await openAndCheck('fields/heat-play', 15);

    // (2) the chapter and its still figures
    // a chapter's report holds its own checks; the kits' ran on their pages above
    await openAndCheck('fields/heat', 6);
    await d.waitFor(`['one', 'many', 'field', 'banded'].every((n) => (${PIN})(n))`, { timeout: 120000, label: 'the still figures are pinned' });
    await elapse(800, 'the pins paint');
    // `field`: 256 px over [-1.1, 1.1]²; the hollow is r < 0.5, the wall r in 0.5 .. 1
    const fpx = (x) => ((x / 1.1 + 1) / 2) * 256;
    const hotPx = await pinPixel('field', fpx(0.54), fpx(0));
    const coldPx = await pinPixel('field', fpx(0.96), fpx(0));
    const holePx = await pinPixel('field', fpx(0), fpx(0));
    const cornerPx = await pinPixel('field', 3, 3);
    check('still field: by the hot wall the pixel is hot', !!hotPx && hotPx[3] === 255 && unramp(hotPx) > 55, `${JSON.stringify(hotPx)} = ${hotPx && unramp(hotPx)}°`);
    check('still field: by the cold wall the pixel is cold', !!coldPx && coldPx[3] === 255 && unramp(coldPx) < 35, `${JSON.stringify(coldPx)} = ${coldPx && unramp(coldPx)}°`);
    check('still field: the hollow and the corner are clear', !!holePx && holePx[3] === 0 && !!cornerPx && cornerPx[3] === 0, `${JSON.stringify(holePx)} ${JSON.stringify(cornerPx)}`);
    const env = await ev(`JSON.stringify((() => { const v = __lit.liveVals ?? {}; const g = (k) => (v instanceof Map ? v.get(k) : v[k]); return { fast: g('fast'), truth: g('truth'), same: g('same'), slow: g('slow') }; })())`).then(JSON.parse).catch(() => null);
    console.log(`  page values: ${JSON.stringify(env)}`);
    await shot('page-top');
    for (const n of ['one', 'many', 'field', 'banded']) await shotOfPin(n);

    // (3) the game card
    await ev('__lit.game.on() || __lit.game.start()');
    await d.waitFor('__lit.game.frames() > 2', { timeout: 60000, label: 'the game card runs' });
    check('the game card runs', true);
    await d.waitFor(`${PRIMS}.some((p) => p.kind === 'image' && p.px_w === 128)`, { timeout: 30000, label: 'the slice raster is in the frame' });
    // fullscreen puts the whole field on screen, so a press or a pointer lands on the canvas
    await ev('__lit.game.fs() || __lit.game.fullscreen()');
    await elapse(900, 'the fullscreen layout settles');
    const WALKS = `(() => { for (const p of ${PRIMS}) { const m = p.text && p.text.replace(/,/g, '').match(/^([0-9]+) walks a cell/); if (m) return Number(m[1]); } return -1; })()`;
    // the card started when the page opened; `r` starts it again, so the first pass is on record
    await d.key('r');
    await d.waitFor(`${WALKS} >= 1 && ${WALKS} <= 3`, { timeout: 20000, interval: 20, label: 'the first passes after r' });
    const t0 = Date.now();
    const s0 = await slice();
    const r0 = await readout();
    await shot('card-first-pass');
    check('the frame carries the slice as one 128 by 128 raster', !!s0 && s0.n === 128 && s0.rgba.length === 128 * 128 * 4, JSON.stringify(s0 && { n: s0.n, bytes: s0.rgba.length }));
    check('the raster draws crisp: a cell is one flat square', !!s0 && s0.smooth === false, String(s0?.smooth));
    const insideN = s0 ? Array.from({ length: 128 * 128 }, (_, k) => s0.rgba[k * 4 + 3]).filter((a) => a === 255).length : 0;
    check('the ring is in the picture: 7,976 of the cells', insideN === 7976, String(insideN));
    // one or two walks a cell: nearly every cell is 0° or 100°, salt and pepper
    let ends = 0;
    if (s0) for (let k = 0; k < 128 * 128; k++) if (s0.rgba[k * 4 + 3] === 255) { const t = unramp([s0.rgba[k * 4], s0.rgba[k * 4 + 1], s0.rgba[k * 4 + 2]]); if (t < 1 || t > 99 || Math.abs(t - 50) < 1) ends++; }
    check('the first passes are salt and pepper: every cell is 0°, 50° or 100°', r0.walks <= 2 ? ends === insideN : ends > 0.5 * insideN, `${ends} of ${insideN} at ${r0.walks} walks a cell`);

    // the canvas shows the raster: a point of the wall is a colour of the scale, the hollow is not
    const CANVAS = (gx, gy) => `JSON.stringify((() => {
        const [sx, sy] = __lit.game.g2s(${gx}, ${gy});
        const el = document.elementFromPoint(sx, sy);
        if (!(el instanceof HTMLCanvasElement)) return { tag: el?.tagName ?? null };
        const r = el.getBoundingClientRect();
        const ctx = el.getContext('2d');
        if (!ctx) return { tag: 'canvas, no 2d context' };
        const px = Math.floor((sx - r.left) * el.width / r.width), py = Math.floor((sy - r.top) * el.height / r.height);
        return { rgba: [...ctx.getImageData(px, py, 1, 1).data] };
    })())`;
    // game px of world (x, y): V_X + V_W * ((x / reach + 1) / 2), the same for y
    const gpx = (x, reach = 1.1) => 64 + 512 * ((x / reach + 1) / 2);
    // world y points up, the field's y grows down
    const gpy = (y, reach = 1.1) => 160 + 512 * ((1 - y / reach) / 2);
    const offScale = (c) => { let best = Infinity; for (let i = 0; i <= 200; i++) { const q = ramp(i / 200); best = Math.min(best, Math.hypot(q[0] - c[0], q[1] - c[1], q[2] - c[2])); } return best; };

    // (4) it refines
    const g0 = s0 ? grain(s0) : NaN;
    await d.waitFor(`${WALKS} >= 60`, { timeout: 120000, label: '60 walks a cell' });
    const t1 = Date.now();
    const s1 = await slice();
    const r1 = await readout();
    await shot('card-60-walks');
    const g1 = grain(s1);
    // the left of the wall, away from the drawn walks
    const holeC = await ev(CANVAS(gpx(0), gpy(0))).then(JSON.parse);
    const wallC = await ev(CANVAS(gpx(-0.75), gpy(0))).then(JSON.parse);
    check('the canvas paints the raster: the wall is a colour of the scale, the hollow is not',
        !!wallC.rgba && !!holeC.rgba && offScale(wallC.rgba) < 12 && offScale(holeC.rgba) > 40,
        `${JSON.stringify(wallC)} (${wallC.rgba && offScale(wallC.rgba).toFixed(0)} off the scale) against ${JSON.stringify(holeC)}`);
    check('the walk count rises', r1.walks > r0.walks && r1.pass > r0.pass, `${r0.walks} → ${r1.walks}`);
    check('the pixels change as walks accumulate', !!s0 && !!s1 && !s0.rgba.equals(s1.rgba));
    check('the grain falls', g1 < 0.6 * g0, `${g0.toFixed(1)} → ${g1.toFixed(1)}`);
    await d.waitFor(`${WALKS} >= 240`, { timeout: 180000, label: '240 walks a cell' });
    const t2 = Date.now();
    const rAt2 = await readout();
    await d.key(' ');
    await d.waitFor(`${PRIMS}.some((p) => p.text === 'paused')`, { timeout: 10000, label: 'paused' });
    const s2 = await slice();
    const r2 = await readout();
    await shot('card-240-walks');
    // how fast the card really runs: passes over wall time, between the two waits
    const perPass = (t2 - t1) / Math.max(1, rAt2.pass - r1.pass);
    console.log(`  cadence: ${rAt2.pass - r1.pass} passes in ${t2 - t1} ms, ${perPass.toFixed(0)} ms a pass; ${r1.walks} walks a cell ${t1 - t0} ms after the first pass, ${rAt2.walks} after ${t2 - t0} ms`);
    check('a pass lands in under a second', perPass < 1000, `${perPass.toFixed(0)} ms`);
    const g2 = grain(s2);
    check('the grain keeps falling', g2 < 0.75 * g1, `${g1.toFixed(1)} → ${g2.toFixed(1)}`);
    check('the error against the exact answer falls', r2.rms < 0.6 * r1.rms && r2.rms < 6, `${r1.rms}° at ${r1.walks} walks → ${r2.rms}° at ${r2.walks}`);
    // 1/√walks: the error times √walks stays put
    const law = (r) => r.rms * Math.sqrt(r.walks);
    check('the error follows 1/√walks', law(r2) / law(r1) > 0.7 && law(r2) / law(r1) < 1.4, `${law(r1).toFixed(1)} and ${law(r2).toFixed(1)}`);
    console.log(`  refine: grain ${g0.toFixed(1)} → ${g1.toFixed(1)} → ${g2.toFixed(1)}; rms ${r1.rms}° at ${r1.walks} walks, ${r2.rms}° at ${r2.walks}`);

    // (5) the pixels are the solver's values: the closed form 100 (1/r − 1), cell by cell
    let worst = 0, seen = 0, off = 0;
    for (let j = 4; j < 128; j += 7) for (let i = 4; i < 128; i += 7) {
        const c = cell(s2, i, j);
        const x = -1.1 + (2.2 / 128) * (i + 0.5), y = -1.1 + (2.2 / 128) * (j + 0.5);
        const r = Math.hypot(x, y);
        const inWall = r > 0.5 && r < 1;
        if (!inWall) { if (c[3] === 255 && (r < 0.48 || r > 1.02)) off++; continue; }
        if (c[3] !== 255) { if (r > 0.52 && r < 0.98) off++; continue; }
        if (r < 0.53 || r > 0.97) continue;
        const exact = 100 * (1 / r - 1);
        const sigma = Math.sqrt(Math.max(exact * (100 - exact), 25) / r2.walks);
        // one step of the colour scale is about 0.15°, far under the noise
        worst = Math.max(worst, Math.abs(unramp(c) - exact) / sigma);
        seen++;
    }
    check('a pixel is the closed form at its cell, within the noise of its walks', seen > 120 && worst < 5, `${seen} cells, worst ${worst.toFixed(2)} sigma`);
    check('cells outside the solid are clear, cells inside are not', off === 0, `${off} wrong`);
    console.log(`  field against 100 (1/r − 1): ${seen} cells, worst ${worst.toFixed(2)} sigma at ${r2.walks} walks a cell`);

    // (6) the walks are drawn, and they follow the pointer
    // an open path with every point on the slice (the error chart is to the right of it)
    const walkPaths = () => ev(`JSON.stringify(${PRIMS}.filter((p) => p.kind === 'path' && !p.closed && (p.points ?? []).length >= 2 && p.points.every((q) => q[0] >= 64 && q[0] <= 576 && q[1] >= 160 && q[1] <= 672)).map((p) => p.points.length))`).then(JSON.parse);
    const w0 = await walkPaths();
    check('ten walks are drawn over the field', w0.length === 10 && w0.every((n) => n >= 2), `${JSON.stringify(w0)} ${await ev(`JSON.stringify(${PRIMS}.filter((p) => p.kind === 'path').slice(0, 3).map((p) => ({ ...p, points: (p.points ?? []).slice(0, 2) })))`)}`.slice(0, 600));
    await d.key(' ');
    await d.waitFor(`!${PRIMS}.some((p) => p.text === 'paused')`, { timeout: 10000, label: 'running again' });
    const [mx, my] = await ev(`__lit.game.g2s(${gpx(0)}, ${gpy(-0.56)})`);
    await d.mouse('mouseMoved', mx, my);
    await d.waitFor(`${PRIMS}.some((p) => p.text && /^at \\(-?0\\.0[0-9], -0\\.5[0-9]\\)/.test(p.text))`, { timeout: 20000, label: 'the point follows the pointer' }).catch(() => {});
    const r3 = await readout();
    check('the point follows the pointer', /^at \(-?0\.0[0-9], -0\.5[0-9]\)/.test(r3.at), r3.at);
    const hotLine = r3.ts.find((t) => /walks drawn end on the hot wall/.test(t)) ?? '';
    check('by the hot wall most of the drawn walks end hot', Number(hotLine.match(/^([0-9]+) of/)?.[1] ?? -1) >= 5, hotLine);
    const near = Number(r3.at.match(/:\s+([0-9.]+)°/)?.[1] ?? NaN);
    check('and the temperature there is near 79°, the closed form at r = 0.56', Math.abs(near - 100 * (1 / 0.56 - 1)) < 12, r3.at);

    await shot('card-pointer');

    // (7) the keys
    await d.key('2');
    await d.waitFor(`${PRIMS}.some((p) => p.text && /^at the centre/.test(p.text))`, { timeout: 20000, label: 'the cube' });
    const r4 = await readout();
    check('2 picks the cube and starts it again', r4.walks < r2.walks && r4.ts.some((t) => /^at the centre/.test(t)), `${r4.walks} walks`);
    await d.waitFor(`${WALKS} >= 100`, { timeout: 120000, label: 'the cube takes 100 walks a cell' });
    const cube = await slice();
    await shot('card-cube');
    // the cube [-1, 1]² over reach 1.1: just under its top face is hot, just above its floor is cold
    const ci = (x) => Math.floor(((x / 1.1 + 1) / 2) * 128);
    const topT = unramp(cell(cube, ci(0), ci(0.93))), lowT = unramp(cell(cube, ci(0), ci(-0.9)));
    check('the cube is hot under its top face and cold at its floor', topT > 75 && lowT < 12, `${topT}° and ${lowT}°`);
    const centre = (await readout()).ts.find((t) => /^at the centre/.test(t)) ?? '';
    check('the cube\'s centre comes to 100/6', Math.abs(Number(centre.match(/: ([0-9.]+)°/)?.[1] ?? NaN) - 100 / 6) < 12, centre);
    await d.key('b');
    await elapse(900, 'a banded frame lands');
    const banded = await slice();
    await shot('card-cube-bands');
    const colours = new Set();
    for (let k = 0; k < 128 * 128; k++) if (banded.rgba[k * 4 + 3] === 255) colours.add(banded.rgba.readUIntBE(k * 4, 3));
    check('b cuts the scale into ten bands', colours.size >= 3 && colours.size <= 10, `${colours.size} colours`);

    const errs = (d.consoleErrors ?? []).filter((e) => !NOISE.test(e));
    check('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    check('run', false, String(e?.stack ?? e).slice(0, 900));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'heat: all ok' : 'heat: FAILED');
process.exit(ok ? 0 : 1);
