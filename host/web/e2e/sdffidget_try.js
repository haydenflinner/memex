// The sdf-fidget page in the browser: it compiles, every check passes,
// its live values are the ones the mimas CLI computes for the same code,
// its six figures are stored in the page (blob tokens that resolve, not
// URLs), and a drag on the corner view turns it (the `let` is rewritten).
// Desktop screenshots go to SHOTS (default: /tmp). Phone size is the
// corpus sweep's: corpus_invariants_try.lina -- --names fields/sdf-fidget.
//
//   LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/sdffidget_try.js
//
// The CLI figures come from tools/sdfmesh/run.sh on the page's code
// blocks (docs/devlog/sdfshare-2026-12-01.md).
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const SHOTS = process.env.SHOTS ?? '/tmp';
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false });
    writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${SHOTS}/${name}.png`);
};
/// Bring the `i`th match of `sel` to 110 px from the top: pan the
/// desktop canvas, or scroll the phone column's box.
const bringUp = (sel, i = 0) => ev(`(async () => {
    const el = () => document.querySelectorAll(${JSON.stringify(sel)})[${i}];
    if (!el()) return 'missing';
    // the phone column scrolls a DOM box; the desktop sheet pans
    const box = (() => { for (let e = el().parentElement; e; e = e.parentElement) { const o = getComputedStyle(e).overflowY; if ((o === 'auto' || o === 'scroll') && e.scrollHeight > e.clientHeight) return e; } return null; })();
    for (let k = 0; k < 6; k++) {
        const dy = el().getBoundingClientRect().top - 110;
        if (Math.abs(dy) < 4) break;
        if (box) box.scrollTop += dy;
        else { const [x, y] = __lit.pan; __lit.setView(x, y - dy, __lit.zoom); }
        await new Promise((r) => setTimeout(r, 300));
    }
    return Math.round(el().getBoundingClientRect().top);
})()`);
const VIEW = "((__lit.cards.find((c) => c.text.includes('let corner_view')) ?? { text: '' }).text.match(/let corner_view = [^\\n]*/)?.[0] ?? '')";

try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    const t = Date.now();
    await ev(`window.__prev = __lit.report ?? null`);
    await d.openPage('fields/sdf-fidget', { listed: true, timeout: 60000 });
    const tOpen = Date.now();
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__prev && ((r.results ?? []).length >= 8 || !!r.compileError); })()`, { timeout: 240000, label: 'checks' });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null, warnings: (r.compileWarnings ?? []).map((w) => w.text), fails: rs.filter((x) => !x.ok) }; })()))`);
    if (rep.warnings.length) console.log(`  warnings: ${JSON.stringify(rep.warnings)}`);
    console.log(`fields/sdf-fidget: ${rep.passed}/${rep.count} checks; open ${tOpen - t} ms, checks ${Date.now() - tOpen} ms`);
    check('compiles', rep.compileError == null, rep.compileError);
    check('8+ checks, all pass', rep.count >= 8 && rep.passed === rep.count, JSON.stringify(rep));

    await d.waitFor(`Object.keys(__lit.liveVals ?? {}).length > 0`, { timeout: 30000 });
    const vals = await ev(`JSON.parse(JSON.stringify(__lit.liveVals))`);
    const num = (k) => parseFloat(String(vals[k]));
    console.log('  live:', JSON.stringify({ vol: vals.vol, vol_mirror: vals.vol_mirror, mirror_diff: vals.mirror_diff, corner_gap: vals.corner_gap, nina_gap: vals.nina_gap, fidget_gap: vals.fidget_gap }));
    check('notch volume at n = 16 is the CLI value', Math.abs(num('vol') - 0.6522914318715667) < 1e-15, vals.vol);
    check('mirrored volume is the CLI value', Math.abs(num('vol_mirror') - 0.6522914318715658) < 1e-15, vals.vol_mirror);
    check('fidget gap reads 0.0295', Math.abs(num('fidget_gap') - 0.02950105930301484) < 1e-9, vals.fidget_gap);

    // the figures are page blobs that resolve
    const figs = await ev(`JSON.parse(JSON.stringify(__lit.cards.filter((c) => c.kind === 'image').map((c) => ({ name: c.text.split('\\n')[0], blob: /^image image\\/webp blob:[0-9a-z]+$/m.test(c.text), url: /image-url/.test(c.text) }))))`);
    check('six figure cards', figs.length === 6, JSON.stringify(figs));
    check('every figure is stored in the page, none fetched by URL', figs.every((f) => f.blob && !f.url), JSON.stringify(figs));
    await ev(`window.scrollTo(0, 0)`);
    // every figure's <img> decodes
    const decoded = await ev(`(async () => {
        const out = [];
        for (const el of [...document.querySelectorAll('.card.image')]) {
            let img = null;
            for (let i = 0; i < 100 && !(img && img.complete && img.naturalWidth > 0); i++) { await new Promise((r) => setTimeout(r, 50)); img = el.querySelector('img'); }
            out.push(img ? img.naturalWidth : 0);
        }
        return out;
    })()`);
    check('all six figures decode', decoded.length === 6 && decoded.every((w) => w > 1000), JSON.stringify(decoded));

    // the money shot and the live corner, desktop
    console.log(`  figure top ${await bringUp('.card.image', 0)}`);
    await d.frames(4);
    await shot('sdffidget-desktop-corner');
    await d.waitFor(`document.querySelector('.vizpoke[title="orbit"]')`, { timeout: 60000, label: 'orbit region' });
    console.log(`  orbit top ${await bringUp('.vizpoke[title="orbit"]')}`);
    await d.frames(4);
    await shot('sdffidget-desktop-orbit');

    // a drag turns the view: the `let` is rewritten
    const before = await ev(VIEW);
    check('the view starts at its literal', before === 'let corner_view = Orbit { yaw = -40, pitch = -30 }', before);
    const orbitBox = await ev(`(() => { const r = document.querySelector('.vizpoke[title="orbit"]').getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; })()`);
    check('orbit region has a box', orbitBox?.w > 100 && orbitBox?.h > 100, JSON.stringify(orbitBox));
    const points = Array.from({ length: 7 }, (_, i) => [
        orbitBox.x + orbitBox.w * (0.3 + 0.05 * i),
        orbitBox.y + orbitBox.h * 0.5,
    ]);
    await d.stroke(points, { stepMs: 40 });
    // the writeback spells fields `name: value` (docs/devlog/fieldguide-2026-12-01.md, papercut 12)
    const tDrag = Date.now();
    await d.waitFor(`!/yaw\\s*[:=]\\s*-40,/.test(${VIEW})`, { timeout: 90000, label: 'view turned' }).catch(() => {});
    const after = await ev(VIEW);
    console.log(`  turned in ${Date.now() - tDrag} ms: ${after}`);
    check('a drag turns the view', /^let corner_view = Orbit \{ yaw\s*[:=]\s*-?\d+, pitch\s*[:=]\s*-?\d+ \}$/.test(after) && !/yaw\s*[:=]\s*-40,/.test(after), after);
    await d.waitForIdle({ timeout: 60000 }).catch(() => {});
    await d.frames(6);
    await shot('sdffidget-desktop-orbit-turned');
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'sdffidget: all ok' : 'sdffidget: FAILED');
process.exit(ok ? 0 : 1);
