// Live evaluation UX: typing in a code card runs the page's top-level
// statements on the edit debounce, no play button. Covers:
//   - `print(42)` ghosts `→ 42` at the call's line
//   - a top-level `panic` lands an amber `⚠ …` warn ghost at its line
//   - a unit mismatch names the written unit (`length (ft)`, not `m`)
//   - the ⚠ chip is a tappable pin for the full diagnostic (touch path)
//   - `check` lines re-run on edit on a plain page (no livechecks flag)
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
// Headless defaults to a ~756×413 window. Cards placed low on the canvas
// render chips outside the viewport and clicks there never land.
const d = await Driver.launch({ args: ['--window-size=1280,960'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

// agentOp write splices the text AND fires the debounced live pass, the
// same path a keystroke takes (raw doc.spliceCard skips it).
try {
    await d.boot(BASE);
    await d.openPage('zz-liveeval');

    const ins = await ev(
        `__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'code', text: 'print(42);', x: 80, y: 400 })`,
    );
    const id = ins.id;
    await d.waitFor(`!!__lit.cmView('${id}')`, { timeout: 10000 });
    await ev(`__lit.mode = 'edit'`);
    await ev(`__lit.cmView('${id}').focus()`);

    const write = (text) =>
        ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: '${id}', text: ${JSON.stringify(text)} })`);

    // --- top-level print ghosts, no play
    await d.waitFor(
        `__lit.cmView('${id}').dom.querySelector('.cm-printval')?.textContent.includes('42')`,
        { timeout: 40000, label: 'top-level print ghost' },
    );
    check('top-level print(42) ghosts → 42', true);

    // --- top-level runtime fault ghosts amber at its line
    await write(`let x = 1;\npanic("boom");`);
    await d.waitFor(
        `__lit.cmView('${id}').dom.querySelector('.cm-warnval')?.textContent.includes('boom')`,
        { timeout: 40000, label: 'runtime fault ghost' },
    );
    check('top-level panic lands a warn ghost', true);

    // --- unit mismatch names the written unit. Query the chip at the
    // document level, `cmView` can hand back a stale editor after writes.
    await write(`2px + 5ft;`);
    await d.waitFor(`!!document.querySelector('.cm-errval')`, {
        timeout: 40000,
        label: 'err chip',
    });
    const chip = await ev(
        `document.querySelector('.cm-errval')?.textContent ?? ''`,
    );
    check('err chip says length (ft), not (m)', chip.includes('length (ft)'), chip);
    check('err chip still names pixels', chip.includes('pixels (px)'), chip);

    // --- the ⚠ chip taps open the pinned diagnostic, in-flow
    await d.clickQuery(`document.querySelector('.cm-errval')`);
    check('tap chip pins the diagnostic', await eventually(async () => !!(await ev(`!!document.querySelector('.cm-pinblock-err')`))));
    const tipText = await ev(`document.querySelector('.cm-pinblock-err')?.textContent ?? ''`);
    check('pinned tip carries the unit names', tipText.includes('(ft)'), tipText.slice(0, 140));
    await d.clickQuery(`document.querySelector('.cm-errval')`);
    check('tap chip again unpins', await eventually(async () => !(await ev(`!!document.querySelector('.cm-pinblock-err')`))));

    // --- checks re-run on edit on a plain page (no livechecks flag)
    await write(`fn double(x: int) -> int { x + x }\ncheck double(3) == 7`);
    await d.waitFor(`(__lit.report?.results ?? []).some(r => !r.ok)`, {
        timeout: 40000,
        label: 'failing check reports on edit',
    });
    check('failing check reports without pressing ▶', true);
    await write(`fn double(x: int) -> int { x + x }\ncheck double(3) == 6`);
    await d.waitFor(
        `(__lit.report?.results ?? []).length > 0 && (__lit.report?.results ?? []).every(r => r.ok)`,
        { timeout: 40000, label: 'check re-runs green' },
    );
    check('fixed check re-runs to green', true);
} catch (e) {
    console.log('  FAIL', e.message);
    console.log('  status:', await ev(`__lit.status`));
    console.log('  report:', JSON.stringify(await ev(`__lit.report ?? null`)).slice(0, 400));
    console.log('  chips:', JSON.stringify(await ev(`[...document.querySelectorAll('.cm-errval')].map(e=>e.textContent)`)));
    console.log('  cardtext:', JSON.stringify(await ev(`__lit.doc.cards().map(c => [c.kind, c.text])`)));
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
