/** The edit loop of `fields/sdf-bird`, measured in the browser.
 *
 *  For each edit it reports two times from the splice: the first frame
 *  in which a canvas shows other pixels (first pixels), and the last
 *  frame in which a canvas changes (final pixels). It also lists each op
 *  the eval worker ran: when the app queued it, when the worker started
 *  it, and when it answered.
 *
 *  Four loops: shape edits with the worker idle, view edits with the
 *  worker idle, shape edits 0.9 s apart, and a burst of four edits 80 ms
 *  apart (typing a number).
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/editloop_bench.js [--out file.json]
 *
 *  It checks nothing but that every edit repaints. Use a release package
 *  (`npm run wasm:fast`) for numbers to publish.
 */
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const OUT = process.argv.includes('--out') ? process.argv[process.argv.indexOf('--out') + 1] : null;
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e, ms = 30000) => d.eval(e, true, ms);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const f0 = (x) => (x == null || Number.isNaN(x) ? '   —' : x.toFixed(0).padStart(4));
let ok = true;

/** In-page: the recorder. `ops` are the eval worker's ops, `changes`
 *  the frames in which a watched canvas showed other pixels. */
const INSTALL = `(() => {
    if (window.__el) return;
    const el = (window.__el = { ops: [], changes: [], watching: ['front', 'turn'], last: {}, wasBlank: {}, t0: 0 });
    const rpc = __lit.evalClient.rpc;
    const send = rpc.send.bind(rpc);
    let heard = null;
    rpc.send = (op, args, ...rest) => {
        const id = rpc.nextId;
        const row = { id, op, queued: performance.now(), started: -1, done: -1, out: 0 };
        el.ops.push(row);
        const p = send(op, args, ...rest);
        if (rpc.worker && rpc.worker !== heard) {
            heard = rpc.worker;
            heard.addEventListener('message', (e) => {
                if (!e.data || !e.data.started) return;
                const r = el.ops.find((o) => o.id === e.data.id);
                if (r && r.started < 0) r.started = performance.now();
            });
        }
        const end = (v) => {
            row.done = performance.now();
            // JSON text, or through the bulk feed { json, bufs }
            row.out = typeof v === 'string' ? v.length : v && typeof v.json === 'string' ? v.json.length + v.bufs.reduce((n, b) => n + b.byteLength, 0) : 0;
            // the live pass by phase, asked before a probe (also a live pass) can run
            if (op === 'live') send('livecost', [], 5000).then((c) => { row.cost = JSON.parse(c); }, () => {});
        };
        p.then(end, () => end(''));
        return p;
    };
    // a canvas as [hash, ink]: ink counts the pixels that are not clear
    const sum = (name) => {
        const c = document.querySelector('.vizbody[aria-label="' + name + ', a picture"] canvas');
        if (!c || !c.width) return null;
        const px = new Uint32Array(c.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, c.width, c.height).data.buffer);
        let h = 0, ink = 0;
        for (let i = 0; i < px.length; i++) {
            h = (Math.imul(h, 31) + px[i]) | 0;
            if (px[i] >>> 24 > 8) ink++;
        }
        return [h, ink];
    };
    // A frame counts when a canvas shows a picture other than the last
    // picture it showed. A clear canvas is not a picture: the app clears
    // a canvas for a frame when it lays the pins out again, and such a
    // frame is counted apart, as blank.
    const frame = () => {
        const t = performance.now();
        for (const name of el.watching) {
            const s = sum(name);
            if (s === null) continue;
            if (s[1] === 0) {
                if (!el.wasBlank[name]) el.changes.push({ name, t, blank: true });
                el.wasBlank[name] = true;
                continue;
            }
            el.wasBlank[name] = false;
            if (s[0] !== el.last[name]) {
                if (el.last[name] !== undefined) el.changes.push({ name, t });
                el.last[name] = s[0];
            }
        }
        requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    el.pending = () => el.ops.filter((o) => o.done < 0).length;
    el.reset = () => { el.ops = el.ops.filter((o) => o.done < 0); el.changes = []; };
    el.edit = (from, to) => {
        const card = __lit.cards.find((c) => c.kind === 'code' && c.text.includes(from));
        if (!card) return -1;
        const t0 = performance.now();
        __lit.doc.spliceCard(card.id, card.text.indexOf(from), from.length, to);
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return t0;
    };
})()`;

/** Wait until the edit at `t0` has had its work: at least one worker op
 *  queued since `t0` has answered, none is in flight, and no canvas has
 *  changed for `quiet` ms. */
