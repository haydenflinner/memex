/** The edit loop of `fields/sdf-bird`: what an edit shows, and in which order.
 *
 *  (1) An edit starts its live pass at once: the worker gets the `live`
 *  op first, and the checks follow after the pause. (2) While the rays
 *  run, the picture shows coarse, then finer, then whole: each preview
 *  picture holds only pixels of the finished picture, and the last one
 *  is the picture the report carries. (3) The picture never goes blank
 *  on the way. (4) The report says which prim each `jit::raster` call
 *  filled. (5) A probe sweep leaves the page's compiled module and its
 *  picture in place. (6) A compile error shows after a pause in typing,
 *  and never for a text that was edited again before the pause.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/editloop_try.js
 *
 *  `e2e/editloop_bench.js` measures the same loop.
 */
// r[verify app.live.pipeline]
// r[verify app.live.pipeline.error]
// r[verify page.jit.progressive]
// r[verify page.jit.progressive.slot]
// r[verify page.jit.progressive.steady]
// r[verify page.jit.cache.background]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e, ms = 30000) => d.eval(e, true, ms);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

/** In-page: record the worker's ops, the preview pictures of each live
 *  op, the live reports, and each frame of the `front` canvas. */
const INSTALL = `(() => {
    if (window.__ed) return;
    const ed = (window.__ed = { ops: [], frames: [], errors: [] });
    const rpc = __lit.evalClient.rpc;
    const send = rpc.send.bind(rpc);
    rpc.send = (op, args, ms, onEvent, ...rest) => {
        const row = { op, queued: performance.now(), done: -1, previews: [], report: null };
        ed.ops.push(row);
        const heard = op !== 'live' ? onEvent : (p) => { row.previews.push({ ...p, at: performance.now() }); onEvent && onEvent(p); };
        const p = send(op, args, ms, heard, ...rest);
        p.then((v) => { row.done = performance.now(); if (op === 'live') row.report = v; }, () => { row.done = performance.now(); });
        return p;
    };
    const frame = () => {
        const c = document.querySelector('.vizbody[aria-label="front, a picture"] canvas');
        if (c && c.width) {
            const px = new Uint32Array(c.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, c.width, c.height).data.buffer);
            let h = 0, ink = 0;
            for (let i = 0; i < px.length; i++) { h = (Math.imul(h, 31) + px[i]) | 0; if (px[i] >>> 24 > 8) ink++; }
            const last = ed.frames[ed.frames.length - 1];
            if (!last || last.h !== h) ed.frames.push({ t: performance.now(), h, ink });
        }
        // a compile error the app shows, with the time it was first seen
        const err = __lit.compileError ? String(__lit.compileError).split('\\n')[0] : null;
        const was = ed.errors[ed.errors.length - 1];
        if ((was ? was.err : null) !== err) ed.errors.push({ t: performance.now(), err });
        requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    ed.edit = (from, to) => {
        const card = __lit.cards.find((c) => c.kind === 'code' && c.text.includes(from));
        if (!card) return -1;
        const t0 = performance.now();
        __lit.doc.spliceCard(card.id, card.text.indexOf(from), from.length, to);
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return t0;
    };
    ed.idle = () => ed.ops.every((o) => o.done > 0);
})()`;

/** Wait until an op queued since `t0` has answered and the worker has
 *  been idle for `quiet` ms. */
async function settle(t0, quiet = 600, timeout = 40000) {
    const t = Date.now();
    while (Date.now() - t < timeout) {
        if (await ev(`(() => { const e = window.__ed; const mine = e.ops.filter((o) => o.queued >= ${t0}); return mine.some((o) => o.done > 0) && e.idle() && performance.now() - Math.max(...e.ops.map((o) => o.done)) > ${quiet}; })()`)) return;
        await sleep(100);
    }
}
const edit = async (from, to) => {
    const t0 = await ev(`window.__ed.edit(${JSON.stringify(from)}, ${JSON.stringify(to)})`);
    if (t0 < 0) throw new Error(`the page has no ${from}`);
    return t0;
};
const SHAPE = (n) => `blend(back, belly, 0.1), 2, ${n})`;

/** In-page: the facts of the one live op queued since `t0`. Bytes are
 *  compared here, in the page, so the pictures do not cross to node. */
