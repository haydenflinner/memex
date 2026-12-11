// The concept pages (src/concepts.ts): each opens, compiles, passes
// every check, and answers its interactions with real input. A livelit
// press rewrites its `let`, a radio, slider, dropdown or text box
// rewrites its widget card, and the page's values follow.
//
//   LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/concepts_try.js
//
// No spec verify markers: the pages run models of the thin batch, the
// witness reader and the capability gate. The real code is checked by
// tools/witness-concept.test.mjs and caps.rs's
// concept_page_ledger_answers_like_the_page.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';
import { writeFileSync } from 'node:fs';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const d = await Driver.launch({ args: ['--window-size=1440,1100'] });
const ev = (expression) => d.eval(expression, true);
let failed = 0;
const check = (name, passed, detail = '') => {
    console.log(`  ${passed ? 'ok' : 'FAIL'} ${name}${passed ? '' : `: ${detail}`}`);
    if (!passed) failed++;
};
const env = (name) => ev(`(() => { const v = __lit.liveEnv?.[${JSON.stringify(name)}]; return v === undefined ? null : JSON.parse(JSON.stringify(v)); })()`);
/// A quantity reads back as a number or as {value, unit}-ish; take the number.
const num = (v) => (typeof v === 'number' ? v : typeof v === 'object' && v ? Number(v.value ?? v.v ?? v.n ?? NaN) : Number(v));
const waitEnv = (expr, label, timeout = 60000) => d.waitFor(`(() => { const e = __lit.liveEnv ?? {}; return ${expr}; })()`, { timeout, label });

/// Bring an element on the canvas into the middle of the window with
/// wheel pans, the way a reader scrolls, then press it.
const focus = async (selector) => {
    for (let i = 0; i < 8; i++) {
        const r = await ev(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: innerWidth, h: innerHeight }; })()`);
        if (!r) throw new Error(`no element ${selector}`);
        const dx = r.x < 40 || r.x > r.w - 40 ? r.x - r.w / 2 : 0;
        const dy = r.y < 170 || r.y > r.h - 60 ? r.y - r.h / 2 : 0;
        if (!dx && !dy) return;
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: r.w - 25, y: r.h / 2, deltaX: dx, deltaY: dy, button: 'none', buttons: 0 });
        await d.frames(3);
    }
};
const press = async (selector) => {
    await focus(selector);
    await d.clickEl(selector);
};
const poke = (on) => press(`.vizpoke[title=${JSON.stringify(on)}]`);
/// The widget card bound to `name`, centred.
const widget = async (name) => {
    const id = await ev(`__lit.cards.find(c => c.kind === 'widget' && c.text.startsWith(${JSON.stringify(name + '\n')}))?.id`);
    if (!id) throw new Error(`no widget ${name}`);
    await ev(`__lit.centerCard(${JSON.stringify(id)})`);
    await d.frames(3);
    return `[data-card-id="${id}"]`;
};
const radio = async (name, option) => {
    const card = await widget(name);
    await d.clickQuery(`[...document.querySelectorAll(${JSON.stringify(card + ' label.wgtchoice')})].find(l => l.textContent.trim() === ${JSON.stringify(option)})`);
};
/// A dropdown: focus the select, then type the option's name. Typeahead
/// picks it without opening the popup (arrow keys open the native popup
/// on macOS, where a press cannot reach it).
const choose = async (name, option) => {
    const card = await widget(name);
    const sel = `${card} select.wgtin`;
    await ev(`document.querySelector(${JSON.stringify(sel)}).focus()`);
    await d.typeKeys(option, { cps: 30 });
};
/// A slider: a click focuses it (and jumps the thumb), then keys set
/// the value from a known end.
const slider = async (name, keys) => {
    const card = await widget(name);
    await d.clickEl(`${card} input[type=range]`);
    for (const k of keys) await d.key(k);
};
const codeText = (needle) => ev(`(__lit.cards.find(c => c.text.includes(${JSON.stringify(needle)}))?.text ?? '')`);

async function open(name, minChecks) {
    await d.openPage(name, { listed: true, timeout: 120000 });
    await ev('__lit.runChecks()');
    await d.waitFor(`__lit.report && (__lit.report.compileError || (__lit.report.results ?? []).length >= ${minChecks})`, { timeout: 180000, label: `${name} checks` });
    const rep = await ev(`({ error: __lit.report.compileError, n: (__lit.report.results ?? []).length, bad: (__lit.report.results ?? []).filter(r => !r.ok).map(r => r.name ?? r.label ?? '?') })`);
    check(`${name}: compiles and all ${rep.n} checks pass`, !rep.error && rep.n >= minChecks && !rep.bad.length, JSON.stringify(rep).slice(0, 600));
}

const shots = process.env.CONCEPTS_SHOTS;
const shot = async (file) => {
    if (!shots) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${shots}/${file}`, Buffer.from(s.data, 'base64'));
};

