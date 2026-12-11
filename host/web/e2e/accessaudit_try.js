// The access audit end to end: a real keyboard command opens the sheet
// on a live synced page; the sheet reports the roster-enforced private
// state, then the public floor after the eye's access changes, and the
// host-activity numbers it can honestly measure.
//
//     node e2e/accessaudit_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';

const net = await startNet();
const [A] = await net.browsers(1);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const N = (expr) => `__lit.network()${expr}`;
const js = JSON.stringify;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const panelText = `document.querySelector('[data-testid="access-audit"]')?.textContent ?? ''`;
const panelHas = (a, b) => `(() => { const t = ${panelText}; return t.includes(${JSON.stringify(a)}) && t.includes(${JSON.stringify(b)}); })()`;

try {
    await A.boot(net.url);
    await until(A, N('.connected'), 'linked to the host', 120000);
    await A.eval(N(`.create('auditalice')`), true);
    const err = await A.eval(N(`.claim('auditalice')`), true);
    if (err) throw new Error(`claim auditalice: ${err}`);

    await A.openPage('access-audit-room');
    await A.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn audit_probe() { 1 }'); __lit.syncCards()`, true);
    const local = await A.eval('__lit.doc.id');
    await until(A, `!!${N(`.rosterOf(${js(local)})`)}`, 'the page gets a roster', 90000);
    const roster = await A.eval(N(`.rosterOf(${js(local)})`));
    ok('a fresh page is private on the wire', (await A.eval(N(`.view(${js(roster)})?.access`))) === 'none');

    // Real input: SPC, type the command's words, Enter. No synthetic
    // click or direct panel-state write.
    await A.key(' ');
    await until(A, `document.activeElement === document.querySelector('.cmdmenu input')`, 'the command menu opens', 10000);
    await A.typeKeys('access audit');
    await until(A, `[...document.querySelectorAll('.cmdrow')].some((r) => r.textContent.includes('access audit'))`, 'the audit command is found', 10000);
    await A.key('Enter');
    await until(A, `!!document.querySelector('[data-testid="access-audit"]')`, 'the audit sheet opens', 15000);
    await until(A, `${panelText}.includes('direct roster member')`, 'the roster row renders', 30000);
    let text = await A.eval(panelText);
    ok('the audit names this device’s person as a direct member', text.includes('you') && text.includes('direct roster member'));
    ok('a private page says there is no public floor', text.includes('no public floor'), text.slice(0, 300));
    ok('the audit prints unknowns instead of inventing a reader log', text.includes('no user-facing per-reader access log'));
    await until(A, `${panelText}.includes('session-local evidence')`, 'host activity renders', 10000);
    text = await A.eval(panelText);
    ok('host activity is present and scoped honestly', text.includes('Host activity this client can measure') && text.includes('session-local evidence'), text.slice(-500));

    // Flip the real access op, not the panel. The next five-second poll
    // must report the public floor as a wire fact.
    await A.eval(N(`.access('read')`), true);
    await until(A, N(`.view(${js(roster)})?.access === 'read'`), 'the roster opens read', 30000);
    await until(A, panelHas('public floor', 'anyone who reaches this roster'), 'the public floor row renders', 10000);
    text = await A.eval(panelText);
    ok('public read is reported as a capability chain', text.includes('The roster carries the page key in clear'));
    ok('the audit still distinguishes discovery from permission', text.includes('Discovery still happens'));

    // Close with a real press on the sheet's close control.
    await A.clickQuery(`[...document.querySelectorAll('[data-testid="access-audit"] button')].find((b) => b.textContent.trim() === '✕')`);
    await until(A, `!document.querySelector('[data-testid="access-audit"]')`, 'the sheet closes', 10000);
    ok('the sheet closes from real input', true);
    await elapse(200, 'settle');
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await net.stop();
    process.exit(fails ? 1 : 0);
}