const FACTS = (t0) => `(() => {
    const ed = window.__ed;
    const ops = ed.ops.filter((o) => o.queued >= ${t0} - 1);
    const live = ops.find((o) => o.op === 'live');
    // the op answers JSON text, or through the bulk feed { json, bufs }
    const raw = live ? live.report : null;
    const rep = raw ? JSON.parse(typeof raw === 'string' ? raw : raw.json) : null;
    const bufs = raw && typeof raw !== 'string' ? raw.bufs : [];
    // a raster spec's RGBA bytes: a buffer the JSON names, or base64 in it
    const bytesOf = (spec) => (spec.bin != null ? bufs[spec.bin] : spec.data ? Uint8Array.from(atob(spec.data), (c) => c.charCodeAt(0)) : null);
    const out = {
        order: ops.map((o) => o.op),
        liveQueued: live ? live.queued - ${t0} : null,
        checksQueued: (ops.find((o) => o.op === 'checks') || {}).queued - ${t0},
        liveDone: live ? live.done - ${t0} : null,
        slots: rep ? rep.rasterSlots ?? null : null,
        compileError: rep ? rep.compileError ?? null : null,
        previews: [],
        frames: ed.frames.filter((f) => f.t >= ${t0}).map((f) => ({ t: f.t - ${t0}, ink: f.ink })),
    };
    if (!live || !rep || !rep.envDraw) return JSON.stringify(out);
    for (const p of live.previews) {
        const slot = (rep.rasterSlots || {})[p.owner]?.[p.n];
        const spec = slot == null || slot < 0 ? null : rep.envDraw[p.owner]?.[slot];
        const row = { owner: p.owner, n: p.n, step: p.step, at: p.at - ${t0}, slot: slot ?? null, sameGrid: !!spec && spec.px_w === p.cols && spec.px_h === p.rows, wrong: -1, whole: null };
        const b = spec && row.sameGrid ? bytesOf(spec) : null;
        if (b) {
            // every cell a pass has read holds the finished picture's pixel
            const a = p.rgba;
            let wrong = a.length === b.length ? 0 : 1;
            for (let j = 0; j < p.rows && !wrong; j += p.step) {
                const row0 = (p.rows - 1 - j) * p.cols;
                for (let i = 0; i < p.cols; i += p.step) {
                    const at = (row0 + i) * 4;
                    if (a[at] !== b[at] || a[at + 1] !== b[at + 1] || a[at + 2] !== b[at + 2] || a[at + 3] !== b[at + 3]) wrong++;
                }
            }
            row.wrong = wrong;
            let same = a.length === b.length;
            for (let k = 0; same && k < a.length; k++) same = a[k] === b[k];
            row.whole = same;
        }
        out.previews.push(row);
    }
    return JSON.stringify(out);
})()`;

