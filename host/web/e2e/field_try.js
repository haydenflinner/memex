// Fields with rails (`lessons/field-kit.lina`) end to end: the screen's
// crosshair snaps among the lattice cells and the drop writes whole
// coordinates; the saddle's crosshair varies both coordinates and the
// drop writes them; a press on the reading holds the level and the next
// drag keeps the reading by rewriting `k`; a press on the regions'
// reading cycles the operation.
// r[verify program.livelit.field]
// r[verify program.livelit.field.drag]
// r[verify program.livelit.field.level]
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
const waitFresh = async (base) => {
    for (let k = 0; k < 180; k++) {
        const h = await fetch(base + '__build-health').then((r) => r.json()).catch(() => null);
        if (h && !h.stale) return h;
        await new Promise((r) => setTimeout(r, 1000));
    }
    return null;
};
const d = await Driver.launch();
lap('launched');
const ev = (e) => d.eval(e, true);
/// Pointer events on a `.vizpoke` region, in fractions of its rect.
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
const letText = (name) => ev(`(__lit.cards.find((c) => c.text.includes('let ${name} =')) ?? { text: '' }).text.match(/let ${name} = [^\\n]*/)?.[0] ?? ''`);
const waitLet = (name, from, label) => d.waitFor(`((__lit.cards.find((c) => c.text.includes('let ${name} =')) ?? { text: '' }).text.match(/let ${name} = [^\\n]*/)?.[0] ?? '') !== ${JSON.stringify(from)}`, { timeout: 120000, label });
const poke = (scene, on) => `.cardpin[data-scene="${scene}"] .vizpoke[title="${on}"]`;
/// After a write-back the live pass re-mounts the scene: wait for the region to be back, then a beat.
const settle = async (sel) => { await d.waitFor(`!!document.querySelector(${JSON.stringify(sel)})`, { timeout: 60000, label: `settled: ${sel}` }); await new Promise((r) => setTimeout(r, 700)); };
/// Eval calls drain. A gesture's vary/drop calls queue behind whatever
/// the last section left in flight (each a `VARY_EVALS`-bounded solve
/// plus the page's own live passes), so drain first on a loaded box.
const quiesce = () => d.waitFor(`(__lit.evalClient.rpc?.pending?.size ?? 0) === 0`, { timeout: 120000, label: 'eval calls drained' });
const num = String.raw`(-?[\d.]+(?:e-?\d+)?)`;
try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE, { bundle: true });
    lap('booted');
    await d.openPage('fields-guide', { listed: true, timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('${poke('sad', 'cross')}').length === 1`, { timeout: 120000, label: 'the saddle mounts with its crosshair' });
    lap('page open');

    // ---- the screen: a lattice, the drop lands on a cell ----
    const scr0 = await letText('scr');
    check('scr starts computed', scr0 === 'let scr = screen(3.0, 5.0)', scr0);
    // the crosshair is at (5, 2); cells are 26px, so ~2.9 widths of the 18px poke rect left is two cells
    await settle(poke('scr', 'cross'));
    const s1 = await gesture(poke('scr', 'cross'), [[0.5, 0.5], [-0.5, 0.5], [-1.5, 0.5], [-2.4, 0.5], [-2.4, 0.5]]);
    check('screen drag sent', s1 === 'sent', s1);
    await waitLet('scr', scr0, 'scr rewritten by the drop');
    const scr1 = await letText('scr');
    const ms = new RegExp(String.raw`Screen \{ bx: ${num}, by: ${num}, cx: ${num}, cy: ${num} \}`).exec(scr1);
    check('the drop writes a Screen literal', !!ms, scr1);
    if (ms) {
        const [bx, by, cx, cy] = ms.slice(1).map(Number);
        check('the ball did not move', bx === 3 && by === 5, scr1);
        check('the crosshair landed on a cell to the left', Number.isInteger(cx) && Number.isInteger(cy) && cx < 5 && cy === 2, scr1);
    }

    // ---- the saddle: a surface, both coordinates vary ----
    await quiesce();
    const sad0 = await letText('sad');
    check('sad starts computed', sad0 === 'let sad = saddle(0.0)', sad0);
    await settle(poke('sad', 'cross'));
    const s2 = await gesture(poke('sad', 'cross'), [[0.5, 0.5], [1.5, 0.5], [2.5, 0.8], [3.2, 1.6], [3.2, 1.6]]);
    check('saddle drag sent', s2 === 'sent', s2);
    await waitLet('sad', sad0, 'sad rewritten by the drop');
    const sad1 = await letText('sad');
    const re = new RegExp(String.raw`Saddle \{ k: ${num}, x: ${num}, y: ${num}, held: (true|false), lvl: ${num} \}`);
    const m1 = re.exec(sad1);
    check('the drop writes a Saddle literal', !!m1, sad1);
    let k1 = 0, x1 = 0, y1 = 0;
    if (m1) {
        [k1, x1, y1] = m1.slice(1, 4).map(Number);
        check('k did not move while the level was free', k1 === 0, sad1);
        check('the crosshair moved right and down', x1 > 1.0 && y1 < 0.5, sad1);
        check('the level stayed free', m1[4] === 'false', sad1);
    }

    // ---- hold the level: the next drag solves k ----
    await quiesce();
    await settle(poke('sad', 'hold:level'));
    const s3 = await gesture(poke('sad', 'hold:level'), [[0.2, 0.5], [0.2, 0.5]]);
    check('press on the reading sent', s3 === 'sent', s3);
    await waitLet('sad', sad1, 'sad rewritten by the press');
    const sad2 = await letText('sad');
    const m2 = re.exec(sad2);
    check('the press holds the level', !!m2 && m2[4] === 'true', sad2);
    const lvl = m2 ? Number(m2[5]) : NaN;
    if (m2) check('the held level is the reading at the crosshair', Math.abs(lvl - (x1 * x1 - y1 * y1 + k1)) < 0.02, `${lvl} vs ${x1 * x1 - y1 * y1 + k1}`);
    await quiesce();
    await settle(poke('sad', 'cross'));
    const s4 = await gesture(poke('sad', 'cross'), [[0.5, 0.5], [-0.5, 0.5], [-1.5, 0.3], [-2.5, 0.0], [-2.5, 0.0]]);
    check('held drag sent', s4 === 'sent', s4);
    await waitLet('sad', sad2, 'sad rewritten by the held drag');
    const sad3 = await letText('sad');
    const m3 = re.exec(sad3);
    check('the held drag writes a Saddle literal', !!m3, sad3);
    if (m3) {
        const [k3, x3, y3] = m3.slice(1, 4).map(Number);
        check('the crosshair moved', x3 !== x1 || y3 !== y1, sad3);
        check('k answered so the reading is still the held level', Math.abs(x3 * x3 - y3 * y3 + k3 - lvl) < 0.02, `${x3}² − ${y3}² + ${k3} = ${x3 * x3 - y3 * y3 + k3} vs ${lvl}`);
        check('k moved', k3 !== 0, sad3);
    }

    // ---- regions: a press cycles the operation ----
    await quiesce();
    const venn0 = await letText('venn');
    check('venn starts computed', venn0 === 'let venn = sets("and")', venn0);
    await settle(poke('venn', 'hold:level'));
    const s5 = await gesture(poke('venn', 'hold:level'), [[0.2, 0.5], [0.2, 0.5]]);
    check('press on the regions\' reading sent', s5 === 'sent', s5);
    await waitLet('venn', venn0, 'venn rewritten by the press');
    const venn1 = await letText('venn');
    check('the press cycles and → or', /op = "or"/.test(venn1), venn1);

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
    const compileError = await ev(`__lit.report?.compileError ?? null`);
    check('the page\'s check run compiles', compileError === null, String(compileError).slice(0, 200));
    const failed = await ev(`__lit.report?.failed ?? 0`);
    check('no kit check failed on the page', failed === 0, await ev(`JSON.stringify(__lit.report ?? null).slice(0, 600)`));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