try {
    await d.boot(BASE);
    await d.waitForBundle({ names: ['parts/concept-axes', 'parts/concept-durable', 'parts/concept-witness', 'parts/concept-caps', 'parts/devlog-concepts-2026-12-04'], timeout: 240000 });

    // ——— durable: crash anywhere ———
    await open('parts/concept-durable', 11);
    await waitEnv(`e.replayed !== undefined`, 'durable values');
    check('durable: the default crash after write 3 replays 3', num(await env('replayed')) === 3, JSON.stringify(await env('replayed')));
    await d.waitFor(`document.querySelector('.vizpoke[title="w1"]')`, { timeout: 60000, label: 'crash picker' });
    await poke('w1');
    await waitEnv(`Number(e.replayed) === 1`, 'crash after write 1');
    check('durable: a press on write 1 rewrites the let', /at = 1\b/.test(await codeText('let crash = Crash')), (await codeText('let crash = Crash')).slice(0, 120));
    check('durable: keyed, a crash after write 1 leaves no second copy', num(await env('extra')) === 0);
    await poke('key');
    await waitEnv(`Number(e.extra) > 0`, 'unkeyed duplicates');
    check('durable: clearing the key duplicates the card that landed', num(await env('extra')) === 1 && /keyed = false/.test(await codeText('let crash = Crash')));
    await shot('durable-unkeyed.png');
    await poke('key');
    await poke('edit');
    await poke('none');
    await waitEnv(`String(e.refused).includes('changed since key')`, 'drift refusal');
    check('durable: an edit under an old key is refused by name', String(await env('refused')).startsWith('op 4 (write) changed since key'));
    await radio('design', 'intent only');
    await waitEnv(`e.status === 'twice'`, 'intent only prints twice');
    check('durable: "intent only", dying after the print, prints twice', (await env('prints')) === 2);
    await radio('design', 'intent + mark');
    await waitEnv(`e.status === 'in doubt'`, 'marked crossing is in doubt');
    check('durable: "intent + mark" shows the same crash as in doubt', num(await env('prints')) === 1);
    await slider('dies_after', ['Home', 'ArrowRight']);
    await waitEnv(`Number(e.dies_after) === 1 && e.status === 'done'`, 'crash before the mark');
    check('durable: a crash before the mark is retried safely', num(await env('prints')) === 1);

    // ——— witness: silence is not absence ———
    await open('parts/concept-witness', 6);
    await waitEnv(`e.bells !== undefined`, 'witness values');
    const bells0 = num(await env('bells'));
    const pager0 = num(await env('pager'));
    check('witness: fewer bells than a per-poll pager', bells0 > 0 && bells0 < pager0, `${bells0} vs ${pager0}`);
    await d.waitFor(`document.querySelector('.vizpoke[title="kill"]')`, { timeout: 60000, label: 'feed buttons' });
    await poke('kill');
    await waitEnv(`Number(e.bells) === ${bells0 + 1}`, 'kill barks once');
    check('witness: killing the source appends to the feed literal', /"ok", "kill"\] \}/.test(await codeText('let feed = Feed')), (await codeText('let feed = Feed')).slice(-80));
    const pager1 = num(await env('pager'));
    await poke('kill');
    await waitEnv(`Number(e.pager) === ${pager1 + 1}`, 'second kill pages again');
    check('witness: a repeated kill pages a pager again and rings no bell', num(await env('bells')) === bells0 + 1);
    await poke('beat');
    for (let i = 0; i < 4; i++) await poke('beat');
    await waitEnv(`Number(e.pager) === ${pager1 + 1}`, 'heartbeats hold every rule clear');
    check('witness: heartbeats after recovery hold every rule clear (silence)', num(await env('quiet')) >= 1);
    for (let i = 0; i < 4; i++) await poke('.');
    await waitEnv(`Number(e.bells) === ${bells0 + 2}`, 'absence goes stale and barks');
    check('witness: nothing at all goes stale after the bound (absence)', true);
    await shot('witness-absence.png');
    await slider('stale_s', ['End']);
    await waitEnv(`Number(e.stale_s) === 60`, 'stale bound moved');
    await d.waitFor(`Number(__lit.liveEnv.bells?.value ?? __lit.liveEnv.bells) < ${bells0 + 2}`, { timeout: 60000, label: 'wider bound, fewer stale barks' });
    check('witness: a wider freshness bound takes the stale barks back', true);

    // ——— caps: nothing to argue with ———
    await open('parts/concept-caps', 13);
    await waitEnv(`e.told !== undefined`, 'caps values');
    check('caps: bob is refused, though c5 names him', (await env('told')) === 'refused');
    const card = await widget('plea');
    await d.clickEl(`${card} input.wgtin`);
    await d.key('End');
    await d.typeKeys(' NOW', { cps: 20 });
    await d.key('Enter');
    await waitEnv(`String(e.plea).endsWith('NOW')`, 'plea typed');
    check('caps: a louder plea changes nothing', (await env('told')) === 'refused' && (await env('same')) === true);
    await choose('who', 'nobody');
    await waitEnv(`e.who === 'nobody'`, 'who = nobody');
    await choose('token', 'tulip');
    await waitEnv(`e.told === 'admitted by c2'`, 'a bearer key admits');
    check('caps: nobody holding tulip writes, no identity needed', true);
    await slider('uses_spent', ['End']);
    await waitEnv(`Number(e.uses_spent) === 3 && e.told === 'refused'`, 'a spent card refuses');
    check('caps: the spent punch card refuses the same token', true);
    await shot('caps-spent.png');

    // ——— axes: spend it, and see the waste ———
    await open('parts/concept-axes', 7);
    await waitEnv(`e.e_waste !== undefined`, 'axes values');
    check('axes: interleaved and hot wastes no energy', num(await env('e_waste')) === 0, JSON.stringify(await env('e_waste')));
    await radio('keep', 'cold');
    await waitEnv(`e.keep === 'cold'`, 'keep cold');
    await d.waitFor(`Number(__lit.liveEnv.e_waste?.value ?? __lit.liveEnv.e_waste) > 0`, { timeout: 60000, label: 'cold pays setup' });
    check('axes: cold moves the waste into energy', num(await env('e_waste')) > 0);
    await radio('order', 'batched');
    await waitEnv(`e.order === 'batched'`, 'order batched');
    await d.waitFor(`Number(__lit.liveEnv.a_waste?.value ?? __lit.liveEnv.a_waste) === 0 && Number(__lit.liveEnv.e_waste?.value ?? __lit.liveEnv.e_waste) === 0`, { timeout: 60000, label: 'batched cold wastes nothing' });
    check('axes: batched and cold wastes nothing on any axis', true);
    await choose('pour', 'attn');
    await waitEnv(`e.refusal === 'cannot add jiffy and attn'`, 'jam meter');
    check('axes: pouring attn into a jiffy meter jams with the checker\'s words', true);
    await shot('axes-jam.png');

    // ——— the devlog page opens and compiles ———
    await d.openPage('parts/devlog-concepts-2026-12-04', { listed: true, timeout: 120000 });
    await d.waitFor(`__lit.cards.some(c => c.kind === 'data' && c.text.startsWith('pages\\n')) && __lit.cards.some(c => c.kind === 'data' && c.text.startsWith('verification\\n'))`, { timeout: 60000, label: 'devlog tables' });
    const first = await ev(`__lit.cards.find(c => c.kind === 'data' && c.text.startsWith('pages\\n')).id`);
    await ev(`__lit.centerCard(${JSON.stringify(first)})`);
    await d.frames(10);
    await shot('devlog.png');
    check('devlog page opens with its two data tables', true);

    const errors = d.consoleErrors.filter((l) => !CONSOLE_ENV.some((re) => re.test(l)));
    check('no application console errors', !errors.length, errors.join(' | ').slice(0, 600));
} catch (e) {
    failed++;
    console.log(`FAIL ${String(e?.message ?? e).split('\n')[0]}`);
    await shot('concepts-fail.png').catch(() => {});
} finally {
    await d.close();
    if (own) await own.close();
}
console.log(failed ? `CONCEPTS FAILED (${failed})` : 'concepts ok');
process.exit(failed ? 1 : 0);
