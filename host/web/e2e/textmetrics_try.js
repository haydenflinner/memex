// Scene text metrics integration proof in a real browser. Materia's
// ToggleGroup lays out and hit-tests through `game::text_width`; the host
// measures the exact Canvas2D font shorthand it paints, feeds those widths
// back as input, and registers any curated catalog face named by a scene
// family chain. The catalog probe also shows the before/after difference
// between fallback monospace and metric-diverse verified faces.
//
//   node e2e/textmetrics_try.js

import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const d = await Driver.launch({ reader: true, args: ['--window-size=1400,980'] });
const ev = (e) => d.eval(e, true);
const NOISE = /WebGPU|webgpu|favicon|7347|__diff\/health|pkg-lite is stale|ERR_CONNECTION_REFUSED|deprecated parameters|littlejs debug/i;

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const prims = async () => (await ev(`((__lit.game.rep() || {}).prims || [])`)) ?? [];
const groupPos = async () => {
    const ps = await prims();
    const out = {};
    for (const p of ps) {
        if ((p.kind === 'text' || p.kind === 'ctext') && ['Red', 'Green', 'Blue'].includes(p.text) && out[p.text] == null)
            out[p.text] = { x: p.x, y: p.y, family: p.family ?? '', weight: p.weight ?? 400 };
    }
    return out;
};

