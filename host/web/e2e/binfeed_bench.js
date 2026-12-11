/** Transport bench for bulk data: what it costs to carry an
 *  `Img::Raster`'s pixels from the eval wasm to a canvas, on the text
 *  wire (base64 in JSON) and on the bulk feed (`src/bulk.ts`, a
 *  buffer beside the JSON). It runs the app's own code in the app's own
 *  page: the eval worker, the game instance, the decode a painter does.
 *
 *  Three parts, each at every `--sides` size (default 256 and 512):
 *
 *  (1) **page**: one live pass over a page whose `let` holds a raster,
 *      to a canvas that shows it. `run` is the worker call, `parse` the
 *      `JSON.parse` (with the buffers put in place, on the bulk
 *      feed), `decode` the bytes to something `drawImage` takes,
 *      `draw` the `drawImage`. A second page computes the same pixels
 *      and draws none of them: its `run` is the cost of the program, so
 *      `transport` = raster run − compute run + parse + decode + draw.
 *  (2) **game**: a session that draws a bitmap with new pixels every
 *      frame, painted on a canvas the size of a game's (960 by 720).
 *      `frame` is `gameFrameAt` and its parse; `paint` is the rest of a
 *      frame, the bytes to something `drawImage` takes and the
 *      `drawImage`. A run is 60 frames and one read of the canvas at the
 *      end, which makes the browser finish every draw; the figures are
 *      per frame. An idle game (no raster) is the floor.
 *  (3) **edit**: the app itself. A page with one code card; an edit to
 *      the card changes every pixel; the time runs from the edit to the
 *      new pixel on the picture's canvas.
 *
 *  Each figure is the median of `--runs` runs (default 9) after two
 *  that do not count; the lowest is beside it. `BENCH` lines are the
 *  ones to quote. The bench opens an empty page first: a page with prose
 *  keeps the main thread busy (the welcome page re-bakes on a timer),
 *  and a reply from the worker then waits. `long` counts the main
 *  thread's tasks over 50 ms during a row; a row with many is suspect.
 *
 *  `--kinds hold,fn,raster` splits the page cost: a `let` that only holds
 *  the list, a `live_*` fn that only draws it, and the usual page.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/binfeed_bench.js [--sides 256,512] [--runs 9] [--only page,game,edit] [--kinds raster] [--modes text,bulk]
 */
// r[verify page.bulk.transfer]
// r[verify page.bulk.frame]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };
const SIDES = arg('--sides', '256,512').split(',').map(Number);
const RUNS = Number(arg('--runs', '9'));
const ONLY = arg('--only', 'page,game,edit').split(',');
/** The page variants and the wires to run them on (see `pageSrc`). */
const KINDS = arg('--kinds', 'raster').split(',');
const MODES = arg('--modes', 'text,bulk').split(',');

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;

const RAMP = `
fn ramp(n: int, blue: int) -> [int] {
    let out = []
    for j in 0 .. n {
        for i in 0 .. n {
            out.push(((i * 255 ~/ (n - 1)) << 16) | ((j * 255 ~/ (n - 1)) << 8) | blue)
        }
    }
    out
}
`;
// Four pages with the same pixel loop. `compute` only counts the pixels.
// `hold` binds the list to a `let` and draws nothing: what it adds is the
// cost of a long list as a top-level value (the env the host reads).
// `fn` draws the raster from a `live_*` fn, so no `let` holds the list:
// what it adds is the cost of the pixels alone. `raster` is the usual
// page, a `let` that holds the picture: both costs.
const RASTER = (blue) => `[Img::Raster { x = 0.0px, y = 0.0px, w = 256.0px, h = 256.0px, cols = cells, pixels = ramp(cells, ${blue}) }]`;
const pageSrc = (kind, n, blue = 64) =>
    `${RAMP}\nlet cells = ${n}\n` +
    (kind === 'compute'
        ? `let count = ramp(cells, ${blue}).len()\n`
        : kind === 'hold'
          ? `let px = ramp(cells, ${blue})\nlet count = px.len()\n`
          : kind === 'fn'
            ? `fn live_pic() -> [Img] {\n    ${RASTER(blue)}\n}\n`
            : `let pic = ${RASTER(blue)}\n`);
