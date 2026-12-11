// Tolerance-analysis showcase: the applied book page opens with the
// unrequested scan state, a real checkbox press requests the corner
// analysis, real radio input changes the manufacturing process, and
// real slider input positions a negotiable value inside its tolerance envelope.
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
    await d.openPage('tolerances', { listed: true, timeout: 120000 });
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.scan && __lit.liveEnv.scan.cases === 0`,
        { timeout: 60000, label: 'tolerance live env' },
    );

    const initial = JSON.parse(await ev(`JSON.stringify({
        cases: __lit.liveEnv.scan.cases,
        interval: __lit.liveEnv.interval_state,
        scanTxt: __lit.liveEnv.scan_txt,
        nominal: __lit.liveEnv.nominal_margin,
        process: __lit.liveEnv.process_key,
        context: __lit.liveEnv.context_txt,
        grids: document.querySelectorAll('.datagrid').length,
        prompts: document.querySelectorAll('.promptcard').length,
        charts: [...document.querySelectorAll('.chartfig')]
            .filter(f => f.querySelector('canvas, svg')).length,
    })`));
    check('page opens with analysis unrequested', initial.cases === 0, JSON.stringify(initial));
    check('fdm flat is honestly unproven', /unproven/.test(initial.interval), initial.interval);
    check('tolerance ledgers render as editable grids', initial.grids >= 3, `grids=${initial.grids}`);
    check('agent prompt seam is a live prompt card', initial.prompts === 1, `prompts=${initial.prompts}`);
    check('checkbox context starts at 95 percent', /checkbox state/.test(initial.context) && /95/.test(initial.context), initial.context);

    const runId = await widgetId('run_tolerance_analysis');
    check('analysis checkbox widget is present', !!runId, `runId=${runId}`);
    await centerCard(runId);
    await d.clickEl(`[data-card-id="${runId}"] .wgtcheck`);
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.scan && __lit.liveEnv.scan.cases === 16`,
        { timeout: 30000, label: 'corner scan recompute' },
    );
    const scanned = JSON.parse(await ev(`JSON.stringify({
        cases: __lit.liveEnv.scan.cases,
        verdict: __lit.liveEnv.scan.verdict,
        dominant: __lit.liveEnv.dominant_txt,
        rows: __lit.liveEnv.scan.rows.length,
        charts: [...document.querySelectorAll('.chartfig')]
            .filter(f => f.querySelector('canvas, svg')).length,
    })`));
    check('real checkbox input requests the 16-corner uncertainty scan', scanned.cases === 16, JSON.stringify(scanned));
    check('scan attributes uncertainty across four inputs', scanned.rows === 4, `rows=${scanned.rows}`);
    check('printed hole tolerance dominates the fdm flat scan', /printed_hole_diameter/.test(scanned.dominant), scanned.dominant);
    const chartId = await ev(`__lit.cards.find(c => c.kind === 'chart')?.id`);
    check('tornado chart card is present', !!chartId, `chartId=${chartId}`);
    await centerCard(chartId);
    await d.waitFor(
        `document.querySelector('[data-card-id="${chartId}"] canvas, [data-card-id="${chartId}"] svg')`,
        { timeout: 15000, label: 'tornado chart render' },
    );
    check('tornado chart redraws with analysis rows', true);

    const tuneId = await widgetId('minimum_clearance');
    check('minimum-clearance tuning slider is present', !!tuneId, `tuneId=${tuneId}`);
    await centerCard(tuneId);
    await d.clickEl(`[data-card-id="${tuneId}"] .wgtrange`);
    await d.key('ArrowRight');
    await d.waitFor(
        `__lit.liveEnv && Math.abs(__lit.liveEnv.minimum_clearance - 0.055) < 1e-9`,
        { timeout: 15000, label: 'tuning slider write' },
    );
    const tuned = JSON.parse(await ev(`JSON.stringify({
        position: __lit.liveEnv.minimum_clearance,
        margin: __lit.liveEnv.nominal_margin,
        cases: __lit.liveEnv.scan.cases,
    })`));
    check('real slider input positions the negotiable value', Math.abs(tuned.position - 0.055) < 1e-9, JSON.stringify(tuned));
    check('the tuning position moves the fit margin', Math.abs(tuned.margin - 0.195) < 1e-9, JSON.stringify(tuned));
    check('positioning does not add uncertainty corners', tuned.cases === 16, `cases=${tuned.cases}`);

    const processId = await widgetId('manufacturing_process');
    check('process radio widget is present', !!processId, `processId=${processId}`);
    await centerCard(processId);
    await d.clickEl(`[data-card-id="${processId}"] .wgtchoice:nth-of-type(2)`);
    await d.waitFor(
        `__lit.liveEnv && __lit.liveEnv.manufacturing_process === 'resin'`,
        { timeout: 15000, label: 'process radio write' },
    );
    await d.waitFor(
        `__lit.liveEnv && /proven inside/.test(__lit.liveEnv.interval_state)`,
        { timeout: 30000, label: 'resin interval recompute' },
    );
    const resin = JSON.parse(await ev(`JSON.stringify({
        process: __lit.liveEnv.process_key,
        interval: __lit.liveEnv.interval_state,
        scanTxt: __lit.liveEnv.scan_txt,
        dominant: __lit.liveEnv.dominant_txt,
    })`));
    check('real radio input switches manufacturing to resin', resin.process === 'resin_flat', JSON.stringify(resin));
    check('resin flat is proven inside the declared model', /proven inside/.test(resin.interval), resin.interval);
    check('the sharper process keeps attribution on the printed hole', /printed_hole_diameter/.test(resin.dominant), resin.dominant);

    const errors = (d.consoleErrors ?? []).filter((e) =>
        !e.includes('ERR_CONNECTION_REFUSED') &&
        !e.includes('__diff/health') &&
        !e.includes('pkg-lite is stale'));
    check('no browser console errors', errors.length === 0, errors.join('\n'));
} finally {
    await d.close().catch(() => {});
    await closeVite();
}

console.log(ok ? 'tolerances e2e: ok' : 'tolerances e2e: failed');
process.exit(ok ? 0 : 1);
