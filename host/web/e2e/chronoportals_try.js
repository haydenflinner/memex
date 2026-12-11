/** Chronoportals in the browser, with real input.
 *
 *  (1) The Nina pages: `chrono/chronoportals-play` compiles and its checks
 *  pass; its game card runs, solves the first board to one history, and
 *  answers keys: n moves to the knock board (two histories), 2 picks the
 *  second, s swaps in the spacetime view, and a press on an empty cell
 *  makes it a mirror and starts the search again.
 *  (2) The web build (CHRONO_SITE, default the deployed page): the knock
 *  board's button lists two histories, a history button picks one, a drag
 *  turns the spacetime diagram, ← steps time, a press on a board cell
 *  edits it, and on the jinn ring the jinn checkbox takes 24 histories to 1.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/chronoportals_try.js
 *    CHRONO_ONLY=web CHRONO_SITE=http://127.0.0.1:4471/chronoportals ../../tools/build-lock node e2e/chronoportals_try.js
 */
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const ONLY = process.env.CHRONO_ONLY ?? '';
const SITE = process.env.CHRONO_SITE ?? 'https://vannevar.tech/chronoportals';
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

if (ONLY !== 'web') {
    const { base: BASE, close: closeVite } = await serve();
    const d = await Driver.launch();
    const ev = (e) => d.eval(e, true);
    try {
        console.log('(1) the Nina page');
        await d.boot(BASE, { bundle: true, timeout: 120000 });
        await ev(`window.__cpPrev = __lit.report ?? null`);
        await d.openPage('chrono/chronoportals-play', { listed: true, timeout: 60000 });
        await ev(`__lit.runChecks()`);
        await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__cpPrev && ((r.results ?? []).length >= 2 || !!r.compileError); })()`, { timeout: 240000, label: 'checks' });
        const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null }; })()))`);
        check('chrono/chronoportals-play compiles', rep.compileError == null, rep.compileError);
        check('its checks pass', rep.count >= 2 && rep.passed === rep.count, JSON.stringify(rep));

        const PRIMS = '((__lit.game.rep() || {}).prims || [])';
        const TEXTS = `${PRIMS}.filter((p) => p.text).map((p) => p.text)`;
        const has = (re) => `${TEXTS}.some((t) => ${re}.test(t))`;
        const rows = `${TEXTS}.filter((t) => /reaches the target|misses|still flying/.test(t)).length`;
        await ev('__lit.game.on() || __lit.game.start()');
        await d.waitFor('__lit.game.frames() > 2', { timeout: 60000, label: 'the game card runs' });
        await ev('__lit.game.fs() || __lit.game.fullscreen()');
        await elapse(900, 'the fullscreen layout settles');
        await d.waitFor(`${rows} === 1`, { timeout: 60000, label: 'the first board solves to one history' });
        check('board 1 solves to one history', true);

        await d.key('n');
        await d.waitFor(`${has('/who started it/')} && ${rows} === 2`, { timeout: 60000, label: 'the knock board: two histories' });
        check('n: the knock board, two histories', true);
        // wait on the card's own frames: a key lands on the next tick
        const ticks = async (n) => { const f0 = await ev('__lit.game.frames()'); await d.waitFor(`__lit.game.frames() >= ${f0 + n}`, { timeout: 20000, label: `${n} game frames` }); };
        const f0 = await ev('__lit.game.frames()');
        await ticks(10);
        const clock0 = await ev(`${TEXTS}.find((t) => /^click /.test(t)) ?? ''`);
        await ticks(20);
        const clock1 = await ev(`${TEXTS}.find((t) => /^click /.test(t)) ?? ''`);
        console.log(`  frames ${f0} → ${await ev('__lit.game.frames()')}, clock ${clock0} → ${clock1}`);
        check('the clock runs while playing', clock0 !== clock1, `${clock0} / ${clock1}`);
        await d.key('2');
        await ticks(3);
        await d.key('s');
        await ticks(3);
        // the spacetime view draws the time axis label `t=<horizon>`
        const sp = await d.waitFor(has('/^t=42$/'), { timeout: 10000, label: 'the spacetime view' }).then(() => true, () => false);
        check('2 then s: the spacetime view of the second history', sp, JSON.stringify(await ev(TEXTS)).slice(0, 400));
        await d.key('s');
        await ticks(3);
        await d.key('p');
        await d.waitFor(`${has('/a trip to the past/')} && ${rows} === 1`, { timeout: 60000, label: 'back to board 1' });
        // a press on the empty cell (3, 3) of board 1: cells are 48 px, the board's corner at (66, 120)
        const MIRRORS = `${PRIMS}.filter((p) => p.kind === 'line' && Array.isArray(p.stroke) && p.stroke[0] === 226 && p.stroke[1] === 232 && p.stroke[2] === 240).length`;
        const m0 = await ev(MIRRORS);
        const [sx, sy] = await ev(`__lit.game.g2s(${66 + 3.5 * 48}, ${120 + 3.5 * 48})`);
        await d.mouse('mouseMoved', sx, sy);
        await d.mouse('mousePressed', sx, sy);
        await d.mouse('mouseReleased', sx, sy);
        console.log(`  press at screen ${sx},${sy} for field 234,288; mirrors ${m0}; line prims ${await ev(`${PRIMS}.filter((p) => p.kind === 'line').length`)}; a line: ${JSON.stringify(await ev(`${PRIMS}.find((p) => p.kind === 'line') ?? null`)).slice(0, 200)}`);
        await d.waitFor(`${MIRRORS} === ${m0 + 1}`, { timeout: 10000, label: 'a mirror appears' });
        check('a press on an empty cell makes a mirror', true);
        await d.waitFor(`${rows} >= 1`, { timeout: 60000, label: 'the edited board solves again' });
        check('the edited board solves again', true);
    } catch (e) {
        check('the Nina part ran to the end', false, String(e?.message ?? e));
    } finally {
        await d.close();
        await closeVite();
    }
}

