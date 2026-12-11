// js card confinement in the browser: a card runs in PsychoScript in
// its own worker (vendor/psychoscript/AUDIT.md). It sees no page
// globals, and a card that hangs, runs out of memory or keeps running
// between calls costs its own worker, never the page.
// Usage: node e2e/jscard_safety_try.js   (LIT_CSP=1 works too)
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
let fails = 0;
const check = (label, ok, detail = '') => {
    if (!ok) fails++;
    console.log(`${ok ? 'ok' : 'FAIL'} ${label}${ok ? '' : `: ${detail}`}`);
};
const call = (card, fn) => driver.eval(`globalThis.__ninajs_lit.call(${JSON.stringify(card)}, ${JSON.stringify(fn)}, '')`, true);
try {
    await driver.boot(BASE, { bundle: true });
    const L = (e) => driver.eval(`window.__lit.${e}`);
    await driver.openPage('jscard-safety');
    await driver.eval(`localStorage.setItem('jscard-canary', 'secret')`, false);

    const names = ['localStorage', 'sessionStorage', 'indexedDB', 'fetch', 'XMLHttpRequest', 'WebSocket', 'window', 'self', 'globalThis', 'document', 'navigator', 'importScripts', 'postMessage', '__lit', '__ninajs_lit', 'caches', 'Worker', 'eval'];
    const probe = `// probe
export function ambient() {
  const r = {};
  ${names.map((n) => `r.${n} = typeof ${n};`).join('\n  ')}
  return r;
}
export function reach() {
  const out = [];
  try { out.push(localStorage.getItem('jscard-canary')); } catch (e) { out.push('localStorage: ' + e.name); }
  try { out.push(String(window.__lit)); } catch (e) { out.push('window: ' + e.name); }
  try { fetch('/x'); out.push('fetched'); } catch (e) { out.push('fetch: ' + e.name); }
  try { out.push((() => 1).constructor.constructor('return this')()); } catch (e) { out.push('Function: ' + e.name); }
  return out.join(' | ');
}
`;
    const hang = `// hang
export function redos() { return /(a+)+$/.test('a'.repeat(40) + 'b'); }
export function view() { return [{ kind: 'text', x: 0, y: 0, text: 'hang ready', size: 14 }]; }
`;
    const oom = `// oom
export function grow() { const a = []; a[4294967294] = 1; a.fill(0); return a.length; }
`;
    const runaway = `// runaway
export function bg() { (async () => { while (true) { await null; } })(); return 'started'; }
`;
    const writer = `// writer
import { page } from 'lit';
export async function add() {
  await page.write([{ op: 'insert', kind: 'md', text: 'card wrote a' }, { op: 'insert', kind: 'md', text: 'card wrote b' }]);
  return 'ok';
}
export async function count() { return (await page.read({ kind: 'md' })).cards.filter((c) => c.text.startsWith('card wrote')).length; }
`;
    for (const [i, src] of [probe, hang, oom, runaway, writer].entries())
        await L(`doc.addCard(48, ${48 + i * 120}, 500, 'js', ${JSON.stringify(src)})`);
    await L('doc.dirty()');
    await L('doc.flush()');
    await L('syncCards()');

    // r[verify app.jscard.confined]
    const amb = await call('probe', 'ambient');
    const seen = amb.ok ? JSON.parse(amb.body) : {};
    const leaked = names.filter((n) => seen[n] !== 'undefined');
    check('no page global reaches the card', amb.ok && leaked.length === 0, amb.ok ? leaked.map((n) => `${n}=${seen[n]}`).join(' ') : amb.error);
    const reach = await call('probe', 'reach');
    check(
        'localStorage, window.__lit, fetch and Function all fail',
        reach.ok && /localStorage: ReferenceError/.test(reach.body) && /window: ReferenceError/.test(reach.body) && /fetch: ReferenceError/.test(reach.body) && /Function: TypeError/.test(reach.body) && !reach.body.includes('secret'),
        reach.body || reach.error,
    );

    // r[verify app.jscard.writes]: a card's page writes go through the
    // batch op: both cards land, as one undo step.
    const undoBefore = Number(await L('doc.undoLen()'));
    const add = await call('writer', 'add');
    const n = await call('writer', 'count');
    check('a card writes the page through lit.page.write', add.ok && n.ok && n.body === '2', JSON.stringify([add, n]));
    const undoAfter = Number(await L('doc.undoLen()'));
    check("a card's write is one undo step", undoAfter === undoBefore + 1, `${undoBefore} -> ${undoAfter}`);
    await driver.eval(`(() => { __lit.doc.undo(); __lit.doc.dirty(); __lit.syncCards(); })()`, false);
    const back = await driver.settle(`__lit.cards.filter((c) => c.text.startsWith('card wrote')).length`, (v) => v === 0, { timeout: 5000 }).catch(() => -1);
    check('one undo removes both', back === 0, String(back));

    // r[verify app.jscard.worker]: a regex that backtracks for ever
    // ends at the call deadline; the page answers all the while.
    await driver.waitFor(`[...document.querySelectorAll('.jscard')].some(e => e.textContent.includes('hang ready'))`, { timeout: 20000, label: 'hang card drew' });
    await driver.eval(`(window.__hang = globalThis.__ninajs_lit.call('hang', 'redos', '').then(r => (window.__hangR = r)), 1)`, false);
    const lat = [];
    for (let i = 0; i < 5; i++) {
        const t0 = Date.now();
        await driver.eval('1', false);
        lat.push(Date.now() - t0);
        await new Promise((r) => setTimeout(r, 200));
    }
    check('the page answers while a card hangs', Math.max(...lat) < 500, lat.join(','));
    const hangR = await driver.eval(`window.__hang.then(() => JSON.stringify(window.__hangR))`, true);
    check('the hung call fails at the deadline', /ran over 2s and was stopped/.test(hangR), hangR);
    const face = await driver
        .waitFor(`[...document.querySelectorAll('.jscard')].some(e => e.textContent.includes('stopped'))`, { timeout: 8000, label: 'stopped face' })
        .then(() => true)
        .catch(() => false);
    check('the stopped card says so on its face', face);
    const again = await call('hang', 'redos');
    check('a stopped card stays stopped', !again.ok && /stopped/.test(again.error), JSON.stringify(again));

    // A card that runs out of memory loses its worker; the page lives.
    const t0 = Date.now();
    const o = await call('oom', 'grow');
    console.log(`  oom call: ${o.error} (${Date.now() - t0} ms)`);
    check('an out-of-memory card fails its call', !o.ok, JSON.stringify(o));
    const alive = await driver.eval('1 + 1', false).catch(() => 'dead');
    check('the page survives the card running out of memory', alive === 2, `${alive} after ${Date.now() - t0} ms: ${o.error}`);

    // A card that keeps running after its call returns is stopped.
    const b = await call('runaway', 'bg');
    check('the background loop starts', b.ok && b.body === 'started', JSON.stringify(b));
    await new Promise((r) => setTimeout(r, 4000));
    const b2 = await call('runaway', 'bg');
    check('a runaway card is stopped', !b2.ok && /kept running between calls/.test(b2.error), JSON.stringify(b2));

    // r[verify app.jscard.bounded] (safety-2026-11-28, S4): a page with
    // more js cards than the bound starts no more workers, and a card
    // cannot push a huge value into the page.
    const big = `// big
import { emit } from 'lit';
export function note() { try { emit('n', 'z'.repeat(100000)); return 'sent'; } catch (e) { return 'threw: ' + e.message; } }
export function huge() { return new Array(3000000).fill(1); }
`;
    await L(`doc.addCard(48, 700, 500, 'js', ${JSON.stringify(big)})`);
    await L('doc.dirty()');
    await L('syncCards()');
    const bn = await call('big', 'note');
    check('a big note throws in the card', bn.ok && /at most/.test(bn.body), JSON.stringify(bn).slice(0, 200));
    const bh = await call('big', 'huge');
    check('a huge result fails the call', !bh.ok && /over 1 MB/.test(bh.error), JSON.stringify(bh).slice(0, 200));
    for (let i = 0; i < 30; i++) await L(`doc.addCard(${600 + (i % 6) * 120}, ${48 + Math.floor(i / 6) * 120}, 100, 'js', ${JSON.stringify(`// many${i}\nexport function hi() { return ${i}; }\n`)})`);
    await L('doc.dirty()');
    await L('syncCards()');
    const answers = [];
    for (let i = 0; i < 30; i++) answers.push(await call(`many${i}`, 'hi'));
    const live = await driver.eval(`globalThis.__ninajs_lit.live()`, false);
    const refused = answers.filter((a) => !a.ok && /at most 24 js cards/.test(a.error)).length;
    check('no more than 24 card workers run at once', live <= 24 && refused > 0, `live=${live} refused=${refused}`);
    check('the page answers with many cards', (await driver.eval('1 + 1', false)) === 2);
    // Leaving the page stops every card worker it started (page scope).
    await driver.openPage('welcome');
    const gone = await driver
        .waitFor(`globalThis.__ninajs_lit.live() === 0`, { timeout: 10000, label: 'workers stopped' })
        .then(() => true)
        .catch(() => false);
    check('leaving the page stops its card workers', gone, `live=${await driver.eval('globalThis.__ninajs_lit.live()', false)}`);
} finally {
    console.log(fails ? `${fails} FAIL` : 'all ok');
    await driver.close();
    await closeVite();
}
process.exit(fails ? 1 : 0);
