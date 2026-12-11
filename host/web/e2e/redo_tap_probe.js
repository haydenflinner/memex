// redo_probe.js — why does the redo stack empty between an undo and a
// redo tap (smoke.js FAIL 'three-finger tap redoes the stroke')?
// Wraps every method on the wasm Doc prototype (covers docs opened
// later) and polls undoLen/redoLen/engine/navlog; then stroke → undo →
// watch the redo stack for 12s.
//   LIT_BASE=http://localhost:5173/ LIT_WASM_REBUILD=0 node e2e/redo_probe.js [--reduced]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE } = await serve({});
const reduced = process.argv.includes('--reduced');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const driver = await Driver.launch({ headless: true, args: ['--window-size=1400,1000'] });
try {
    if (reduced) {
        await driver.navigate(`${BASE}favicon.ico`).catch(() => {});
        await driver.eval(`localStorage.setItem('literate:gpu-reduced','1')`).catch(() => {});
    }
    await driver.navigate(`${BASE}?home`);
    await driver.waitForApp({ timeout: 120000 });
    // Proto-level wrap: covers the doc openPage swaps in, and every
    // mutating call gets logged with a timestamp next to the state poll.
    await driver.eval(`(() => {
        window.__ops = [];
        const push = (o) => { o.t = Date.now() % 1000000; window.__ops.push(o); };
        const wd = window.__lit.doc.page;
        const proto = Object.getPrototypeOf(wd);
        for (const name of Object.getOwnPropertyNames(proto)) {
            if (name === 'constructor' || name.startsWith('__')) continue;
            try {
                const f = proto[name];
                if (typeof f !== 'function') continue;
                proto[name] = function (...a) {
                    push({ op: name, a: JSON.stringify(a).slice(0, 60) });
                    return f.apply(this, a);
                };
            } catch (e) {}
        }
        setInterval(() => {
            const l = window.__lit;
            if (!l?.doc) return;
            try {
                push({
                    eng: !!l.engine, def: l.gpuDefer, red: l.gpuReduced,
                    ul: l.doc.undoLen(), rl: l.doc.redoLen(),
                    nv: (window.__navlog || []).length,
                    pn: (l.pinch ? (l.pinch.armed ? 'A' : '') + (l.pinch.moved ? 'M' : '') : ''),
                    st: (l.status || '').slice(0, 40),
                });
            } catch (e) {}
        }, 100);
    })()`);
    await driver.waitForBundle();
    const page = 'zz-redoprobe' + (reduced ? '-r' : '');
    await driver.openPage(page);
    // Smoke's fixture: a code card with a live expression — refreshLive
    // after an undo then has something to eval and write back.
    await driver.eval(`(() => {
        const c = __lit.cards.find((c) => c.kind === 'code');
        const id = c ? c.id : __lit.doc.addCard(560, 72, 420, 'code', '');
        if (!__lit.doc.cards().find((x) => x.id === id).text.trim()) __lit.doc.spliceCard(id, 0, 0, 'let smoke = 1\\n');
        __lit.doc.setCardRect(id, 560, 72, 420, c?.h ?? 0);
        __lit.doc.dirty(); __lit.syncCards();
    })()`);
    // Let the second mount + net sync + refit + live eval settle.
    await sleep(15000);
    const rect = await driver.eval(
        `(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return [r.left, r.top]; })()`,
    );
    const [cx, cy] = rect;
    await driver.eval(`window.__lit.tool = 'draw'`);
    const s0 = await driver.eval(`__lit.doc.strokes().length`);
    await driver.stroke([[cx + 80, cy + 80], [cx + 100, cy + 95], [cx + 120, cy + 115]]);
    await driver.settle(`window.__lit.doc.strokes().length`, s0 + 1);
    await driver.eval(`window.__ops.push({ mark: 'STROKE-DONE', t: Date.now() % 1000000 })`);
    await driver.eval(`window.__ops.push({ mark: 'TAP-2-FIRED', t: Date.now() % 1000000 })`);
    await driver.fingerTap(cx + 400, cy + 400, 2);
    await sleep(12000);
    const rlFinal = await driver.eval(`__lit.doc.redoLen()`);
    const ulFinal = await driver.eval(`__lit.doc.undoLen()`);
    console.log(`after 2-finger tap + 12s: undoLen=${ulFinal} redoLen=${rlFinal}`);
    // The smoke sequence continues: a real 3-finger tap should redo.
    await driver.eval(`window.__ops.push({ mark: 'TAP-3-FIRED', t: Date.now() % 1000000 })`);
    await driver.fingerTap(cx + 400, cy + 400, 3);
    await sleep(4000);
    const rl3 = await driver.eval(`__lit.doc.redoLen()`);
    const ul3 = await driver.eval(`__lit.doc.undoLen()`);
    const st3 = await driver.eval(`__lit.doc.strokes().length`);
    const status3 = await driver.eval(`__lit.status`);
    console.log(`after 3-finger tap + 4s: undoLen=${ul3} redoLen=${rl3} strokes=${st3} status=${JSON.stringify(status3)}`);
    const ops = await driver.eval(`window.__ops`);
    const navlog = await driver.eval(`window.__navlog || []`);
    console.log('--- navlog ---');
    for (const n of navlog) console.log(JSON.stringify(n));
    console.log('--- ops (state rows only on change) ---');
    let last = '';
    for (const o of ops) {
        if (o.eng !== undefined) {
            const s = `eng:${o.eng} def:${o.def} red:${o.red} ul:${o.ul} rl:${o.rl} nv:${o.nv} pn:${o.pn} st:${o.st}`;
            if (s !== last) { console.log(`  t=${o.t} ${s}`); last = s; }
        } else {
            console.log(`  t=${o.t} ${o.mark ?? 'OP ' + o.op} ${o.a ?? ''}`);
        }
    }
    await driver.close();
    process.exit(0);
} catch (e) {
    console.log('PROBE FAILED:', e?.message ?? e);
    try { console.log('ops tail:', JSON.stringify((await driver.eval('window.__ops')).slice(-40), null, 1)); } catch {}
    await driver.close();
    process.exit(1);
}