async function settle(t0, quiet = 700, timeout = 30000) {
    const t = Date.now();
    while (Date.now() - t < timeout) {
        const idle = await ev(`(() => { const e = window.__el; const ops = e.ops.filter((o) => o.queued >= ${t0} - 1); const last = e.changes.length ? e.changes[e.changes.length - 1].t : 0; const lastOp = Math.max(0, ...e.ops.map((o) => o.done)); return ops.some((o) => o.done > 0) && e.pending() === 0 && performance.now() - Math.max(last, lastOp) > ${quiet}; })()`);
        if (idle) return;
        await sleep(100);
    }
}

/** What happened since `t0`: canvas changes and worker ops, in ms from `t0`. */
async function collect(t0) {
    const raw = await ev(`JSON.stringify({ ops: window.__el.ops, changes: window.__el.changes })`).then(JSON.parse);
    const since = raw.changes.filter((c) => c.t >= t0).map((c) => ({ name: c.name, t: c.t - t0, blank: !!c.blank }));
    const changes = since.filter((c) => !c.blank);
    const blanks = since.filter((c) => c.blank).length;
    const ops = raw.ops.filter((o) => o.queued >= t0 - 1).map((o) => ({ op: o.op, queued: o.queued - t0, started: o.started < 0 ? null : o.started - t0, done: o.done < 0 ? null : o.done - t0, kb: o.out / 1000, cost: o.cost ?? null }));
    const of = (name) => changes.filter((c) => c.name === name).map((c) => c.t);
    const front = of('front'), turn = of('turn');
    return {
        first: changes.length ? Math.min(...changes.map((c) => c.t)) : null,
        frontFirst: front[0] ?? null,
        frontFinal: front[front.length - 1] ?? null,
        turnFirst: turn[0] ?? null,
        turnFinal: turn[turn.length - 1] ?? null,
        final: changes.length ? Math.max(...changes.map((c) => c.t)) : null,
        frames: changes.length,
        blanks,
        ops,
    };
}

function row(label, r) {
    console.log(`  ${label.padEnd(10)} first ${f0(r.first)}  front ${f0(r.frontFirst)}..${f0(r.frontFinal)}  turn ${f0(r.turnFirst)}..${f0(r.turnFinal)}  final ${f0(r.final)} ms  (${r.frames} pictures${r.blanks ? `, ${r.blanks} blank frames` : ''})`);
}
function opsTable(r) {
    for (const o of r.ops) {
        const c = o.cost;
        const phases = c ? `  (compile ${c.compile.toFixed(0)}, run ${c.run.toFixed(0)}, pictures ${c.pictures.toFixed(0)}, scenes ${c.scenes.toFixed(0)}, encode ${c.encode.toFixed(0)})` : '';
        console.log(`      ${o.op.padEnd(9)} queued ${f0(o.queued)}  started ${f0(o.started)}  done ${f0(o.done)}  ran ${f0(o.done != null && o.started != null ? o.done - o.started : null)} ms  ${o.kb.toFixed(0)} KB${phases}`);
    }
}
function summary(label, rs) {
    const pick = (k) => rs.map((r) => r[k]).filter((x) => x != null);
    const m = (k) => (pick(k).length ? median(pick(k)) : NaN);
    console.log(`  ${label}: median first pixels ${f0(m('first'))} ms, final pixels ${f0(m('final'))} ms (front final ${f0(m('frontFinal'))}, turn final ${f0(m('turnFinal'))})`);
    return { label, first: m('first'), final: m('final'), frontFinal: m('frontFinal'), turnFinal: m('turnFinal'), runs: rs.map((r) => ({ first: r.first, final: r.final, frontFirst: r.frontFirst, frontFinal: r.frontFinal, turnFirst: r.turnFirst, turnFinal: r.turnFinal, frames: r.frames })) };
}

