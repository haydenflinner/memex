// The market-economies chapter, end to end in a real browser:
// the population phase-transition checks compile; the game steps;
// a real press powers and drains a route in the running topology; the
// greedy solver scan acts; and the page's ordinary widget cards — the
// editor's own sliders/dropdowns — rebake the simulation population.
//
//     node e2e/econplay_try.js           (boots its own vite)
//     LIT_BASE=http://127.0.0.1:5200/ node e2e/econplay_try.js

import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const SHOT = process.env.ECON_SHOT ?? '/tmp/econplay-market.png';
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
const noteOf = async () => (await texts()).filter((t) => /^(power s|drain s|distort s|solver:|mcts:|lens:|pace|restarted|one tick|press a route)/.test(t)).at(-1) ?? '';
const tickOf = async () => {
    const ts = await texts();
    for (const t of ts) {
        const m = t.match(/^tick (\d+) · trades (\d+) · produced (\d+)/);
        if (m) return { tick: Number(m[1]), trades: Number(m[2]), produced: Number(m[3]) };
    }
    return { tick: NaN, trades: NaN, produced: NaN };
};
const showCard = async (id) => {
    await ev(`(() => { const c = __lit.cards.find((c) => c.id === '${id}'); if (c) __lit.centerOn(c.x + 150, c.y + 40); })()`);
    await elapse(450, 'the card centres');
};