try {
    await d.boot(BASE);
    await d.openPage('fields/sdf-bird', { listed: true, timeout: 60000 });
    await d.waitFor(`(() => { const c = document.querySelector('.vizbody[aria-label="front, a picture"] canvas'); if (!c || !c.width) return false; const px = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; for (let i = 3; i < px.length; i += 4) if (px[i] > 8) return true; return false; })()`, { timeout: 240000, label: 'front painted' });
    await ev(INSTALL);
    // the page's first passes, and the probe sweep that follows them
    await sleep(2500);
    await ev(`(async () => { for (let k = 0; k < 600 && !window.__ed.idle(); k++) await new Promise((r) => setTimeout(r, 100)); })()`, 70000);

    // (1) to (4): one edit to the shape, alone
    let t0 = await edit(SHAPE('28.0'), SHAPE('33.0'));
    await settle(t0);
    let f = JSON.parse(await ev(FACTS(t0)));
    check('the live pass is the first op the worker gets', f.order[0] === 'live', JSON.stringify(f.order));
    check('the checks follow after the pause, behind the live pass', f.order.indexOf('checks') > 0 && f.checksQueued - f.liveQueued >= 40, JSON.stringify({ live: f.liveQueued, checks: f.checksQueued }));
    check('the report maps each raster call to its prim', JSON.stringify(f.slots) === JSON.stringify({ front: [0], turn: [0, 1, 2, 3] }), JSON.stringify(f.slots));
    const front = f.previews.filter((p) => p.owner === 'front');
    const turn = f.previews.filter((p) => p.owner === 'turn');
    check('the large picture shows coarse first: its first pass reads every 8th cell', front.length >= 2 && front[0].step === 8, JSON.stringify(front.map((p) => p.step)));
    check('each of the four small pictures shows on its way', [0, 1, 2, 3].every((n) => turn.some((p) => p.n === n)), JSON.stringify(turn.map((p) => [p.n, p.step])));
    check('a preview picture lands on a bitmap of its own grid', f.previews.every((p) => p.slot != null && p.slot >= 0 && p.sameGrid), JSON.stringify(f.previews.filter((p) => !p.sameGrid)));
    check('every cell a pass has read holds the finished pixel', f.previews.length > 0 && f.previews.every((p) => p.wrong === 0), JSON.stringify(f.previews.map((p) => [p.owner, p.n, p.step, p.wrong])));
    check('the last preview of each picture is the picture the report carries', [['front', 0], ['turn', 0], ['turn', 1], ['turn', 2], ['turn', 3]].every(([o, n]) => { const ps = f.previews.filter((p) => p.owner === o && p.n === n); const last = ps[ps.length - 1]; return !!last && last.step === 1 && last.whole === true; }), JSON.stringify(f.previews.map((p) => [p.owner, p.n, p.step, p.whole])));
    check('the first preview arrives before the report', front[0].at < f.liveDone, JSON.stringify({ first: front[0]?.at, report: f.liveDone }));
    check('the canvas shows a picture before the report is in', f.frames.length >= 2 && f.frames[0].t < f.liveDone, JSON.stringify({ frames: f.frames.map((x) => Math.round(x.t)), report: Math.round(f.liveDone) }));
    check('the picture never goes blank on the way', f.frames.every((x) => x.ink > 0), JSON.stringify(f.frames));
    console.log(`  (first picture ${f.frames[0]?.t.toFixed(0)} ms after the edit, last ${f.frames[f.frames.length - 1]?.t.toFixed(0)} ms; live asked at ${f.liveQueued.toFixed(0)} ms, report at ${f.liveDone.toFixed(0)} ms)`);

    // the same text again shows the same picture: a pass on kept pixels
    const shown = await ev(`window.__ed.frames[window.__ed.frames.length - 1].h`);
    t0 = await edit(SHAPE('33.0'), SHAPE('28.0'));
    await settle(t0);
    t0 = await edit(SHAPE('28.0'), SHAPE('33.0'));
    await settle(t0);
    check('the same text shows the same picture again', (await ev(`window.__ed.frames[window.__ed.frames.length - 1].h`)) === shown);
    t0 = await edit(SHAPE('33.0'), SHAPE('28.0'));
    await settle(t0);

    // (5) a probe sweep leaves the page's module and picture in place
    await sleep(1500);
    await ev(`(async () => { for (let k = 0; k < 600 && !window.__ed.idle(); k++) await new Promise((r) => setTimeout(r, 100)); })()`, 70000);
    const probes = await ev(`window.__ed.ops.filter((o) => o.op === 'probe').length`);
    const tail = `\nlet pic__ = fast_picture(model, view(18.0, 10.0), 192)\nlet cost__ = jit::cost()\ncheck cost__[0] < -1.0\ncheck cost__[5] < -1.0\n`;
    const rep = await ev(`__lit.evalClient.rpc.call('checks', [__lit.liveInfo.src + ${JSON.stringify(tail)}], 120000)`, 130000).then(JSON.parse);
    const cost = (rep.results ?? []).filter((r) => r.name.startsWith('cost__[')).map((r) => Number(/assertion failed: ([-0-9.e]+) </.exec(r.message)?.[1]));
    check('a probe sweep ran (more texts than the store keeps)', probes > 8, String(probes));
    check('after the sweep the page still holds its module and its picture', !rep.compileError && cost.length === 2 && cost[0] === 0 && cost[1] === 0, JSON.stringify({ err: rep.compileError, cost }));

    // (6) a compile error waits for the pause
    await ev(`window.__ed.errors.length = 0`);
    // a broken text, mended 60 ms later: the error never shows
    t0 = await edit(SHAPE('28.0'), 'blend(back, belly, 0.1), 2, 28.0 +)');
    await sleep(60);
    const t1 = await edit('blend(back, belly, 0.1), 2, 28.0 +)', SHAPE('29.0'));
    await settle(t1);
    let errs = JSON.parse(await ev(`JSON.stringify(window.__ed.errors)`));
    check('an error mended within the pause never shows', errs.every((e) => e.err == null), JSON.stringify(errs));
    f = JSON.parse(await ev(FACTS(t1)));
    check('the mended text draws', f.compileError == null && f.frames.length >= 1, JSON.stringify({ err: f.compileError, frames: f.frames.length }));
    // a broken text left alone: the error shows, and not before the pause
    await sleep(800);
    await ev(`window.__ed.errors.length = 0`);
    t0 = await edit(SHAPE('29.0'), 'blend(back, belly, 0.1), 2, 29.0 +)');
    await d.waitFor(`window.__ed.errors.some((e) => e.err)`, { timeout: 20000, label: 'the compile error shows' });
    errs = JSON.parse(await ev(`JSON.stringify(window.__ed.errors)`));
    const first = errs.find((e) => e.err);
    check('a broken text left alone shows its error, after the pause', !!first && first.t - t0 >= 120, JSON.stringify({ at: first && first.t - t0, err: first?.err }));
    t0 = await edit('blend(back, belly, 0.1), 2, 29.0 +)', SHAPE('28.0'));
    await settle(t0);
    check('the error clears when the text compiles again', (await ev(`__lit.compileError == null`)) === true);
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'editloop: all ok' : 'editloop: FAILED');
process.exit(ok ? 0 : 1);