// The list is made by doubling, so a large one fits the first frame's op
// budget; every pixel is the same blue, and each frame changes pixel 0.
const gameSrc = (kind, n) =>
    `let cells = ${n}\nlet px = [0x204080]\nwhile px.len() < cells * cells { px = px + px }\nlet t = 0\nwhile !game::quitting() {\n` +
    (kind === 'idle'
        ? `    game::text(0.0px, 0.0px, "idle", 10.0px, "#fff");\n`
        : `    px[0] = t\n    game::draw([Img::Raster { x = 0.0px, y = 0.0px, w = 256.0px, h = 256.0px, cols = cells, pixels = px }]);\n`) +
    `    t += 1\n    game::yield_frame();\n}\n`;

/** In the page: the stats of a list of ms. */
const LIB = `
const med = (v) => { const s = [...v].sort((a, b) => a - b); return s.length ? s[Math.floor(s.length / 2)] : NaN; };
const lo = (v) => Math.min(...v);
const stat = (rows, keys) => Object.fromEntries(keys.map((k) => [k, { med: med(rows.map((r) => r[k])), min: lo(rows.map((r) => r[k])) }]));
const now = () => performance.now();
const imageOf = (v) => {
    let hit = null;
    const walk = (x) => {
        if (hit || !x || typeof x !== 'object') return;
        if (Array.isArray(x)) { if (x.length && typeof x[0] !== 'object') return; x.forEach(walk); return; }
        if (x.kind === 'image' && (x.data || x.bytes)) { hit = x; return; }
        for (const k in x) walk(x[k]);
    };
    walk(v);
    return hit;
};
// the size of a picture's canvas on the page: 256 px at 2 device pixels a px, and a margin
const target = (() => { const c = document.createElement('canvas'); c.width = c.height = 640; return c.getContext('2d'); })();
const longs = [];
try { new PerformanceObserver((l) => { for (const e of l.getEntries()) longs.push(e.duration); }).observe({ entryTypes: ['longtask'] }); } catch {}
const longCount = async () => { await new Promise((r) => setTimeout(r, 60)); return longs.length; };
`;

/** (1) One live pass, to a canvas. `mode` is 'text' or 'bulk'. */
const PAGE = `async (src, compute, mode, runs, wantImage) => {
    ${LIB}
    const { evalClient } = await __lit.mod('evalclient');
    const bulk = await __lit.mod('bulk');
    const ck = await __lit.mod('canvaskit');
    const ink = '#1b1b1b';
    const rows = [];
    let bytesOnWire = 0, viaBuffer = false, shape = null;
    for (let i = 0; i < runs + 2; i++) {
        const c0 = now();
        await evalClient.liveDraws(compute, ink, false, true, null);
        const computeMs = now() - c0;
        const t0 = now();
        const reply = mode === 'bulk' ? await evalClient.liveDrawsBulk(src, ink, false, true, null) : await evalClient.liveDraws(src, ink, false, true, null);
        const t1 = now();
        const rep = mode === 'bulk' ? bulk.bulkParse(reply) : JSON.parse(reply);
        const t2 = now();
        if (rep.compileError) throw new Error(rep.compileError);
        const s = imageOf(rep.envDraw) ?? imageOf(rep.scenes);
        if (!s && wantImage) throw new Error('the page drew no image spec');
        let t3 = t2, t4 = t2;
        if (s) {
            let img;
            if (s.bytes) img = ck.bytesCanvas(s.bytes.u8, s.px_w, s.px_h);
            else img = await createImageBitmap(new ImageData(ck.b64Clamped(s.data), s.px_w, s.px_h));
            t3 = now();
            target.drawImage(img, 64, 64, 512, 512);
            const px = target.getImageData(320, 320, 1, 1).data; // makes the browser finish the draw
            t4 = now();
            if (px[3] !== 255) throw new Error('the picture did not draw');
            viaBuffer = !!s.bytes;
            shape = [s.px_w, s.px_h];
        }
        bytesOnWire = mode === 'bulk' ? reply.json.length : reply.length;
        if (i >= 2) rows.push({ compute: computeMs, run: t1 - t0, parse: t2 - t1, decode: t3 - t2, draw: t4 - t3, transport: (t1 - t0) - computeMs + (t4 - t1), total: t4 - t0 });
    }
    return { ...stat(rows, ['compute', 'run', 'parse', 'decode', 'draw', 'transport', 'total']), json: bytesOnWire, viaBuffer, shape, long: await longCount() };
}`;

