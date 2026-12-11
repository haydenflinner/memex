// Coverage gutter marks mean "of the checks". A page without a single
// `check`/`#[test]` has nothing to be covered against, so its gutters
// stay bare even when the verify hunt executes lines. The phases run
// positive-first on purpose: the hunt's explore is one monolithic call
// on the shared sweep worker, and a check-coverage measurement queued
// behind it can outwait any test timeout, so the check phase runs
// before the hunt is armed and the bare-gutter proof after it.
//
// The source is deliberately short: a probe card stays small, and a
// small editor does not render every line, so every line the assertions
// read must sit inside the first few. `dbl`'s body is line 5 — the
// check executes it, the hunt never calls it, so it is the line both
// evidence kinds mark.
// r[verify app.coverage.gate]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const GAME_SRC = `use game;
fn init() -> int { 0 }
fn tick(w, i) -> int { w + 1 }
fn draw(w) {}
fn dbl(n: int) -> int { n * 2 }
check dbl(3) == 6
`;

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const covDots = () => ev(`document.querySelectorAll('.cm-covdot').length`);
const bareNow = `(() => ({
    dots: document.querySelectorAll('.cm-covdot').length,
    none: document.querySelectorAll('.cm-cov-none').length,
    partial: document.querySelectorAll('.cm-cov-partial').length,
    tint: document.querySelectorAll('.cm-covline-partial').length,
}))()`;
/// Coverage evidence inside the sweep host, report lines on any view.
/// The gate's control: proof the hunt did execute and measure lines
/// while the gutter stayed bare.
const evidence = `(() => {
    let n = 0;
    for (const v of __lit.sweep)
        n += (v.fz?.report?.lines?.length ?? 0) + (v.cov?.report?.lines?.length ?? 0);
    return n;
})()`;
try {
    await d.boot(BASE, { bundle: true });
    await d.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const page = `covgate-${Date.now() % 100000}`;
    await ev(`__lit.agentOp('goto', { page: '${page}', create: true })`);
    await d.waitFor(`__lit.doc && __lit.doc.name() === '${page}'`, { timeout: 20000, label: 'fresh page' });

    const setup = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const code = __lit.doc.addCard(300, 60, 520, 'code', ${JSON.stringify(GAME_SRC)});
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        __lit.cmView(code);
        return { code };
    })()`);
    check('test card created', !!setup?.code, JSON.stringify(setup));

    // A page with a check: the marks appear as they do now.
    const appeared = await d.waitFor(`document.querySelectorAll('.cm-covdot').length > 0`, { timeout: 120000, label: 'coverage marks appear with a check' }).catch(() => false);
    check('coverage marks appear with a check', !!appeared, `dots ${await covDots()}`);

    // Arm the verify hunt. The gate stays open while the check lives:
    // the hunt's evidence marks `dbl`'s line uncovered (no hunt input
    // calls it), and that line is inside the small editor's rendered
    // range, so the dots stay.
    await ev(`document.querySelector('button[title^="verify"]')?.click()`);
    await d.waitFor(`${evidence} > 0`, { timeout: 180000, label: 'hunt holds coverage evidence' })
        .catch(async () => check('hunt holds coverage evidence', false, `evidence ${await ev(evidence)}, status ${await ev(`document.querySelector('.status')?.textContent`)}`));
    const ev0 = await ev(evidence);
    check('hunt holds coverage evidence', ev0 > 0, `evidence ${ev0}`);
    // The evidence handover (check-coverage out, hunt report in) can
    // pass through an empty render, so read the dots once the hunt
    // report has had a few frames to paint.
    const stayed = await d.waitFor(`document.querySelectorAll('.cm-covdot').length > 0`, { timeout: 30000, label: 'marks stay while the check lives' }).catch(() => false);
    check('marks stay while the check lives', !!stayed, `dots ${await covDots()}`);

    // Removing the last check closes the gate, hunt evidence
    // notwithstanding. The edit restarts the hunt, its fresh evidence
    // is the stronger control: wait for it, then read the gutter.
    await ev(`(() => {
        const v = __lit.cmView('${setup.code}');
        const t = v.state.doc.toString();
        const at = t.indexOf('check dbl(3)');
        v.dispatch({ changes: { from: at, to: t.length } });
    })()`);
    await ev(`__lit.kick()`);
    const cleared = await d.waitFor(`document.querySelectorAll('.cm-covdot').length === 0`, { timeout: 30000, label: 'marks clear with the last check' }).catch(() => false);
    check('marks clear with the last check', !!cleared, `dots ${await covDots()}, evidence ${await ev(evidence)}`);
    await d.waitFor(`${evidence} > 0`, { timeout: 180000, label: 'fresh evidence after the edit' })
        .catch(async () => check('fresh evidence after the edit', false, `evidence ${await ev(evidence)}`));
    const ev1 = await ev(evidence);
    check('fresh evidence after the edit', ev1 > 0, `evidence ${ev1}`);
    // Evidence in hand, the gutter must still be bare: no check, no
    // marks. A few frames of slack for the render pass behind onchange.
    await d.frames(4);
    const bare = await ev(bareNow);
    check('no coverage marks without checks', bare?.dots === 0 && bare?.none === 0 && bare?.partial === 0 && bare?.tint === 0, JSON.stringify(bare));

    const errs = (d.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347|__diff\/health/i.test(e));
    check('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 5).join(' | ')}`);
    ok = false;
}
await ev(`localStorage.setItem('lit:verify', 'off')`).catch(() => {});
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
