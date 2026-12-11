// The environments page, driven with real input: the seeded document
// compiles, the toy bioinformatics computation runs, the prose holes
// bake, and moving both threshold controls rewrites the live answer.
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch({ args: ['--window-size=1440,1000'] });
const ev = (e) => d.eval(e, true);
const cardId = async (part) => await ev(`(__lit.cards.find((c) => (c.text ?? '').includes(${JSON.stringify(part)})) ?? {}).id ?? null`);
const svgOf = async (part) => {
    const id = await cardId(part);
    if (!id) return null;
    return await ev(`(__lit.proseBmp[${JSON.stringify(id)}]?.key ?? null)`);
};
const show = async (id) => {
    await ev(`(() => { const c = __lit.cards.find((c) => c.id === '${id}'); if (c) __lit.centerOn(c.x + 150, c.y + 40); })()`);
    await d.frames(2);
};

try {
    await d.boot(BASE, { bundle: true });
    await d.openPage('environments', { listed: true, timeout: 120000 });

    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 12`, { timeout: 120000, label: 'environment checks ran' });
    const rep = JSON.parse(await ev(`JSON.stringify(__lit.report ?? {})`));
    const failed = (rep.results ?? []).filter((r) => !r.ok);
    check('the page compiles', !rep.compileError, String(rep.compileError ?? '').slice(0, 300));
    check('every arithmetic check passes', (rep.results ?? []).length >= 12 && failed.length === 0, JSON.stringify(failed).slice(0, 400));

    const quote = await ev(`(__lit.cards.find((c) => (c.text ?? '').includes('working their way through conda hell'))?.text ?? null)`);
    check('the anonymized Hacker News quotation is present', !!quote && quote.includes('a student, on Hacker News, 2026-12-03') && quote.includes('2025 Harvard Bioinfo Environment'), String(quote ?? '').slice(0, 160));

    await d.waitFor(`[...document.querySelectorAll('.card .chartview .chartfig')].filter((f) => (f.querySelector('svg, canvas')?.getBoundingClientRect().height ?? 0) > 40).length === 1`, { timeout: 120000, label: 'toy chart rendered' });
    await d.waitFor(`__lit.cards.filter((c) => c.kind === 'prose' && !c.hidden).every((c) => !!__lit.proseBmp?.[c.id])`, { timeout: 120000, label: 'prose baked' });
    const counts = await ev(`(() => ({
        widgets: __lit.cards.filter((c) => c.kind === 'widget').length,
        charts: [...document.querySelectorAll('.card .chartview .chartfig')].map((f) => f.querySelector('svg, canvas')?.getBoundingClientRect().height ?? 0),
        dataTables: document.querySelectorAll('.card .datatab').length,
        prose: __lit.cards.filter((c) => c.kind === 'prose' && !c.hidden).length,
        baked: __lit.cards.filter((c) => c.kind === 'prose' && !c.hidden && !!__lit.proseBmp?.[c.id]).length,
        proseErrs: Object.values(__lit.proseErr ?? {}).filter(Boolean).length,
    }))()`);
    check('two live controls are on the page', counts.widgets === 2, String(counts.widgets));
    check('the toy chart renders', counts.charts.length === 1 && counts.charts.every((h) => h > 40), JSON.stringify(counts.charts));
    check('the dataset card previews as a table', counts.dataTables >= 1, String(counts.dataTables));
    check('every prose card typesets', counts.prose > 0 && counts.baked === counts.prose, `${counts.baked}/${counts.prose}`);
    check('no prose diagnostic', counts.proseErrs === 0, String(counts.proseErrs));

    const env0 = await ev(`__lit.liveEnv ?? {}`);
    check('default toy result is live', env0.pass_txt === '4 of 8' && env0.mean_gc_txt === '56.2%' && env0.gc_passing_txt === '6 of 8', JSON.stringify({ pass: env0.pass_txt, mean: env0.mean_gc_txt, gc: env0.gc_passing_txt }));
    check('thresholds and reverse complement reach prose', env0.thresholds_txt === 'GC at least 40%, quality at least 30' && env0.rc_example_txt === 'GGCGATCG becomes CGATCGCC', JSON.stringify({ thresholds: env0.thresholds_txt, rc: env0.rc_example_txt }));
    const resultSvg0 = await svgOf('At the current thresholds');
    check('live-result prose card has a bake key', !!resultSvg0, String(resultSvg0));

    const quoteId = await cardId('working their way through conda hell');
    if (quoteId) await ev(`(() => { const c = __lit.cards.find((c) => c.id === '${quoteId}'); if (c) __lit.centerOn(c.x + c.w / 2, c.y + 120); })()`);
    await d.frames(2);
    const opening = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(new URL('../../../docs/devlog/environments-opening.png', import.meta.url), Buffer.from(opening.data, 'base64'));
    console.log('  evidence: docs/devlog/environments-opening.png');

    // Move the GC threshold with real input. At 100 percent and quality
    // 30, only r004 passes: r007 is also 100 percent GC but its quality is 18.
    const gc = await ev(`(__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('gc_min_pct\\n')) ?? {}).id`);
    check('GC control found', !!gc, String(gc));
    await show(gc);
    await d.clickEl(`[data-card-id="${gc}"] .wgt input[type=range]`);
    await d.key('End');
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${gc}')?.text ?? '').includes('= 100')`, { timeout: 30000, label: 'GC widget rewrote its tail' });
    await d.waitFor(`__lit.liveEnv?.pass_txt === '1 of 8'`, { timeout: 120000, label: 'GC filter recomputed' });
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => (c.text ?? '').includes('At the current thresholds')); return c && (__lit.proseBmp[c.id]?.key ?? null) && __lit.proseBmp[c.id].key !== ${JSON.stringify(resultSvg0 ?? '')}; })()`, { timeout: 120000, label: 'GC result rebaked' });
    const env1 = await ev(`__lit.liveEnv ?? {}`);
    const resultSvg1 = await svgOf('At the current thresholds');
    check('GC slider moves the live result', env1.pass_txt === '1 of 8' && env1.gc_passing_txt === '2 of 8', JSON.stringify({ pass: env1.pass_txt, gc: env1.gc_passing_txt }));
    check('result prose rebakes after the GC slider', !!resultSvg1 && resultSvg1 !== resultSvg0, `${String(resultSvg0).length} → ${String(resultSvg1).length}`);

    // Move quality with real input too. At quality 40 no toy read passes.
    const qual = await ev(`(__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('quality_min\\n')) ?? {}).id`);
    check('quality control found', !!qual, String(qual));
    await show(qual);
    await d.clickEl(`[data-card-id="${qual}"] .wgt input[type=range]`);
    await d.key('End');
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${qual}')?.text ?? '').includes('= 40')`, { timeout: 30000, label: 'quality widget rewrote its tail' });
    await d.waitFor(`__lit.liveEnv?.pass_txt === '0 of 8'`, { timeout: 120000, label: 'quality filter recomputed' });
    await d.waitFor(`__lit.liveEnv?.thresholds_txt === 'GC at least 100%, quality at least 40'`, { timeout: 120000, label: 'threshold prose values recomputed' });
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => (c.text ?? '').includes('At the current thresholds')); return c && (__lit.proseBmp[c.id]?.key ?? null) && __lit.proseBmp[c.id].key !== ${JSON.stringify(resultSvg1 ?? '')}; })()`, { timeout: 120000, label: 'quality result rebaked' });
    const env2 = await ev(`__lit.liveEnv ?? {}`);
    const resultSvg2 = await svgOf('At the current thresholds');
    check('quality slider moves the live result', env2.pass_txt === '0 of 8' && env2.quality_failing_txt === '8 of 8' && env2.thresholds_txt === 'GC at least 100%, quality at least 40', JSON.stringify({ pass: env2.pass_txt, quality: env2.quality_failing_txt, thresholds: env2.thresholds_txt }));
    check('result prose rebakes after the quality slider', !!resultSvg2 && resultSvg2 !== resultSvg1, `${String(resultSvg1).length} → ${String(resultSvg2).length}`);

    const resultId = await cardId('At the current thresholds');
    if (resultId) await ev(`(() => { const c = __lit.cards.find((c) => c.id === '${resultId}'); if (c) __lit.centerOn(c.x + c.w / 2, c.y + 80); })()`);
    await d.frames(2);
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(new URL('../../../docs/devlog/environments-browser.png', import.meta.url), Buffer.from(shot.data, 'base64'));
    console.log('  evidence: docs/devlog/environments-browser.png');

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts|__diff\/health|pkg-lite is stale/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exit(ok ? 0 : 1);