/** (2) Game frames with a new bitmap each. `mode` is 'text', 'bulk' or 'idle'. */
const GAME = `async (src, mode, runs) => {
    ${LIB}
    const { gameHost } = await __lit.mod('gamehost');
    const bulk = await __lit.mod('bulk');
    const ck = await __lit.mod('canvaskit');
    const h = await gameHost();
    const slot = 61, ink = '#1b1b1b', FRAMES = 60;
    h.gameStartAt(slot, src, undefined);
    const input = JSON.stringify({ dt: '16.7ms', held: [] });
    // a canvas the size of a game's, as the game's is: no read hint
    const field = document.createElement('canvas');
    field.width = 960; field.height = 720;
    const g = field.getContext('2d');
    const rows = [];
    let json = 0, viaBuffer = false;
    try {
        for (let i = 0; i < runs + 2; i++) {
            let frameMs = 0;
            const t0 = now();
            for (let f = 0; f < FRAMES; f++) {
                const a = now();
                let rep;
                if (mode === 'bulk') rep = bulk.bulkParse(bulk.bulkCall(h, () => h.gameFrameAt(slot, input, ink)));
                else { const j = h.gameFrameAt(slot, input, ink); json = j.length; rep = JSON.parse(j); }
                frameMs += now() - a;
                if (rep.error) throw new Error(rep.error);
                if (mode === 'idle') continue;
                const s = rep.prims.find((p) => p.kind === 'image');
                if (!s) throw new Error('the frame drew no image spec: ' + JSON.stringify(rep).slice(0, 300));
                let img;
                if (s.bytes) img = ck.bytesCanvas(s.bytes.u8, s.px_w, s.px_h);
                else img = await createImageBitmap(new ImageData(ck.b64Clamped(s.data), s.px_w, s.px_h));
                g.drawImage(img, 100, 100, 512, 512);
                viaBuffer = !!s.bytes;
            }
            // one read makes the browser finish all 60 draws
            const px = g.getImageData(300, 300, 1, 1).data;
            const total = now() - t0;
            if (mode !== 'idle' && px[3] !== 255) throw new Error('the frames did not draw');
            if (i >= 2) rows.push({ frame: frameMs / FRAMES, paint: (total - frameMs) / FRAMES, total: total / FRAMES });
        }
    } finally {
        h.gameStopAt(slot);
    }
    return { ...stat(rows, ['frame', 'paint', 'total']), json, viaBuffer, long: await longCount() };
}`;

/** The canvas of the picture under `let pic`, or null. */
const PIC = `(() => document.querySelector('.vizbody[aria-label="pic, a picture"] canvas'))()`;
/** The blue of the picture's middle pixel, or -1. */
const BLUE = `(() => { const c = ${PIC}; if (!c || !c.width) return -1; const q = c.getContext('2d').getImageData(c.width >> 1, c.height >> 1, 1, 1).data; return q[3] === 255 ? q[2] : -1; })()`;

/** (3) In the page: edit the card's blue to `to` and time the picture. */
const EDIT = `async (from, to) => {
    const c = __lit.cards.find((c) => c.kind === 'code' && c.text.includes('pixels = ramp(cells, '));
    const key = 'pixels = ramp(cells, ';
    const at = c.text.indexOf(key) + key.length;
    const t0 = performance.now();
    __lit.doc.spliceCard(c.id, at, String(from).length, String(to));
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
    return await new Promise((res) => {
        const tick = () => {
            if (${BLUE} === to) return res(performance.now() - t0);
            if (performance.now() - t0 > 20000) return res(-1);
            requestAnimationFrame(tick);
        };
        tick();
    });
}`;

const f = (x) => (Number.isFinite(x) ? x.toFixed(2) : '—');
const line = (label, s, keys) => `${label}  ` + keys.map((k) => `${k} ${f(s[k].med)} (min ${f(s[k].min)})`).join('  ');