if (ONLY !== 'nina') {
    const d = await Driver.launch();
    const ev = (e) => d.eval(e, true);
    try {
        console.log(`(2) the web build at ${SITE}`);
        // the site scrolls smoothly, so bring the target into view at once
        // before the press, or the hit test runs mid-scroll
        const press = async (expr) => {
            await ev(`(${expr}).scrollIntoView({ block: 'center', behavior: 'instant' })`);
            await d.frames(3);
            await d.clickQuery(expr);
        };
        await d.navigate(SITE);
        await d.waitFor('!!window.__chrono && __chrono.ui.sr && __chrono.ui.sr.done', { timeout: 30000, label: 'the first board solves' });
        check('board 1: one history', await ev('__chrono.ui.hs.length') === 1);
        await press(`[...document.querySelectorAll('#cp-boards button')].find((b) => /Who started it/.test(b.textContent))`);
        await d.waitFor('__chrono.ui.sr.done && __chrono.ui.hs.length === 2', { timeout: 30000, label: 'the knock board solves' });
        check('the knock board: two histories, both reach the target', await ev('__chrono.ui.hs.every((h) => h.win)'));
        await press(`document.querySelectorAll('#cp-list button')[1]`);
        check('a history button picks it', await ev('__chrono.ui.pick') === 1);
        await ev(`document.getElementById('cp-spacetime').scrollIntoView({ block: 'center', behavior: 'instant' })`);
        await d.frames(3);
        const yaw0 = await ev('__chrono.ui.yaw');
        const box = await ev(`JSON.parse(JSON.stringify(document.getElementById('cp-spacetime').getBoundingClientRect()))`);
        const cx = box.x + box.width / 2, cy = box.y + box.height / 2;
        await d.mouse('mouseMoved', cx, cy);
        await d.mouse('mousePressed', cx, cy);
        for (let i = 1; i <= 8; i++) await d.mouse('mouseMoved', cx + i * 12, cy);
        await d.mouse('mouseReleased', cx + 96, cy);
        check('a drag turns the spacetime diagram', Math.abs((await ev('__chrono.ui.yaw')) - yaw0) > 0.3);
        await press(`document.getElementById('cp-play')`);
        const t0 = await ev('__chrono.ui.t');
        const dawn = await ev('__chrono.ui.b.dawn');
        await d.key('ArrowLeft');
        const t1 = await ev('__chrono.ui.t');
        // ← goes to the previous whole click: 5.3 goes to 5, 5 goes to 4
        check('← steps to the previous whole click', t1 === Math.max(dawn, Math.ceil(t0) - 1), `${t0} → ${t1}`);
        // a press on the empty board cell (3, 4)
        await ev(`document.getElementById('cp-board').scrollIntoView({ block: 'center', behavior: 'instant' })`);
        await d.frames(3);
        const bb = await ev(`JSON.parse(JSON.stringify(document.getElementById('cp-board').getBoundingClientRect()))`);
        const b = await ev('JSON.parse(JSON.stringify({ w: __chrono.ui.b.w, h: __chrono.ui.b.h }))');
        const cs = Math.min(bb.width / b.w, bb.height / b.h);
        const ox = bb.x + (bb.width - cs * b.w) / 2, oy = bb.y + (bb.height - cs * b.h) / 2;
        await d.mouse('mouseMoved', ox + 3.5 * cs, oy + 4.5 * cs);
        await d.mouse('mousePressed', ox + 3.5 * cs, oy + 4.5 * cs);
        await d.mouse('mouseReleased', ox + 3.5 * cs, oy + 4.5 * cs);
        await d.waitFor('__chrono.ui.b.cells[4 * __chrono.ui.b.w + 3] === 2', { timeout: 5000, label: 'the cell is a mirror' });
        check('a press on a board cell makes a mirror', true);
        await press(`[...document.querySelectorAll('#cp-boards button')].find((b) => /ring of jinn/.test(b.textContent))`);
        await d.waitFor('__chrono.ui.sr.done', { timeout: 30000, label: 'the ring solves' });
        check('the jinn ring: 24 histories listed', await ev('__chrono.ui.hs.length') === 24);
        await press(`document.getElementById('cp-jinn')`);
        check('jinn off: one history', await ev('__chrono.ui.hs.length') === 1);
    } catch (e) {
        check('the web part ran to the end', false, String(e?.message ?? e));
    } finally {
        await d.close();
    }
}

console.log(ok ? 'chronoportals: all ok' : 'chronoportals: FAILED');
process.exit(ok ? 0 : 1);
