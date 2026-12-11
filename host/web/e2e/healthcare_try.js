// Healthcare marketplace showcase: the explorer opens on the corrected
// Washington County OH PY2027 dataset, keeps the user's Anthem plan as the
// baseline, uses adaptive-density evidence cards, and real radio input
// switches to the Wood County WV comparison set.
process.env.LIT_DEVNET_HUB ??= 'off';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1500,1050'] });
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
    await d.openPage('healthcare', { listed: true, timeout: 120000 });
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.costs && __lit.liveEnv.costs.length > 0`,
        { timeout: 90000, label: 'healthcare live env' },
    );

    const initial = JSON.parse(await ev(`JSON.stringify({
        count: __lit.liveEnv.costs.length,
        rankedCount: __lit.liveEnv.ranked_all.length,
        currentAvailable: __lit.liveEnv.current_available,
        currentRank: __lit.liveEnv.current_rank_txt,
        currentDelta: __lit.liveEnv.current_delta_txt,
        best: __lit.liveEnv.best.label,
        bestExpected: __lit.liveEnv.best.expected_total,
        bestNet: __lit.liveEnv.best.net_premium_monthly,
        janBest: __lit.liveEnv.jan_best.label,
        febBest: __lit.liveEnv.feb_best.label,
        hypothesis: __lit.liveEnv.hypothesis_txt,
        fpl: __lit.liveEnv.fpl_txt,
        benchmark: __lit.liveEnv.benchmark_txt,
        charts: [...document.querySelectorAll('.chartfig')]
            .filter(f => f.querySelector('canvas, svg')).length,
        grids: document.querySelectorAll('.datagrid').length,
    })`));
    check('page opens with the 47-plan eligible PY2027 Washington County OH set', initial.rankedCount === 47, JSON.stringify(initial));
    check('the current Ohio Anthem plan is available as the baseline', initial.currentAvailable === true, JSON.stringify(initial));
    check('the baseline comparison is exposed', initial.currentRank.includes('of') && initial.currentDelta.startsWith('$'), JSON.stringify(initial));
    check('the model names a best plan', initial.best.length > 0, initial.best);
    check('the branch winners are exposed separately', initial.janBest.length > 0 && initial.febBest.length > 0, JSON.stringify(initial));
    check('the hypothesis answer is arithmetic prose', initial.hypothesis.length > 30, initial.hypothesis);
    check('the FPL and benchmark estimates render', initial.fpl.includes('%') && initial.benchmark.startsWith('$'), JSON.stringify(initial));
    check('all three model charts render', initial.charts >= 3, `charts=${initial.charts}`);
    check('some evidence data cards render in compressed form', initial.grids < 4, `grids=${initial.grids}`);

    const incomeId = await widgetId('income');
    check('income slider widget is present', !!incomeId, `incomeId=${incomeId}`);
    await centerCard(incomeId);
    const beforeIncome = JSON.parse(await ev(`JSON.stringify({
        income: __lit.liveEnv.income,
        best: __lit.liveEnv.best.label,
        subsidy: __lit.liveEnv.best.subsidy_monthly,
    })`));
    await d.clickEl(`[data-card-id="${incomeId}"] .wgtrange`);
    await d.key('Home');
    await d.key('ArrowRight');
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.income === 20500`,
        { timeout: 30000, label: 'income slider write' },
    );
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.best && __lit.liveEnv.best.expected_total >= 0`,
        { timeout: 45000, label: 'income model recompute' },
    );
    const afterIncome = JSON.parse(await ev(`JSON.stringify({
        income: __lit.liveEnv.income,
        best: __lit.liveEnv.best.label,
        subsidy: __lit.liveEnv.best.subsidy_monthly,
        count: __lit.liveEnv.costs.length,
    })`));
    check('real slider input positions income one step above the minimum', afterIncome.income === 20500, JSON.stringify(afterIncome));
    check('income input re-runs the subsidy model', afterIncome.subsidy !== beforeIncome.subsidy, JSON.stringify({ beforeIncome, afterIncome }));
    check('the Ohio eligible plan set survives the recompute', afterIncome.count === 47, `count=${afterIncome.count}`);

    const density = JSON.parse(await ev(`JSON.stringify(Object.fromEntries(__lit.cards
        .filter(c => c.kind === 'data' && /^(healthcare_rates|healthcare_benefits|healthcare_model_plans|current_plan_user_supplied)/.test(c.text))
        .map(c => [c.text.split('\\n', 1)[0], document.querySelector('[data-card-id="' + c.id + '"] .dataview')?.dataset.densityVariant || 'missing'])))`));
    check('raw rate and benefit evidence resolve to density tokens', density.healthcare_rates === 'token' && density.healthcare_benefits === 'token', JSON.stringify(density));
    check('plan and current-baseline evidence resolve to density summaries', density.healthcare_model_plans === 'summary' && density.current_plan_user_supplied === 'summary', JSON.stringify(density));

    const geoId = await widgetId('marketplace_county');
    check('marketplace-county radio widget is present', !!geoId, `geoId=${geoId}`);
    await centerCard(geoId);
    await d.clickEl(`[data-card-id="${geoId}"] .wgtchoice:nth-of-type(2)`);
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.marketplace_county === 'Wood County WV'`,
        { timeout: 20000, label: 'county radio write' },
    );
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.ranked_all && __lit.liveEnv.ranked_all.length === 19`,
        { timeout: 60000, label: 'West Virginia plan-set recompute' },
    );
    const wv = JSON.parse(await ev(`JSON.stringify({
        county: __lit.liveEnv.marketplace_county,
        count: __lit.liveEnv.ranked_all.length,
        best: __lit.liveEnv.best.label,
        currentAvailable: __lit.liveEnv.current_available,
        currentText: __lit.liveEnv.current_txt,
    })`));
    check('real radio input switches to the 19-plan eligible Wood County WV set', wv.count === 19, JSON.stringify(wv));
    check('the Ohio baseline is honestly unavailable in West Virginia', wv.currentAvailable === false && wv.currentText.includes('not available'), JSON.stringify(wv));

    const errors = (d.consoleErrors ?? []).filter((e) =>
        !e.includes('ERR_CONNECTION_REFUSED') &&
        !e.includes('__diff/health') &&
        !e.includes('pkg-lite is stale'));
    check('no browser console errors', errors.length === 0, errors.join('\n'));
} finally {
    await d.close().catch(() => {});
    await closeVite();
}

console.log(ok ? 'healthcare e2e: ok' : 'healthcare e2e: failed');
process.exit(ok ? 0 : 1);