const results = {};
try {
    await d.boot(BASE);
    await d.openPage('fields/sdf-bird', { listed: true, timeout: 60000 });
    await d.waitFor(`(() => { const c = document.querySelector('.vizbody[aria-label="front, a picture"] canvas'); if (!c || !c.width) return false; const px = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; for (let i = 3; i < px.length; i += 4) if (px[i] > 8) return true; return false; })()`, { timeout: 240000, label: 'front painted' });
    await ev(INSTALL);
    await sleep(3000);
    // one edit and back, unmeasured: the first edit after a load pays
    // for code the page has not run yet
    await settle(await ev(`window.__el.edit('blend(back, belly, 0.1), 2, 28.0)', 'blend(back, belly, 0.1), 2, 29.0)')`), 1500);
    await settle(await ev(`window.__el.edit('blend(back, belly, 0.1), 2, 29.0)', 'blend(back, belly, 0.1), 2, 28.0)')`), 1500);

    const one = async (from, to, wait) => {
        await ev(`window.__el.reset()`);
        const t0 = await ev(`window.__el.edit(${JSON.stringify(from)}, ${JSON.stringify(to)})`);
        if (t0 < 0) throw new Error(`no ${from} on the page`);
        if (wait) await sleep(wait);
        else await settle(t0);
        return collect(t0);
    };
    const SHAPE = (n) => `blend(back, belly, 0.1), 2, ${n})`;
    const VIEW = (n) => `shot(model, view(${n}, 10.0)`;

    // 1. shape edits, each with the worker idle
    console.log('shape edit, worker idle (ms from the splice):');
    let rs = [], cur = '28.0';
    for (const next of ['31.0', '34.0', '37.0', '33.0', '26.0', '28.0']) {
        const r = await one(SHAPE(cur), SHAPE(next));
        row(`${cur}→${next}`, r);
        if (rs.length === 0) opsTable(r);
        rs.push(r);
        cur = next;
        await sleep(400);
    }
    results.shapeIdle = summary('shape edit, idle', rs);
    results.shapeIdleOps = rs[0].ops;
    if (rs.some((r) => r.first == null)) ok = false;

    // 2. view edits, each with the worker idle
    console.log('view edit, worker idle:');
    rs = []; cur = '18.0';
    for (const next of ['40.0', '75.0', '120.0', '200.0', '300.0', '18.0']) {
        const r = await one(VIEW(cur), VIEW(next));
        row(`${cur}→${next}`, r);
        if (rs.length === 0) opsTable(r);
        rs.push(r);
        cur = next;
        await sleep(400);
    }
    results.viewIdle = summary('view edit, idle', rs);
    results.viewIdleOps = rs[0].ops;
    if (rs.some((r) => r.first == null)) ok = false;

    // 3. shape edits 0.9 s apart: the next edit meets the work of the last
    console.log('shape edit, 0.9 s after the edit before:');
    rs = []; cur = '28.0';
    for (const next of ['31.5', '34.5', '37.5', '33.5', '26.5', '28.0']) {
        await ev(`window.__el.reset()`);
        const t0 = await ev(`window.__el.edit(${JSON.stringify(SHAPE(cur))}, ${JSON.stringify(SHAPE(next))})`);
        await sleep(900);
        const r = await collect(t0);
        row(`${cur}→${next}`, r);
        rs.push(r);
        cur = next;
    }
    await sleep(3000);
    results.shapeChained = summary('shape edit, 0.9 s apart', rs);

    // 4. a burst: four edits 80 ms apart, as a typed number arrives
    console.log('a burst of four shape edits 80 ms apart (ms from the LAST edit; "burst" is from the first):');
    rs = [];
    const bursts = [];
    for (const seq of [['28.0', '38.0', '31.0', '31.5', '31.25'], ['31.25', '21.25', '24.25', '24.75', '24.5'], ['24.5', '34.5', '36.5', '36.0', '28.0']]) {
        await ev(`window.__el.reset()`);
        let first = 0, last = 0;
        for (let k = 1; k < seq.length; k++) {
            last = await ev(`window.__el.edit(${JSON.stringify(SHAPE(seq[k - 1]))}, ${JSON.stringify(SHAPE(seq[k]))})`);
            if (k === 1) first = last;
            if (k < seq.length - 1) await sleep(80);
        }
        if (last < 0) throw new Error('a burst edit found no text to replace');
        await settle(last);
        const fromFirst = await collect(first);
        const r = await collect(last);
        // the picture of the last text: the final change; and the first
        // change after the first keystroke, whatever text it shows
        r.first = r.frontFinal == null ? null : r.first;
        row(seq[seq.length - 1], r);
        console.log(`             burst: first picture ${f0(fromFirst.first)} ms after the first edit, ${fromFirst.frames} pictures, ${fromFirst.ops.length} worker ops`);
        if (rs.length === 0) opsTable(fromFirst);
        rs.push(r);
        bursts.push({ firstChange: fromFirst.first, frames: fromFirst.frames, ops: fromFirst.ops.length });
        await sleep(400);
    }
    results.burst = summary('burst, from the last edit', rs);
    results.burstFromFirst = bursts;
} catch (e) {
    console.log(`  FAIL run — ${e?.stack ?? e}`);
    ok = false;
} finally {
    await d.close();
    await closeVite?.();
}
if (OUT) writeFileSync(OUT, JSON.stringify(results, null, 1));
console.log(ok ? 'editloop bench: done' : 'editloop bench: FAILED');
process.exit(ok ? 0 : 1);