try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 980, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.openPage('materia/core-demo', { listed: true, timeout: 120000 });
    // Capture the unregistered fallback widths before starting the scene:
    // Materia's own family chain contains Inter, so measuring "before"
    // after feedback begins would already be an after measurement for it.
    const baseWidths = await ev(`(async () => {
        const tm = await __lit.mod('textmetrics');
        const out = {};
        for (const family of ['Inter', 'JetBrains Mono', 'Barlow Condensed', 'Michroma']) {
            out[family] = tm.measureSceneTextForTest({ kind: 'text', text: 'Materia metrics 123', size: 19, family: family + ', ui-monospace, monospace', weight: 400, stretch: 100 });
        }
        return out;
    })()`);
    await ev('__lit.game.on() || __lit.game.start()');
    await d.waitFor('__lit.game.on() && __lit.game.frames() > 1', { timeout: 120000, label: 'materia core game first frames' });
    const early = await groupPos();
    check('toggle-group labels are present from the first frames', ['Red', 'Green', 'Blue'].every((k) => early[k]), JSON.stringify(early));

    await d.waitFor('__lit.game.frames() > 24', { timeout: 30000, label: 'measured feedback frames' });
    await elapse(700, 'catalog scene faces finish registering');
    await d.frames(3);
    const pos = await groupPos();
    check('toggle-group labels survive feedback convergence', ['Red', 'Green', 'Blue'].every((k) => pos[k]), JSON.stringify(pos));
    const rg = pos.Green.x - pos.Red.x;
    const gb = pos.Blue.x - pos.Green.x;
    console.log(`  materia toggle centres: red=${pos.Red.x.toFixed(2)} green=${pos.Green.x.toFixed(2)} blue=${pos.Blue.x.toFixed(2)} gaps RG=${rg.toFixed(2)} GB=${gb.toFixed(2)}`);
    check('measured segments are no longer equal-width slots', Math.abs(rg - gb) > 2.0, `RG ${rg}, GB ${gb}`);
    check('longer Blue/Green side gets more room than Red/Green side', gb > rg * 1.02, `RG ${rg}, GB ${gb}`);
    check('scene text carries the Materia/catalog family metadata', pos.Red.family.includes('Reactor7') && pos.Red.family.includes('Inter'), pos.Red.family);

    const fit = await ev(`(async () => {
        const tm = await __lit.mod('textmetrics');
        const spec = (text) => ({ kind: 'text', text, size: 19, family: "Reactor7, Inter, ui-monospace, monospace", weight: 400, stretch: 100 });
        const labels = ['Red', 'Green', 'Blue'];
        const tw = labels.map((t) => tm.measureSceneTextForTest(spec(t)));
        const nat = tw.map((w) => w + 28);
        const pos = ${JSON.stringify(pos)};
        const scale1 = (pos.Green.x - pos.Red.x) / ((nat[0] + nat[1]) / 2);
        const scale2 = (pos.Blue.x - pos.Green.x) / ((nat[1] + nat[2]) / 2);
        const scale = (scale1 + scale2) / 2;
        const seg = nat.map((w) => w * scale);
        return { tw, nat, scale1, scale2, seg, overflow: tw.map((w, i) => w / seg[i]) };
    })()`);
    console.log(`  materia fit: text=${fit.tw.map((x) => x.toFixed(1)).join('/')} segment=${fit.seg.map((x) => x.toFixed(1)).join('/')} overflow=${fit.overflow.map((x) => x.toFixed(2)).join('/')}`);
    check('centre gaps agree with the measured width model', Math.abs(fit.scale1 - fit.scale2) / Math.max(fit.scale1, fit.scale2) < 0.08, JSON.stringify(fit));
    check('toggle labels fit inside their measured segments', Math.max(...fit.overflow) < 0.86, JSON.stringify(fit.overflow));

    const fontReady = await ev(`(async () => ({
        inter: document.fonts.check('16px Inter'),
        press: document.fonts.check('16px "Press Start 2P"'),
        epoch: (await __lit.mod('fontcatalog')).catalogDomFontEpoch(),
    }))()`);
    check('scene family chains register Inter in the DOM', fontReady.inter, JSON.stringify(fontReady));
    check('scene family chains register Press Start 2P in the DOM', fontReady.press, JSON.stringify(fontReady));
    check('catalog DOM registration advanced the measurement epoch', fontReady.epoch >= 2, JSON.stringify(fontReady));

    const rows = [];
    for (const family of ['Inter', 'JetBrains Mono', 'Barlow Condensed', 'Michroma']) {
        const row = await ev(`(async () => {
            const tm = await __lit.mod('textmetrics');
            const fc = await __lit.mod('fontcatalog');
            const spec = { kind: 'text', text: 'Materia metrics 123', size: 19, family: ${JSON.stringify(`'${family}', ui-monospace, monospace`)}, weight: 400, stretch: 100 };
            const before = ${JSON.stringify(baseWidths)}[${JSON.stringify(family)}];
            const loaded = await fc.ensureCatalogDomFamily(${JSON.stringify(family)});
            await document.fonts.ready;
            const after = tm.measureSceneTextForTest(spec);
            return { family: ${JSON.stringify(family)}, before, after, loaded, check: document.fonts.check(${JSON.stringify(`19px "${family}"`)}) };
        })()`);
        rows.push(row);
        console.log(`  catalog face ${row.family}: fallback ${row.before.toFixed(2)}px → measured ${row.after.toFixed(2)}px`);
    }
    const spread = (xs) => (Math.max(...xs) - Math.min(...xs)) / Math.max(...xs);
    const beforeSpread = spread(rows.map((r) => r.before));
    const afterSpread = spread(rows.map((r) => r.after));
    console.log(`  catalog width spread: fallback ${(beforeSpread * 100).toFixed(1)}%, registered ${(afterSpread * 100).toFixed(1)}%`);
    check('all probed catalog faces registered', rows.every((r) => r.loaded && r.check), JSON.stringify(rows));
    check('unregistered faces collapse onto fallback metrics', beforeSpread < 0.03, beforeSpread.toFixed(3));
    check('registered catalog faces are metric-diverse', afterSpread > 0.12, afterSpread.toFixed(3));
    check('registration changes metric-diverse measured widths honestly', rows.filter((r) => Math.abs(r.after - r.before) > 1.0).length >= 3, JSON.stringify(rows));

    const errors = (d.consoleErrors ?? []).filter((e) => !NOISE.test(e));
    check('no browser console errors across the scene-metrics walk', errors.length === 0, errors.join('\n'));
} catch (e) {
    check('no exception', false, String(e?.stack ?? e));
} finally {
    await d.close();
    if (own) await own.close();
}

console.log(ok ? 'scene text metrics e2e: ok' : 'scene text metrics e2e: failed');
process.exit(ok ? 0 : 1);
