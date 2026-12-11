// The Fortnite update-economics memo, driven with real input: its
// widgets seed the model, the checks pass, the charts render, prose
// holes bake as live values, and moving the update-size and drive-size
// sliders rewrites the answer in the browser.
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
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
    await d.openPage('fortnite-updates', { listed: true, timeout: 120000 });

    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 15`, { timeout: 120000, label: 'fortnite checks ran' });
    const rep = JSON.parse(await ev(`JSON.stringify(__lit.report ?? {})`));
    const failed = (rep.results ?? []).filter((r) => !r.ok);
    check('the page compiles', !rep.compileError, String(rep.compileError ?? '').slice(0, 300));
    check('every model check passes', (rep.results ?? []).length >= 15 && failed.length === 0, JSON.stringify(failed).slice(0, 400));

    await d.waitFor(`[...document.querySelectorAll('.card .chartview .chartfig')].filter((f) => (f.querySelector('svg, canvas')?.getBoundingClientRect().height ?? 0) > 40).length === 3`, { timeout: 120000, label: 'three charts rendered' });
    await d.waitFor(`__lit.cards.filter((c) => c.kind === 'prose' && !c.hidden).every((c) => !!__lit.proseBmp?.[c.id])`, { timeout: 120000, label: 'prose baked' });
    const counts = await ev(`(() => ({
        widgets: __lit.cards.filter((c) => c.kind === 'widget').length,
        charts: [...document.querySelectorAll('.card .chartview .chartfig')].map((f) => f.querySelector('svg, canvas')?.getBoundingClientRect().height ?? 0),
        prose: __lit.cards.filter((c) => c.kind === 'prose' && !c.hidden).length,
        baked: __lit.cards.filter((c) => c.kind === 'prose' && !c.hidden && !!__lit.proseBmp?.[c.id]).length,
        proseErrs: Object.values(__lit.proseErr ?? {}).filter(Boolean).length,
    }))()`);
    check('eight live controls are on the page', counts.widgets === 8, String(counts.widgets));
    check('three sensitivity charts render', counts.charts.length === 3 && counts.charts.every((h) => h > 40), JSON.stringify(counts.charts));
    check('every prose card typesets', counts.prose > 0 && counts.baked === counts.prose, `${counts.baked}/${counts.prose}`);
    check('no prose diagnostic', counts.proseErrs === 0, String(counts.proseErrs));

    const env0 = await ev(`__lit.liveEnv ?? {}`);
    check('side-A live values reach the page env', /min$/.test(env0.median_delay_txt ?? '') && /%$/.test(env0.finish_txt ?? '') && /^\$/.test(env0.friction_cost_txt ?? ''), JSON.stringify({ delay: env0.median_delay_txt, finish: env0.finish_txt, cost: env0.friction_cost_txt }));
    check('side-B live values reach the page env', (env0.capacity_txt ?? '').includes('without') && (env0.excluded_txt ?? '').includes('titles') && /^\$/.test(env0.moat_gain_txt ?? ''), JSON.stringify({ cap: env0.capacity_txt, excluded: env0.excluded_txt, gain: env0.moat_gain_txt }));
    check('default verdict is live', env0.verdict_txt === 'moat ahead' && env0.cross_now_txt === 'friction first wins at 30 GB', JSON.stringify({ verdict: env0.verdict_txt, cross: env0.cross_now_txt }));
    const verdictSvg0 = await svgOf('At the current settings the verdict is');
    const moatSvg0 = await svgOf('At the current settings the mean drive holds');
    check('live-value prose cards have bake keys', !!verdictSvg0 && !!moatSvg0, `${!!verdictSvg0}/${!!moatSvg0}`);

    // Move update_gb to the incident end with a real click + real keys.
    const upd = await ev(`(__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('update_gb\\n')) ?? {}).id`);
    check('update control found', !!upd, String(upd));
    await show(upd);
    await d.clickEl(`[data-card-id="${upd}"] .wgt input[type=range]`);
    await d.key('End');
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${upd}')?.text ?? '').includes('= 100')`, { timeout: 30000, label: 'update widget rewrote its tail' });
    await d.waitFor(`__lit.liveEnv?.verdict_txt === 'friction ahead'`, { timeout: 120000, label: 'friction verdict recomputed' });
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => (c.text ?? '').includes('At the current settings the verdict is')); return c && (__lit.proseBmp[c.id]?.key ?? null) && __lit.proseBmp[c.id].key !== ${JSON.stringify(verdictSvg0 ?? '')}; })()`, { timeout: 120000, label: 'friction verdict rebaked' });
    const env1 = await ev(`__lit.liveEnv ?? {}`);
    const verdictSvg1 = await svgOf('At the current settings the verdict is');
    check('update slider moves the live verdict', env1.verdict_txt === 'friction ahead', JSON.stringify({ verdict: env1.verdict_txt, cost: env1.friction_cost_txt, gain: env1.moat_gain_txt }));
    check('verdict prose rebakes after the slider', !!verdictSvg1 && verdictSvg1 !== verdictSvg0, `${String(verdictSvg0).length} → ${String(verdictSvg1).length}`);

    // Move the drive size with real input too; the exclusion capacity
    // sentence must change even when the rounded dollar total does not.
    const drv = await ev(`(__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('drive_gb\\n')) ?? {}).id`);
    check('drive control found', !!drv, String(drv));
    const cap0 = await ev(`__lit.liveEnv?.capacity_txt ?? null`);
    await show(drv);
    await d.clickEl(`[data-card-id="${drv}"] .wgt input[type=range]`);
    await d.key('End');
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${drv}')?.text ?? '').includes('= 1000')`, { timeout: 30000, label: 'drive widget rewrote its tail' });
    await d.waitFor(`(__lit.liveEnv?.capacity_txt ?? null) !== ${JSON.stringify(cap0)}`, { timeout: 120000, label: 'drive arithmetic recomputed' });
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => (c.text ?? '').includes('At the current settings the mean drive holds')); return c && (__lit.proseBmp[c.id]?.key ?? null) && __lit.proseBmp[c.id].key !== ${JSON.stringify(moatSvg0 ?? '')}; })()`, { timeout: 120000, label: 'drive sensitivity rebaked' });
    const cap1 = await ev(`__lit.liveEnv?.capacity_txt ?? null`);
    const moatSvg1 = await svgOf('At the current settings the mean drive holds');
    check('drive slider moves the exclusion arithmetic', !!cap1 && cap1 !== cap0, `${cap0} → ${cap1}`);
    check('exclusion prose rebakes after the slider', !!moatSvg1 && moatSvg1 !== moatSvg0, `${String(moatSvg0).length} → ${String(moatSvg1).length}`);

    await ev(`window.scrollTo(0, 0)`);
    await new Promise((r) => setTimeout(r, 500));
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(new URL('../../../docs/devlog/fortnite-updates-browser.png', import.meta.url), Buffer.from(shot.data, 'base64'));
    console.log('  evidence: docs/devlog/fortnite-updates-browser.png');

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts|__diff\/health|pkg-lite is stale/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exit(ok ? 0 : 1);