try {
    await d.boot(BASE);
    // the eval worker and the full module, warm
    await d.eval(`__lit.mod('evalclient').then((m) => m.evalClient.liveDraws('let a = 1\\n', '#1b1b1b', false, true, null)).then(() => 1)`, true, 240000);
    const hasSink = await d.eval(`__lit.mod('gamehost').then((m) => m.gameHost()).then((h) => typeof h.bulkOpen === 'function')`, true, 240000);
    console.log(`bulk sink in this wasm: ${hasSink ? 'yes' : 'no (the bulk rows fall back to text)'}`);
    // an empty page: nothing of the app's own to bake, draw or evaluate
    await d.eval(`__lit.agentOp('goto', { page: 'zz-binfeed-bench', create: true })`, true);
    await d.waitFor(`__lit.doc?.name() === 'zz-binfeed-bench'`, { timeout: 30000, label: 'the bench page' });
    await d.eval(`(() => { const doc = __lit.doc; for (const c of doc.cards()) doc.deleteCard(c.id); doc.dirty(); __lit.syncCards(); return 1; })()`);
    await sleep(3000);

    for (const n of SIDES) {
        console.log(`\n== ${n} x ${n} (${n * n} pixels, ${n * n * 4} bytes of RGBA) ==`);
        if (ONLY.includes('page')) {
            for (const kind of KINDS) {
                for (const mode of MODES) {
                    const r = await d.eval(`(${PAGE})(${JSON.stringify(pageSrc(kind, n))}, ${JSON.stringify(pageSrc('compute', n))}, '${mode}', ${RUNS}, ${kind !== 'hold'})`, true, 600000);
                    const label = `${kind} ${mode === 'bulk' && kind !== 'hold' && !r.viaBuffer ? 'bulk→text' : mode}`;
                    console.log(line(`page ${label.padEnd(16)}`, r, ['compute', 'run', 'parse', 'decode', 'draw']) + `  json ${r.json} B  long ${r.long}`);
                    console.log(`BENCH page ${n} ${label} transport ${f(r.transport.med)} ms (min ${f(r.transport.min)})  total ${f(r.total.med)} ms  json ${r.json} B`);
                }
            }
        }
        if (ONLY.includes('game')) {
            for (const mode of ['idle', 'text', 'bulk']) {
                const r = await d.eval(`(${GAME})(${JSON.stringify(gameSrc(mode === 'idle' ? 'idle' : 'raster', n))}, '${mode}', ${RUNS})`, true, 600000);
                const label = mode === 'bulk' && !r.viaBuffer ? 'bulk→text' : mode;
                console.log(line(`game ${label.padEnd(9)}`, r, ['frame', 'paint']) + `  long ${r.long}`);
                console.log(`BENCH game ${n} ${label} per frame ${f(r.total.med)} ms (min ${f(r.total.min)})${mode === 'text' ? `  json ${r.json} B` : ''}`);
            }
        }
        if (ONLY.includes('edit')) {
            await d.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(`zz-binfeed-bench-${n}`)}, create: true })`, true);
            await d.waitFor(`__lit.doc?.name() === ${JSON.stringify(`zz-binfeed-bench-${n}`)}`, { timeout: 30000, label: 'the edit page' });
            await sleep(500);
            await d.eval(`(() => { const doc = __lit.doc; for (const c of doc.cards()) doc.deleteCard(c.id); doc.addCard(48, 48, 640, 'code', ${JSON.stringify(pageSrc('raster', n, 64))}); doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
            const shown = await d.waitFor(`${BLUE} === 64`, { timeout: 120000, label: `${n}: the picture is on the page` }).then(() => true, () => false);
            if (!shown) {
                console.log(`edit ${n}: no picture canvas on this page; skipped`);
            } else {
                // the same edits on each wire: `bulkFeed.on` is the app's switch
                let blue = 64;
                for (const mode of MODES) {
                    await d.eval(`__lit.mod('bulk').then((m) => { m.bulkFeed.on = ${mode === 'bulk'}; return 1; })`, true);
                    const ms = [];
                    for (let i = 0; i < RUNS + 2; i++) {
                        const to = blue === 64 ? 200 : 64;
                        const t = await d.eval(`(${EDIT})(${blue}, ${to})`, true, 60000);
                        if (t < 0) { ok = false; console.log(`FAIL edit ${n} ${mode}: the picture did not follow the edit`); break; }
                        blue = to;
                        if (i >= 2) ms.push(t);
                        await sleep(400);
                    }
                    if (ms.length) {
                        ms.sort((a, b) => a - b);
                        const label = mode === 'bulk' && !hasSink ? 'bulk→text' : mode;
                        console.log(`BENCH edit ${n} ${label} edit to picture ${f(ms[Math.floor(ms.length / 2)])} ms (min ${f(ms[0])}, max ${f(ms[ms.length - 1])})`);
                    }
                }
                await d.eval(`__lit.mod('bulk').then((m) => { m.bulkFeed.on = true; return 1; })`, true);
            }
        }
    }
} catch (e) {
    ok = false;
    console.log(`FAIL ${e?.stack ?? e}`);
} finally {
    await d.close();
    await closeVite?.();
}
process.exit(ok ? 0 : 1);