try {
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 960, deviceScaleFactor: 1, mobile: false });
    await driver.boot(BASE);
    console.log('  … booted');
    await driver.waitForBundle({ names: ['market-economies'], timeout: 240000 });
    await ev(`window.__econPrev = __lit.report ?? null; __lit.openPage('market-economies')`);
    await driver.waitForPage('market-economies', { timeout: 120000 });
    console.log('  … page open');
    const overlay = await ev(`(() => { const o = document.querySelector('vite-error-overlay'); return o ? (o.shadowRoot?.querySelector('.message')?.textContent ?? 'overlay').slice(0, 300) : null })()`);
    if (!ok('no vite build-error overlay', !overlay, overlay)) throw new Error('vite error overlay: ' + overlay);

    // 1. The executable population comparison compiles and passes.
    await driver.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__econPrev && (r.summary || r.compileError); })()`, {
        timeout: 180000,
        label: 'market report',
    });
    const rep = await ev(`({ err: __lit.report.compileError, sum: __lit.report.summary, n: (__lit.report.results || []).length, bad: (__lit.report.results || []).filter(r => !r.ok).map(r => r.name) })`);
    ok('page compiles', !rep.err, rep.err);
    ok('phase-transition checks pass', rep.n >= 4 && rep.bad.length === 0 && /checks ok/.test(rep.sum ?? ''), `${rep.sum} ${rep.bad.join(', ')}`);

    // 2. The game runs and the market steps.
    await ev('__lit.game.on() || __lit.game.start()');
    await driver.waitFor('__lit.game.frames() > 10', { timeout: 30000, label: 'market game running' });
    const t0 = await tickOf();
    await elapse(1400, 'the market steps');
    const t1 = await tickOf();
    ok('simulation advances', t1.tick > t0.tick, `tick ${t0.tick} → ${t1.tick}`);
    ok('the default 100×1 market trades', t1.trades > 0, JSON.stringify(t1));

    // Fullscreen makes every game-coordinate press land on the canvas.
    await ev('__lit.game.fs() || __lit.game.fullscreen()');
    await elapse(700, 'fullscreen settles');
    await driver.key(' ');
    await driver.waitFor(`${PRIMS}.some(p => p.text === 'paused')`, { timeout: 5000, label: 'paused' });
    ok('space pauses', true);
    const tp = await tickOf();
    await elapse(450, 'paused frames pass');
    ok('time stands still while paused', (await tickOf()).tick === tp.tick, `paused at ${tp.tick}`);
    await driver.key(' ');
    await driver.waitFor(`!${PRIMS}.some(p => p.text === 'paused')`, { timeout: 5000, label: 'resumed' }).catch(() => {});
    const tr0 = await tickOf();
    await elapse(350, 'the resumed market steps');
    ok('space resumes before the poke tests', (await tickOf()).tick > tr0.tick, `resume from ${tr0.tick}`);

    // 3. Real presses edit the topology. Default mode is power.
    const [px, py] = await ev('__lit.game.g2s(100, 210)');
    await driver.mouse('mousePressed', px, py, { button: 'left', clickCount: 1 });
    await driver.mouse('mouseReleased', px, py, { button: 'left', clickCount: 1 });
    await elapse(350, 'the poke lands');
    const n1 = await noteOf();
    ok('matrix press applies power', /^power s1 × b\d+: link (1\.[1-9]|[23]\.)/.test(n1), n1);

    // c changes the finger to drain; the same kind of press subtracts power.
    await driver.key('c');
    await elapse(250, 'the mode changes');
    await driver.mouse('mousePressed', px, py, { button: 'left', clickCount: 1 });
    await driver.mouse('mouseReleased', px, py, { button: 'left', clickCount: 1 });
    await elapse(350, 'the drain lands');
    const n2 = await noteOf();
    ok('c + press drains the route', /^drain s1 × b\d+: link /.test(n2), n2);

    // e takes the greedy exploitation scan's move.
    await driver.key('e');
    await elapse(350, 'the solver moves');
    const n3 = await noteOf();
    ok('greedy exploit scan acts', /^solver: powered s\d+ × b\d+, score /.test(n3), n3);
    await driver.key('x');
    await elapse(900, 'the shallow MCTS plans');
    ok('x runs the MCTS planner', /^mcts: powered s\d+ × b\d+, value /.test(await noteOf()), await noteOf());

    // t changes the quantitative field lens in the same matrix: route,
    // trust, violence. These are real key presses, not inspection-only state.
    await driver.key('t');
    await elapse(350, 'the trust lens renders');
    ok('t switches to the trust field', /^lens: trust/.test(await noteOf()), await noteOf());
    await driver.key('t');
    await elapse(350, 'the violence lens renders');
    ok('t switches to the violence field', /^lens: violence/.test(await noteOf()), await noteOf());
    const readoutTexts = await texts();
    ok('trust and violence are live readouts', readoutTexts.some((t) => /^trust \d/.test(t) && /lies \d+\/\d+/.test(t) && /violence \d/.test(t)), readoutTexts.filter((t) => t.startsWith('trust ')).join(' | '));

    const gshot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/econplay-market-game.png', Buffer.from(gshot.data, 'base64'));

    // Restarting is a real key path too, then leave fullscreen for the widgets.
    await driver.key('r');
    await elapse(300, 'restart lands');
    ok('r restarts the market', (await noteOf()).includes('restarted'), await noteOf());
    if (await ev('__lit.game.fs()')) await ev('__lit.game.fullscreen()');
    await driver.waitFor('!__lit.game.fs()', { timeout: 5000, label: 'fullscreen closed' }).catch(() => {});
    await elapse(500, 'fullscreen closes');

    // 4. The population slider is the editor's widget machinery. Home +
    // nineteen ArrowRight keys writes buyers = 20 into the card text.
    const wb = await ev(`__lit.cards.find(c => c.kind === 'widget' && c.text.startsWith('buyers\\nnumber'))?.id`);
    ok('buyers widget card found', !!wb);
    if (wb) {
        await showCard(wb);
        await driver.clickEl(`[data-card-id="${wb}"] .wgt input[type=range]`);
        await driver.key('Home');
        for (let i = 0; i < 19; i++) await driver.key('ArrowRight');
        await driver.waitFor(`__lit.liveEnv?.buyers === 20`, { timeout: 30000, label: 'buyers env rebake' });
        ok('editor slider rebakes buyers binding', true);
        const wtxt = await ev(`__lit.cards.find(c => c.id === '${wb}')?.text`);
        ok('slider rewrites its own card text', /number 1\.\.100 step 1 = 20/.test(wtxt ?? ''), wtxt);
    }

    // 5. The preset dropdown chooses the crowded canonical population.
    const wp = await ev(`__lit.cards.find(c => c.kind === 'widget' && c.text.startsWith('preset\\ndropdown'))?.id`);
    ok('preset widget card found', !!wp);
    if (wp) {
        await showCard(wp);
        await driver.clickEl(`[data-card-id="${wp}"] .wgt select`);
        await driver.typeKeys('crowded');
        await driver.key('Enter');
        await driver.waitFor(`__lit.liveEnv?.preset === 'crowded'`, { timeout: 30000, label: 'preset env rebake' });
        ok('preset dropdown rebakes binding', true);
        await driver.waitFor(`(() => { const ts = ${PRIMS}.filter(p => p.text).map(p => p.text); return ts.some(t => t.startsWith('100 buyers × 100 sellers')); })()`, {
            timeout: 60000,
            label: 'crowded game header',
        }).catch(() => {});
        const header = (await texts()).find((t) => /buyers × .*sellers/.test(t)) ?? '';
        ok('crowded preset reaches the running game', header.startsWith('100 buyers × 100 sellers'), header);
        ok('widget edit keeps the game session alive', await ev('__lit.game.on()'), `gameOn ${await ev('__lit.game.on()')}`);
        const wf0 = await ev('__lit.game.frames()');
        await elapse(500, 'the rebaked game runs');
        ok('widget edit leaves the game running', (await ev('__lit.game.frames()')) > wf0, `frames ${wf0} → ${await ev('__lit.game.frames()')}`);
    }

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(SHOT, Buffer.from(shot.data, 'base64'));
    console.log(`  shot: ${SHOT}`);
    const errs = (driver.consoleErrors ?? []).filter((e) => !NOISE.test(e));
    ok('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 800));
} finally {
    for (const r of results) console.log(r);
    await driver.close();
    own?.close();
}
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
process.exit(0);
