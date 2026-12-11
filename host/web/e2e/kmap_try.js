// Four logic rails (`lessons/karnaugh-kit.lina`) end to end: the Karnaugh
// map is a field over two stacked bit rails; the crosshair snaps among
// its sixteen cells and the drop writes the cell; a press on the reading
// flips the bit under the crosshair and rewrites the truth table.
// r[verify program.livelit.field.stack]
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
const num = String.raw`(-?[\d.]+(?:e-?\d+)?)`;
const re = new RegExp(String.raw`Kmap \{ bits: \[([^\]]*)\], x: ${num}, y: ${num} \}`);
const bitsOf = (m) => m[1].split(',').map((s) => Number(s.trim()));
const DEMO = [1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1];
try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE, { bundle: true });
    lap('booted');
    await d.openPage('karnaugh', { listed: true, timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('${poke('f', 'cross')}').length === 1`, { timeout: 120000, label: 'the map mounts with its crosshair' });
    lap('page open');

    const f0 = await letText('f');
    check('f starts as a constant call', f0 === 'let f = kmap(demo_bits())', f0);

    // ---- a drag of the crosshair lands on the next cell ----
    await settle(poke('f', 'cross'));
    const g1 = await gesture(poke('f', 'cross'), [[0.5, 0.5], [1.0, 0.5], [1.5, 0.5], [1.95, 0.5], [1.95, 0.5]]);
    check('map drag sent', g1 === 'sent', g1);
    await waitLet('f', f0, 'f rewritten by the drop');
    const f1 = await letText('f');
    const m1 = re.exec(f1);
    check('the drop writes a Kmap literal', !!m1, f1);
    if (m1) {
        check('the crosshair landed one cell right (CD = 01)', Number(m1[2]) === 1 && Number(m1[3]) === 0, f1);
        check('a move leaves the truth table alone', bitsOf(m1).join() === DEMO.join(), f1);
    }

    // ---- a press on the reading flips the bit under the crosshair: m1 ----
    await settle(poke('f', 'hold:level'));
    const g2 = await gesture(poke('f', 'hold:level'), [[0.3, 0.5], [0.3, 0.5]]);
    check('press sent', g2 === 'sent', g2);
    await waitLet('f', f1, 'f rewritten by the press');
    const f2 = await letText('f');
    const m2 = re.exec(f2);
    check('the press writes a Kmap literal', !!m2, f2);
    if (m2) {
        const b = bitsOf(m2);
        const want = DEMO.slice(); want[1] = 1;
        check('the press flipped m1 and nothing else', b.join() === want.join(), f2);
        check('the crosshair stayed', Number(m2[2]) === 1 && Number(m2[3]) === 0, f2);
    }

    const compileError = await ev(`__lit.report?.compileError ?? null`);
    check('the page\'s check run compiles', compileError === null, String(compileError).slice(0, 200));
    const failed = await ev(`__lit.report?.failed ?? 0`);
    check('no kit check failed on the page', failed === 0, await ev(`JSON.stringify(__lit.report ?? null).slice(0, 600)`));
    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'kmap: PASS' : 'kmap: FAIL');
process.exit(ok ? 0 : 1);
