// Biology in Nina (`biomex/biomex-sequence-lab`): real published
// sequences compile and check in the browser, the charts mount, and a
// real key press on the reading-frame slider rewrites the widget and
// recomputes the translation. This is a live page proof, not a synthetic
// parser unit test.
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1400,1000'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const shot = async (path) => writeFileSync(path, Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));

async function runChecks(minChecks) {
    await ev(`window.__biomexPrev = __lit.report ?? null`);
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__biomexPrev && ((r.results ?? []).length >= ${minChecks} || !!r.compileError); })()`, { timeout: 120000, label: 'biomex checks' });
    return await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok).map((x) => x.src ?? x.name ?? '') }; })()))`);
}

try {
    await d.boot(BASE);
    await d.waitForBundle({ names: ['biomex/biomex-sequence-lab'] });
    await d.openPage('biomex/biomex-sequence-lab', { listed: true, timeout: 120000 });
    await d.waitFor(`typeof __lit.liveEnv?.gc === 'number'`, { timeout: 120000, label: 'bio live env' });

    const env = await ev(`JSON.parse(JSON.stringify((() => { const e = __lit.liveEnv ?? {}; return {
        gc: e.gc,
        counts: e.counts,
        human_mass_kda: e.human_mass_kda,
        mouse_mass_kda: e.mouse_mass_kda,
        translation: e.j_translation,
        frame0: e.frame_translation,
        alignment: e.alignment && { columns: e.alignment.columns, matches: e.alignment.matches, identity: e.alignment.identity, score: e.alignment.score },
        cards: __lit.cards.map((c) => c.kind),
    }; })()))`);
    check('phiX174 composition reaches the browser env', env.gc > 0.44764 && env.gc < 0.44765 && JSON.stringify(env.counts) === JSON.stringify([1291, 1157, 1254, 1684, 0]), JSON.stringify(env));
    check('phiX174p09 translates to the published protein', env.translation === 'MSKGKKRSGARPGRPQPLRGTKGKRKGARLWYVGGQQF*', env.translation);
    check('insulin masses carry through as kDa numbers', env.human_mass_kda > 11.9808 && env.human_mass_kda < 11.9809 && env.mouse_mass_kda > 12.3642 && env.mouse_mass_kda < 12.3643, JSON.stringify(env));
    check('human/mouse insulin alignment is exact in the page', env.alignment?.columns === 110 && env.alignment?.matches === 90 && env.alignment?.score === 478 && Math.abs(env.alignment.identity - 90 / 110) < 1e-9, JSON.stringify(env.alignment));
    check('the page has prose, code, widget and chart cards', ['prose', 'code', 'widget', 'chart', 'data'].every((k) => env.cards.includes(k)), env.cards.join(','));

    const rep = await runChecks(22);
    check('sequence lab compiles', rep.compileError == null, rep.compileError);
    check('all biological checks pass in the browser', rep.count >= 22 && rep.passed === rep.count, JSON.stringify(rep).slice(0, 900));

    await d.waitFor(`document.querySelectorAll('.uplot').length >= 2`, { timeout: 60000, label: 'uPlot analysis charts mounted' });
    check('analysis charts mount', true);

    const widget = await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('frame\\n')); if (!c) return null; __lit.centerOn(c.x + 150, c.y + 50); return c.id; })()`);
    check('the frame widget is present', !!widget, String(widget));
    await new Promise((r) => setTimeout(r, 500));
    const input = `[data-card-id="${widget}"] .wgt input[type=range]`;
    await d.waitFor(`!!document.querySelector(${JSON.stringify(input)})`, { timeout: 30000, label: 'frame slider mounted' });
    await d.clickEl(input);
    await d.key('ArrowRight');
    await d.key('ArrowRight');
    await d.waitFor(`__lit.liveEnv?.frame === 2 && (__lit.liveEnv?.frame_translation ?? '') !== (__lit.liveEnv?.j_translation ?? '')`, { timeout: 30000, label: 'frame rebake' });
    const moved = await ev(`JSON.parse(JSON.stringify({ frame: __lit.liveEnv.frame, text: __lit.cards.find((c) => c.id === '${widget}')?.text, len: (__lit.liveEnv.frame_translation ?? '').length }))`);
    check('real keys move the reading-frame slider and recompute translation', moved.frame === 2 && moved.text.includes('= 2') && moved.len === 38, JSON.stringify(moved));
    await shot('/tmp/biomex-sequence-lab.png');

    const errors = (d.consoleErrors ?? []).filter((e) =>
        !e.includes('ERR_CONNECTION_REFUSED') &&
        !e.includes('__diff/health') &&
        !e.includes('pkg-lite is stale'));
    check('no browser console errors across the biomex walk', errors.length === 0, errors.join('\n'));
} catch (e) {
    check('no exception', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite();
}

console.log(ok ? 'biomex e2e: ok' : 'biomex e2e: failed');
process.exit(ok ? 0 : 1);
