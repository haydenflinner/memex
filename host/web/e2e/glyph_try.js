// Glyphs with holes (`lessons/glyph-kit.lina`) end to end: a slot of a
// glyph is a knob on a rail, and dragging it makes the drag engine solve
// the relation for the free slot. The triangle's power knob rewrites
// `let tri` with the base that gives that power while the exponent is
// held; the sum's total knob snaps among the sums of squares and the
// bound follows; the monochord's bridge is the ratio and the cents
// answer. r[verify program.livelit.glyph]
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
const knob = (scene, slot) => `.cardpin[data-scene="${scene}"] .vizpoke[title="${slot}"]`;
try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE, { bundle: true });
    lap('booted');
    await d.openPage('glyphs-guide', { listed: true, timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('${knob('tri', 'power')}').length === 1`, { timeout: 120000, label: 'the triangle mounts with its knobs' });
    lap('page open');

    // ---- the triangle: exponent held, drag the power → the base answers ----
    const tri0 = await letText('tri');
    check('tri starts computed', tri0 === 'let tri = pow_glyph(2.0, 3.0)', tri0);
    // the power rail is 72px, log 0.001..1e6; the knob sits at 8. Walk it
    // right by ~a quarter of the rail (18px = one knob width).
    const sent = await gesture(knob('tri', 'power'), [[0.5, 0.5], [0.8, 0.5], [1.2, 0.5], [1.5, 0.5], [1.5, 0.5]]);
    check('power drag sent', sent === 'sent', sent);
    await waitLet('tri', tri0, 'tri rewritten by the drop');
    const tri1 = await letText('tri');
    const m = /Pow \{ base: ([\d.]+), exp: ([\d.]+), power: ([\d.]+), held: "exp" \}/.exec(tri1);
    check('the drop writes a Pow literal with the exponent still held', !!m, tri1);
    if (m) {
        const [base, exp, power] = m.slice(1).map(Number);
        check('the exponent did not move', Math.abs(exp - 3) < 1e-9, tri1);
        check('the power grew', power > 8, tri1);
        check('the base answers: base^3 = power', Math.abs(Math.pow(base, 3) - power) < 1e-6 * Math.max(1, power), `${base}^3 = ${Math.pow(base, 3)} vs ${power}`);
    }
    lap('triangle done');

    // ---- the sum: drag the total; it snaps to a sum of squares ------------
    await d.waitFor(`__lit.liveInfo?.src?.includes('let tri = Pow {')`, { timeout: 120000, label: 'live pass caught up' });
    const sig0 = await letText('sigma');
    check('sigma starts computed', sig0 === 'let sigma = sum_glyph(4)', sig0);
    const sentS = await gesture(knob('sigma', 'total'), [[0.5, 0.5], [0.9, 0.5], [1.4, 0.5], [1.8, 0.5], [1.8, 0.5]]);
    check('total drag sent', sentS === 'sent', sentS);
    await waitLet('sigma', sig0, 'sigma rewritten by the drop');
    const sig1 = await letText('sigma');
    const ms = /Sum \{ n: (\d+), total: ([\d.]+) \}/.exec(sig1);
    check('the drop writes a Sum literal', !!ms, sig1);
    if (ms) {
        const n = Number(ms[1]), total = Number(ms[2]);
        check('the bound grew', n > 4, sig1);
        check('the total is the sum of squares to that bound', total === (n * (n + 1) * (2 * n + 1)) / 6, sig1);
    }
    lap('sum done');

    // ---- the monochord: the bridge is the ratio knob on the string --------
    await d.waitFor(`__lit.liveInfo?.src?.includes('let sigma = Sum {')`, { timeout: 120000, label: 'live pass caught up' });
    const ch0 = await letText('chord');
    check('chord starts as a constructor call on data', ch0 === 'let chord = mono_glyph(0.6667)', ch0);
    // the string is 300px; the bridge sits at 2/3 on a log rail. Pull it ~40px left: a higher pitch.
    const sentM = await gesture(knob('chord', 'ratio'), [[0.5, 0.5], [0.0, 0.5], [-0.8, 0.5], [-1.6, 0.5], [-1.7, 0.5]]);
    check('bridge drag sent', sentM === 'sent', sentM);
    await waitLet('chord', ch0, 'chord rewritten by the drop');
    const ch1 = await letText('chord');
    const mm = /Mono \{ ratio: ([\d.]+), cents: ([\d.]+) \}/.exec(ch1);
    check('the drop writes a Mono literal', !!mm, ch1);
    if (mm) {
        const ratio = Number(mm[1]), cents = Number(mm[2]);
        check('the bridge moved toward the nut', ratio < 0.6667 && ratio > 0.4, ch1);
        check('the cents answer the ratio', Math.abs(cents - 1200 * Math.log2(1 / ratio)) < 1e-6, ch1);
    }
    lap('monochord done');

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
