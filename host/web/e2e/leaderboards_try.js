// The market compilation leaderboard, end to end in a real browser:
// the data-card programs compile, the game verifies rows by re-running
// them, a real matrix press appends a hand instruction, saving writes the
// draft into a save card, and the benchmark recorder appends measured rows.
//
//     node e2e/leaderboards_try.js       (boots its own vite)
//     LIT_BASE=http://127.0.0.1:5200/ node e2e/leaderboards_try.js

import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const SHOT = process.env.LEADERBOARD_SHOT ?? '/tmp/leaderboards-market.png';
const NOISE = /WebGPU|webgpu|favicon|7347|__diff\/health|pkg-lite is stale|ERR_CONNECTION_REFUSED|deprecated parameters|LittleJS DEBUG/i;

const results = [];
const ok = (name, cond, detail = '') => {
    console.log(`  … ${cond ? 'ok' : 'FAIL'} ${name}`);
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    return cond;
};

const driver = await Driver.launch();
const ev = (e, a = true) => driver.eval(e, a);
const PRIMS = '((__lit.game.rep() || {}).prims || [])';
const texts = () => ev(`${PRIMS}.filter(p => p.text).map(p => p.text)`);
const noteOf = async () => (await texts()).filter((t) => /gain |draft|benchmark|nothing to undo|undid|finger:/.test(t)).at(-1) ?? '';

try {
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 960, deviceScaleFactor: 1, mobile: false });
    await driver.boot(BASE);
    console.log('  … booted');
    await driver.waitForBundle({ names: ['market-leaderboards'], timeout: 240000 });
    await ev(`window.__lbPrev = __lit.report ?? null; __lit.openPage('market-leaderboards')`);
    await driver.waitForPage('market-leaderboards', { timeout: 120000 });
    console.log('  … page open');
    const overlay = await ev(`(() => { const o = document.querySelector('vite-error-overlay'); return o ? (o.shadowRoot?.querySelector('.message')?.textContent ?? 'overlay').slice(0, 300) : null })()`);
    if (!ok('no vite build-error overlay', !overlay, overlay)) throw new Error('vite error overlay: ' + overlay);

    await driver.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__lbPrev && (r.summary || r.compileError); })()`, {
        timeout: 180000,
        label: 'leaderboard report',
    });
    const rep = await ev(`({ err: __lit.report.compileError, sum: __lit.report.summary, bad: (__lit.report.results || []).filter(r => !r.ok).map(r => r.name) })`);
    ok('page compiles', !rep.err, rep.err);
    ok('verification checks pass', (rep.bad ?? []).length === 0 && /checks ok/.test(rep.sum ?? ''), `${rep.sum} ${(rep.bad ?? []).join(', ')}`);

    await ev('__lit.game.on() || __lit.game.start()');
    await driver.waitFor('__lit.game.frames() > 4', { timeout: 90000, label: 'leaderboard game running' });
    await driver.waitFor(`${PRIMS}.some(p => (p.text || '').startsWith('1. mcts-two')) && ${PRIMS}.some(p => (p.text || '').startsWith('4. noop-control'))`, {
        timeout: 30000,
        label: 'seeded rows verified by incremental replay',
    });
    const initial = await texts();
    ok('seeded rows render', initial.some((t) => t.includes('greedy-two')) && initial.some((t) => t.includes('mcts-two')), initial.filter((t) => t.includes('two')).join(' | '));
    ok('control axis renders', initial.some((t) => /^control final \d+\.\d/.test(t)), initial.find((t) => t.startsWith('control final')) ?? 'missing control');
    ok('hand draft starts as control', initial.some((t) => t.includes('draft — gain 0.00')), initial.find((t) => t.startsWith('draft —')) ?? 'missing draft');

    await ev('__lit.game.fs() || __lit.game.fullscreen()');
    await elapse(600, 'fullscreen settles');
    const [px, py] = await ev('__lit.game.g2s(75, 162)');
    await driver.mouse('mousePressed', px, py, { button: 'left', clickCount: 1 });
    await driver.mouse('mouseReleased', px, py, { button: 'left', clickCount: 1 });
    await driver.waitFor(`${PRIMS}.some(p => (p.text || '').includes('power s1 × b1: gain'))`, { timeout: 10000, label: 'hand poke verification' });
    ok('real matrix press appends and verifies a poke', true, await noteOf());

    await driver.key('w');
    await driver.waitFor(`${PRIMS}.some(p => (p.text || '').includes('wait one tick: gain'))`, { timeout: 10000, label: 'wait verification' });
    ok('w appends a verified wait', true, await noteOf());
    await driver.key('e');
    await driver.waitFor(`${PRIMS}.some(p => (p.text || '').includes('greedy scan: gain'))`, { timeout: 15000, label: 'greedy verification' });
    ok('e appends a verified greedy scan', true, await noteOf());
    await driver.key('x');
    await driver.waitFor(`${PRIMS}.some(p => (p.text || '').includes('MCTS planner: gain'))`, { timeout: 15000, label: 'incremental MCTS verification' });
    ok('x appends a verified MCTS call inside the frame budget', true, await noteOf());

    await driver.key('s');
    await driver.waitFor(`(__lit.cards.find(c => c.kind === 'save' && c.text.startsWith('leaderboard-draft'))?.text || '').includes('power')`, {
        timeout: 10000,
        label: 'draft save card update',
    });
    ok('s writes the hand program into the save card', true);

    await driver.key('b');
    await driver.waitFor(`!!__lit.cards.find(c => c.kind === 'save' && c.text.startsWith('benchmark-history'))`, {
        timeout: 10000,
        label: 'benchmark history card appears',
    });
    const hist = await ev(`__lit.cards.find(c => c.kind === 'save' && c.text.startsWith('benchmark-history'))?.text ?? ''`);
    ok('b appends verified rows as benchmark data', hist.includes('greedy-two') && hist.includes('hand'), hist.slice(0, 180));

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(SHOT, Buffer.from(shot.data, 'base64'));
    console.log(`  shot: ${SHOT}`);
    const errs = (driver.consoleErrors ?? []).filter((e) => !NOISE.test(e));
    ok('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    const dbg = await ev(`({ status: __lit.status, on: __lit.game.on(), frames: __lit.game.frames(), log: __lit.game.log().slice(-8), tiles: __lit.game.tiles() })`).catch((x) => ({ debugError: String(x) }));
    console.log(`  … debug ${JSON.stringify(dbg).slice(0, 1000)}`);
    ok('run', false, String(e?.stack ?? e).slice(0, 800));
} finally {
    for (const r of results) console.log(r);
    await driver.close();
    own?.close();
}
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
process.exit(0);
