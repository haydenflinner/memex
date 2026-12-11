// Life-model showcase: the private financial-weather workbench opens
// with its ledgers, charts, trust-tier review gate, tolerance scan and
// event-market arithmetic. Real widget input recomputes the seeded
// Monte Carlo rather than merely changing a label.
process.env.LIT_DEVNET_HUB ??= 'off';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1400,1000'] });
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const widgetId = async (name) => await ev(
    `__lit.cards.find(c => c.kind === 'widget' && c.text.startsWith('${name}\\n'))?.id`,
);
const centerCard = async (id) => {
    await ev(`(() => {
        const c = __lit.cards.find((c) => c.id === '${id}');
        if (c) __lit.centerOn(c.x + c.w / 2, c.y + 40);
    })()`);
    await new Promise((r) => setTimeout(r, 350));
};

try {
    await d.boot(BASE, { bundle: true });
    await d.openPage('lifemodel', { listed: true, timeout: 120000 });
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.focus && __lit.liveEnv.focus.runs === 60`,
        { timeout: 90000, label: 'life model live env' },
    );

    const initial = JSON.parse(await ev(`JSON.stringify({
        focus: __lit.liveEnv.focus.path,
        runs: __lit.liveEnv.focus.runs,
        p10: __lit.liveEnv.focus.p10_final,
        p50: __lit.liveEnv.focus.p50_final,
        p90: __lit.liveEnv.focus.p90_final,
        ruin: __lit.liveEnv.focus.ruin_count,
        boldPoints: __lit.liveEnv.bold_sweep.points.length,
        scanCases: __lit.liveEnv.scan.cases,
        spend: __lit.liveEnv.spend_input_txt,
        txLeak: __lit.liveEnv.tx_leak_txt,
        eventCost: __lit.liveEnv.event_cost_txt,
        eventMean: __lit.liveEnv.event_mean_txt,
        grids: document.querySelectorAll('.datagrid').length,
        prompts: document.querySelectorAll('.promptcard').length,
        tables: document.querySelectorAll('table').length,
        charts: [...document.querySelectorAll('.chartfig')]
            .filter(f => f.querySelector('canvas, svg')).length,
        chartErrs: [...document.querySelectorAll('.charterr')]
            .map(e => e.textContent),
    })`));
    check('focus Monte Carlo reaches the live env', initial.focus === 'steady-local' && initial.runs === 60, JSON.stringify(initial));
    check('terminal outcome is a distribution', initial.p10 < initial.p50 && initial.p50 < initial.p90, JSON.stringify(initial));
    check('boldness sweep has five allocation levels', initial.boldPoints === 5, `points=${initial.boldPoints}`);
    check('tolerance scan starts unrequested', initial.scanCases === 0, `cases=${initial.scanCases}`);
    check('review gate starts closed', /until review passes/.test(initial.spend), initial.spend);
    check('anonymized table drops identifiers', /no raw description/.test(initial.txLeak), initial.txLeak);
    check('event market cost arithmetic reaches prose', /probability points/.test(initial.eventCost), initial.eventCost);
    check('editable ledgers render as grids', initial.grids >= 8, `grids=${initial.grids}`);
    check('trust-tier advisor seam is a prompt card', initial.prompts === 1, `prompts=${initial.prompts}`);
    check('typeset comparison and anonymization tables render', initial.tables >= 2, `tables=${initial.tables}`);
    check('all six model charts draw', initial.charts >= 6, `charts=${initial.charts}`);
    check('no chart errors', initial.chartErrs.length === 0, JSON.stringify(initial.chartErrs));

    const reviewId = await widgetId('anonymization_reviewed');
    check('review-gate checkbox is present', !!reviewId, `reviewId=${reviewId}`);
    await centerCard(reviewId);
    await d.clickEl(`[data-card-id="${reviewId}"] .wgtcheck`);
    await d.waitFor(
        `__lit.liveEnv && /reviewed cashflow/.test(__lit.liveEnv.spend_input_txt)`,
        { timeout: 30000, label: 'review gate recompute' },
    );
    const reviewed = JSON.parse(await ev(`JSON.stringify({
        spend: __lit.liveEnv.spend_input_txt,
        reviewed: __lit.liveEnv.anonymization_reviewed,
        expense: __lit.liveEnv.tx_summary.expense_month,
        p50: __lit.liveEnv.focus.p50_final,
    })`));
    check('real checkbox input passes the review gate', reviewed.reviewed === true, JSON.stringify(reviewed));
    check('anonymous cashflow plugs into core spend', /2320/.test(reviewed.spend), reviewed.spend);
    check('rule-tier expense estimate is inspectable', Math.abs(reviewed.expense - 2320) < 0.001, `expense=${reviewed.expense}`);

    const scanId = await widgetId('run_tolerance_scan');
    check('tolerance scan checkbox is present', !!scanId, `scanId=${scanId}`);
    await centerCard(scanId);
    await d.clickEl(`[data-card-id="${scanId}"] .wgtcheck`);
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.scan && __lit.liveEnv.scan.cases === 16`,
        { timeout: 30000, label: 'tolerance scan recompute' },
    );
    const scan = JSON.parse(await ev(`JSON.stringify({
        cases: __lit.liveEnv.scan.cases,
        rows: __lit.liveEnv.scan.rows.length,
        verdict: __lit.liveEnv.scan.verdict,
        dominant: __lit.liveEnv.dominant_txt,
    })`));
    check('real checkbox input runs the 16-corner scan', scan.cases === 16, JSON.stringify(scan));
    check('scan attributes four uncertain inputs', scan.rows === 4, `rows=${scan.rows}`);
    check('scan names a dominant contributor', scan.dominant.length > 0 && !/no attribution/.test(scan.dominant), scan.dominant);

    const boldId = await widgetId('boldness_pct');
    check('boldness slider is present', !!boldId, `boldId=${boldId}`);
    const before = JSON.parse(await ev(`JSON.stringify({
        bold: __lit.liveEnv.boldness_pct,
        p50: __lit.liveEnv.focus.p50_final,
        p90: __lit.liveEnv.focus.p90_final,
    })`));
    await centerCard(boldId);
    await d.clickEl(`[data-card-id="${boldId}"] .wgtrange`);
    await d.key('End');
    await d.waitFor(
        `__lit.liveEnv && +__lit.liveEnv.boldness_pct === 100`,
        { timeout: 20000, label: 'boldness slider write' },
    );
    await d.waitFor(
        `__lit.liveEnv && Math.abs(__lit.liveEnv.focus.p90_final - (${before.p90})) > 0.001`,
        { timeout: 30000, label: 'boldness recompute' },
    );
    const after = JSON.parse(await ev(`JSON.stringify({
        bold: __lit.liveEnv.boldness_pct,
        p50: __lit.liveEnv.focus.p50_final,
        p90: __lit.liveEnv.focus.p90_final,
        ruin: __lit.liveEnv.focus.ruin_count,
    })`));
    check('real slider input moves boldness to 100 percent', +after.bold === 100, JSON.stringify(after));
    check('the risky tail recomputes', after.p90 !== before.p90, `${before.p90} -> ${after.p90}`);

    const pathId = await widgetId('focus_path');
    check('focus-path radio widget is present', !!pathId, `pathId=${pathId}`);
    await centerCard(pathId);
    await d.clickEl(`[data-card-id="${pathId}"] .wgtchoice:nth-of-type(4)`);
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.focus_path === 'bold-venture'`,
        { timeout: 20000, label: 'focus path radio write' },
    );
    const venture = JSON.parse(await ev(`JSON.stringify({
        focusPath: __lit.liveEnv.focus_path,
        sweepPath: __lit.liveEnv.focus.path,
        p10: __lit.liveEnv.focus.p10_final,
        p90: __lit.liveEnv.focus.p90_final,
    })`));
    check('real radio input selects the venture path', venture.focusPath === 'bold-venture' && venture.sweepPath === 'bold-venture', JSON.stringify(venture));
    check('the venture path also reports a distribution', venture.p10 < venture.p90, JSON.stringify(venture));

    const errors = (d.consoleErrors ?? []).filter((e) =>
        !e.includes('ERR_CONNECTION_REFUSED') &&
        !e.includes('__diff/health') &&
        !e.includes('pkg-lite is stale'));
    check('no browser console errors', errors.length === 0, errors.join('\n'));
} finally {
    await d.close().catch(() => {});
    await closeVite();
}

console.log(ok ? 'lifemodel e2e: ok' : 'lifemodel e2e: failed');
process.exit(ok ? 0 : 1);
