// Stage (docs/network.md "Live"): A manages a page, C writes on it, D
// reads it through a read link. A staging the page makes every reader
// hold others' edits; a bad edit A takes back inside the delay never
// shows on D's screen, and a good one shows, late.
//
//     node e2e/stage_try.js
import { startNet, livePair } from './livenet.js';

const net = await startNet();
const [A, C, D] = await net.browsers(3);
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const has = (text) => `__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify(text)}))`;
const add = (d, text, y) => d.eval(`__lit.doc.addCard(40, ${y}, 400, 'code', ${JSON.stringify(text)}); __lit.syncCards()`, true);

try {
    const roster = await livePair(net, A, C, 'stage-room', { prep: (d) => add(d, 'fn intro() { 0 }', 40) });
    const link = await A.eval(`__lit.network().link('read')`, true);
    await D.boot(link.replace(/^[^#]*/, net.url));
    await D.waitFor(has('intro()'), { timeout: 90000, label: 'D reads the page' });
    ok('A manages, C writes, D reads', true);

    await A.eval(`__lit.network().stage(6)`, true);
    for (const d of [C, D]) await d.waitFor(`__lit.network().view(${JSON.stringify(roster)})?.stage === 6`, { timeout: 30000, label: 'stage reaches everyone' });
    await new Promise((r) => setTimeout(r, 3000));
    ok('A stages the page (6s)', true);

    // C writes something bad; A sees it live and takes it back.
    await add(C, 'fn bad() { 666 }', 160);
    await A.waitFor(has('bad()'), { timeout: 15000, label: 'A sees it live' });
    await A.eval(`__lit.network().rewind(2)`, true);
    await A.waitFor(`!${has('bad()')}`, { timeout: 10000, label: "A's take-back" });
    ok('A sees the bad edit live and takes it back', true);
    let seen = false;
    for (let t = 0; t < 50; t++) {
        if (await D.eval(has('bad()'))) seen = true;
        await new Promise((r) => setTimeout(r, 200));
    }
    ok('the bad edit never shows on D', !seen);

    // A good edit shows on D, after the delay.
    const t0 = Date.now();
    await add(C, 'fn good() { 1 }', 280);
    await D.waitFor(has('good()'), { timeout: 30000, label: 'D sees the good edit' });
    const late = Date.now() - t0;
    ok('a good edit shows on D, late', late >= 5000, `${late}ms`);
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const [n, d] of [['A', A], ['C', C], ['D', D]]) {
        for (const l of (d.consoleAll ?? []).slice(-10)) console.log(`[${n}]   ${l}`);
        for (const l of (d.consoleErrors ?? []).slice(-4)) console.log(`[${n}] ! ${l}`);
    }
} finally {
    await net.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
