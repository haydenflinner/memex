// A colour picker is a field (`lessons/okhsv-kit.lina`) end to end: the
// picker's cells are painted with their own hex colours and differ across
// the square; dragging the crosshair rewrites `let pick`'s saturation and
// value; dragging the hue knob rewrites its hue, and pushing it past the
// rail's end wraps; the Oklab slice paints only the cells inside the
// gamut.
// r[verify program.livelit.field.swatch]
// r[verify program.livelit.glyph.wrap]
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
/// Colour samples of a scene's canvas on a coarse grid: [r, g, b] per sample.
const samples = (scene) => ev(`(() => {
    const c = document.querySelector('.cardpin[data-scene="${scene}"] canvas');
    if (!c) return [];
    const o = document.createElement('canvas'); o.width = c.width; o.height = c.height;
    const g = o.getContext('2d'); g.drawImage(c, 0, 0);
    const d = g.getImageData(0, 0, o.width, o.height).data;
    const out = [];
    for (let y = 8; y < o.height; y += 12) for (let x = 8; x < o.width; x += 12) { const i = (y * o.width + x) * 4; if (d[i + 3] > 200) out.push([d[i], d[i + 1], d[i + 2]]); }
    return out;
})()`);
const chroma = ([r, g, b]) => Math.max(r, g, b) - Math.min(r, g, b);
const distinct = (xs) => new Set(xs.map((p) => p.join(','))).size;
const num = String.raw`(-?[\d.]+(?:e-?\d+)?)`;
const re = new RegExp(String.raw`Okhsv \{ h: ${num}, s: ${num}, v: ${num}, held: (true|false), lvl: ${num} \}`);
try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE, { bundle: true });
    lap('booted');
    await d.openPage('okhsv', { listed: true, timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('${poke('pick', 'hue')}').length === 1`, { timeout: 120000, label: 'the picker mounts with its hue knob' });
    lap('page open');

    // ---- the cells are painted with their own colours ----
    const f0 = await samples('pick');
    const vivid0 = f0.filter((p) => chroma(p) > 60);
    check('the picker paints many distinct colours', distinct(vivid0) > 100, `${distinct(vivid0)} distinct vivid samples of ${f0.length}`);
    check('white is in the slice (no saturation, full value)', f0.some(([r, g, b]) => r > 246 && g > 246 && b > 246), `${f0.length} samples`);
    const slice = await samples('slice');
    const vividS = slice.filter((p) => chroma(p) > 60).length;
    check('the Oklab slice paints only part of its square', vividS > 10 && vividS < slice.length * 0.6, `${vividS} vivid of ${slice.length}`);

    // ---- the crosshair rewrites s and v ----
    const p0 = await letText('pick');
    check('pick starts computed', p0 === 'let pick = okhsv(0.08, 0.9, 0.9)', p0);
    await settle(poke('pick', 'cross'));
    const s1 = await gesture(poke('pick', 'cross'), [[0.5, 0.5], [-0.5, 0.5], [-1.5, 1.0], [-3.0, 2.0], [-3.0, 2.0]]);
    check('crosshair drag sent', s1 === 'sent', s1);
    await waitLet('pick', p0, 'pick rewritten by the crosshair');
    const p1 = await letText('pick');
    const m1 = re.exec(p1);
    check('the drop writes an Okhsv literal', !!m1, p1);
    if (m1) {
        const [h, s, v] = m1.slice(1, 4).map(Number);
        check('the hue did not move', Math.abs(h - 0.08) < 1e-9, p1);
        check('saturation and value fell (left and down)', s < 0.9 && v < 0.9, p1);
    }

    // ---- the hue knob rewrites h ----
    await settle(poke('pick', 'hue'));
    const s2 = await gesture(poke('pick', 'hue'), [[0.5, 0.5], [1.5, 0.5], [3.0, 0.5], [4.0, 0.5], [4.0, 0.5]]);
    check('hue drag sent', s2 === 'sent', s2);
    await waitLet('pick', p1, 'pick rewritten by the hue knob');
    const p2 = await letText('pick');
    const m2 = re.exec(p2);
    check('the hue drop writes an Okhsv literal', !!m2, p2);
    if (m2 && m1) {
        check('the hue grew and stayed in turns', Number(m2[1]) > 0.08 && Number(m2[1]) < 1, p2);
        check('saturation and value kept', m2[2] === m1[2] && m2[3] === m1[3], p2);
        const f1 = await samples('pick');
        check('the slice re-coloured with the hue', JSON.stringify(f1) !== JSON.stringify(f0));
    }

    // ---- the wrap: 370° sets 10° (the kit's check, read live) ----
    const wrapped = await ev(`__lit.report?.failed ?? 0`);
    check('no kit check failed on the page', wrapped === 0, await ev(`JSON.stringify(__lit.report ?? null).slice(0, 600)`));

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
