// The egraphs book. Patterson's "proofs by diagrams" as a literate
// edition. The kit and guide are seeded, both compile, the kit's
// checks pass, every prose card typesets, and the five figures behave
// as a paged document's livelits: they mount inline under their lets,
// the rail steps the walkthrough, the proving game takes chip moves
// and the declarative drag-to-merge, and the monoid figure's chevrons
// change the presentation and rerun the closure.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
const d = await Driver.launch();
lap('launched');
const ev = (e) => d.eval(e, true);
const poke = (scene, on) => `.cardpin[data-scene="${scene}"] .vizpoke[title="${on}"]`;
const letText = (name) => ev(`(__lit.cards.find((c) => c.text.includes('let ${name} =')) ?? { text: '' }).text.match(/let ${name} = [^\\n]*/)?.[0] ?? ''`);
const waitLet = (name, from, label) => d.waitFor(`((__lit.cards.find((c) => c.text.includes('let ${name} =')) ?? { text: '' }).text.match(/let ${name} = [^\\n]*/)?.[0] ?? '') !== ${JSON.stringify(from)}`, { timeout: 120000, label });
const clickHot = (scene, on) => ev(`(() => {
    const h = document.querySelector(${JSON.stringify(poke(scene, on))});
    if (!h) return 'no region';
    const r = h.getBoundingClientRect();
    const p = { bubbles: true, cancelable: true, pointerId: 7, isPrimary: true, button: 0 };
    h.dispatchEvent(new PointerEvent('pointerdown', { ...p, buttons: 1, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }));
    h.dispatchEvent(new PointerEvent('pointerup', { ...p, buttons: 0, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }));
    return 'sent';
})()`);
/// A pointer-drag on a .vizpoke region, in fractions of its rect.
const gesture = (sel, path) => ev(`(async () => {
    const h = document.querySelector(${JSON.stringify(sel)});
    if (!h) return 'no region';
    const r = h.getBoundingClientRect();
    const pt = ([fx, fy]) => ({ clientX: r.x + r.width * fx, clientY: r.y + r.height * fy });
    const fire = (type, p) => h.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, ...p }));
    const path = ${JSON.stringify(path)};
    fire('pointerdown', pt(path[0]));
    for (const p of path.slice(1)) { await new Promise((res) => setTimeout(res, 40)); fire('pointermove', pt(p)); }
    await new Promise((res) => setTimeout(res, 60));
    fire('pointerup', pt(path[path.length - 1]));
    return 'sent';
})()`);
const settle = async (sel) => { await d.waitFor(`!!document.querySelector(${JSON.stringify(sel)})`, { timeout: 60000, label: `settled: ${sel}` }); await new Promise((r) => setTimeout(r, 700)); };
/// Eval calls drain. A trailing respond or cancel from the last gesture
/// must be out of the worker before the next press, or it can land mid-
/// drag (the chip fallback wrote the merge once, masking a dead drop).
const quiesce = () => d.waitFor(`(__lit.evalClient.rpc?.pending?.size ?? 0) === 0`, { timeout: 120000, label: 'eval calls drained' });
try {
    await d.boot(BASE, { bundle: true });
    lap('booted');
    const names = await ev(`__lit.pages.map((p) => p.name)`);
    for (const n of ['egraphs', 'egraphs-kit', 'egraphs-guide']) check(`page ${n} is seeded`, names.includes(n), names.filter((x) => x.startsWith('egraphs')).join(','));

    for (const n of ['egraphs-kit', 'egraphs-guide']) {
        await ev(`window.__prevRep = __lit.report`);
        await d.openPage(n, { listed: true, timeout: 120000 });
        await d.waitFor(`__lit.report && __lit.report !== window.__prevRep && !__lit.reportStale`, { timeout: 120000, label: `${n} checks ran` });
        const rep = JSON.parse(await d.eval(`JSON.stringify(__lit.report ?? {})`));
        const bad = JSON.parse(await d.eval(`(async () => {
            const r = await Promise.all(__lit.cards.filter((c) => c.kind === 'prose' && !/#m\\b/.test(c.text)).map(async (c) => [c.text.slice(0, 40), (await __lit.doc.typesetMarkup(c.text, c.w, '#1b1b1b', 4)).error]));
            return JSON.stringify(r.filter((x) => x[1]));
        })()`, true));
        check(`${n}: every prose card typesets`, !bad.length, JSON.stringify(bad).slice(0, 300));
        check(`${n}: compiles`, !rep.compileError, rep.compileError);
        const failed = (rep.results ?? []).filter((r) => !r.ok);
        if (n === 'egraphs-kit') check(`${n}: ${rep.results?.length} checks pass`, rep.results?.length >= 10 && !failed.length, failed.map((f) => f.name).join(' | '));
        else check(`${n}: no failing checks`, !failed.length, failed.map((f) => f.name).join(' | '));
    }
    lap('chapters done');

    // the guide's figures: five `let`-bound pictures, inline in the flow
    await d.waitFor(`document.querySelectorAll('.cardpin').length >= 5`, { timeout: 60000, label: 'five figures inline' });
    const pins = await ev(`[...document.querySelectorAll('.cardpin')].map((e) => e.dataset.scene)`);
    check('figures are inline under their lets', ['sq0', 'motif', 'sqshow', 'sqprove', 'mono'].every((f) => pins.includes(f)), pins.join(','));
    const pokes = await ev(`[...document.querySelectorAll('.cardpin .vizpoke')].map((e) => e.title)`);
    check('poke regions mount', ['prev', 'next', 's0', 'm0', 'n0', 'a-', 'a+', 'b-', 'b+', 'run'].every((t) => pokes.includes(t)), pokes.join(','));
    lap('figures mounted');

    // ---- A: the walkthrough steps ----
    await settle(poke('sqshow', 'next'));
    const ss0 = await letText('sqshow');
    check('sqshow starts at frame 0', ss0.includes('i = 0'), ss0);
    await clickHot('sqshow', 'next');
    await waitLet('sqshow', ss0, 'sqshow stepped');
    check('rail steps the proof', (await letText('sqshow')).includes('i = 1'));

    // ---- B: the proving game ----
    const sp0 = await letText('sqprove');
    check('sqprove starts at frame 0', sp0.includes('i = 0'), sp0);
    // a wrong chip refuses with a reason, and does not advance
    await settle(poke('sqprove', 'm1'));
    await clickHot('sqprove', 'm1');
    await waitLet('sqprove', sp0, 'wrong move written');
    await quiesce();
    const sp1 = await letText('sqprove');
    check('a wrong move refuses with a reason', sp1.includes('i = 0') && /msg = "[^"]+"/.test(sp1), sp1);
    // the legal chip advances
    await settle(poke('sqprove', 'm0'));
    await clickHot('sqprove', 'm0');
    await waitLet('sqprove', sp1, 'right move advances');
    await quiesce();
    check('the legal move advances', (await letText('sqprove')).includes('i = 1'));
    // through the chips to the first merge frame (i = 3)
    for (const want of [2, 3]) {
        const from = await letText('sqprove');
        await settle(poke('sqprove', 'm0'));
        await clickHot('sqprove', 'm0');
        await waitLet('sqprove', from, `advance to ${want}`);
        await quiesce();
    }
    check('at the first merge frame', (await letText('sqprove')).includes('i = 3'));
    // drag the doubled node (y₂, poke n6) onto its partner y (poke n4):
    // the drop is the `Closest` leaf nearest the dragged region's centre,
    // so the pointer ends on n4's centre, the merged frame parks the
    // grabbed region's phantom exactly there.
    await settle(poke('sqprove', 'n6'));
    const before = await letText('sqprove');
    const drag = await ev(`(async () => {
        const g = document.querySelector(${JSON.stringify(poke('sqprove', 'n6'))});
        const t = document.querySelector(${JSON.stringify(poke('sqprove', 'n4'))});
        if (!g || !t) return 'no region';
        const gr = g.getBoundingClientRect(), tr = t.getBoundingClientRect();
        const gx = gr.x + gr.width / 2, gy = gr.y + gr.height / 2;
        const tx = tr.x + tr.width / 2, ty = tr.y + tr.height / 2;
        const p = { bubbles: true, cancelable: true, pointerId: 7, isPrimary: true, button: 0 };
        const fire = (type, x, y) => g.dispatchEvent(new PointerEvent(type, { ...p, buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y }));
        fire('pointerdown', gx, gy);
        for (let k = 1; k <= 6; k++) { await new Promise((res) => setTimeout(res, 40)); fire('pointermove', gx + (tx - gx) * k / 6, gy + (ty - gy) * k / 6); }
        await new Promise((res) => setTimeout(res, 60));
        fire('pointerup', tx, ty);
        return 'sent';
    })()`);
    check('merge drag sent', drag === 'sent', drag);
    await waitLet('sqprove', before, 'the drop merges');
    // r[verify program.livelit.drag.drop]
    check('drag-to-merge advances', (await letText('sqprove')).includes('i = 4'), await letText('sqprove'));

    // ---- C: the live monoid closure ----
    const mo0 = await letText('mono');
    check('mono starts at 3,5 frame 0', mo0.includes('a = 3') && mo0.includes('b = 5') && mo0.includes('i = 0'), mo0);
    await settle(poke('mono', 'run'));
    await clickHot('mono', 'run');
    await waitLet('mono', mo0, 'closure run to end');
    const mo1 = await letText('mono');
    check('run jumps to the fixpoint', /i = [5-9]\d*/.test(mo1), mo1);
    await settle(poke('mono', 'a+'));
    await clickHot('mono', 'a+');
    await waitLet('mono', mo1, 'exponent changed');
    check('the presentation is editable', (await letText('mono')).includes('a = 4'), await letText('mono'));
    lap('done');
} catch (e) {
    console.log('  FAIL exception:', e?.message ?? e);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'egraphs: all ok' : 'egraphs: FAILURES');
process.exit(ok ? 0 : 1);
