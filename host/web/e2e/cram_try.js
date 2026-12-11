/** The CRAM article page (`cram/cram-article`, lessons/cram.memex) and its kit in
 *  the browser.
 *
 *  (1) The kit page compiles and its checks pass: energy never rises
 *  under zero-temperature descent, the pseudolikelihood gradient matches
 *  a finite difference, a trained model solves held-out puzzles, the
 *  dense and sliced fits agree with the loop fit.
 *  (2) The article page compiles and its figures paint.
 *  (3) A livelit answers a real press: the overview's ▶ step writes
 *  `step = 1` back into its `let`.
 *  (4) The live theatre runs (the app starts a `use game` page when it
 *  opens; else ▶ or `g`), opens idle, and on the key 2 fits the maze
 *  model at the article's size in frame-sized slices, then solves a
 *  30×30 maze, and says so on the frame.
 *  (5) The key 1 starts the 263,169-weight Sudoku fit.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/cram_try.js
 */
// r[verify program.livelit.literal]
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

/** Open `page`, run its checks, and answer the report. */
async function openAndCheck(page, minChecks) {
    await ev(`window.__cramPrev = __lit.report ?? null`);
    await d.openPage(page, { listed: true, timeout: 90000 });
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__cramPrev && ((r.results ?? []).length >= ${minChecks} || !!r.compileError); })()`, { timeout: 240000, label: `${page} checks` });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok).map((x) => x.src ?? x.name ?? '') }; })()))`);
    check(`${page} compiles`, rep.compileError == null, rep.compileError);
    check(`${page} runs ${minChecks}+ checks, all pass`, rep.count >= minChecks && rep.passed === rep.count, JSON.stringify(rep).slice(0, 900));
}

const PRIMS = '((__lit.game.rep() || {}).prims || [])';

/** Wheel the sheet until the element `sel` is on screen (the document
 *  scrolls by the wheel, as a reader scrolls it). */
async function wheelTo(sel) {
    const BOX = `JSON.stringify((() => { const el = document.querySelector(${JSON.stringify(sel)}); if (!el) return null; const b = el.getBoundingClientRect(); return { y: b.top, h: b.height, vh: innerHeight }; })())`;
    for (let i = 0; i < 60; i++) {
        const b = await ev(BOX).then(JSON.parse);
        if (!b) return false;
        if (b.y >= 100 && b.y + b.h <= b.vh - 40) {
            await elapse(300, 'the scroll settles');
            return true;
        }
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 700, y: 500, deltaX: 0, deltaY: Math.max(-500, Math.min(500, b.y - 200)), button: 'none', buttons: 0 });
        await elapse(120, 'the wheel lands');
    }
    return false;
}
const frameText = () => ev(`${PRIMS}.filter((p) => p.kind === 'text').map((p) => p.text).join(' | ')`);

try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 960, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);

    // (1) the kit
    await openAndCheck('cram/cram-kit', 40);

    // (2) the article
    await d.openPage('cram/cram-article', { listed: true, timeout: 90000 });
    for (const name of ['hero', 'overview', 'board_line', 'benchmarks', 'arc_tasks']) {
        await d.waitFor(`!!document.querySelector('.vizbody[aria-label="${name}, a picture"]')`, { timeout: 180000, label: `figure ${name}` });
        check(`figure ${name} paints`, true);
    }

    // (3) a livelit press: ▶ step on the overview
    const sel = '.vizbody[aria-label="overview, a picture"] .vizpoke[title="step"]';
    await d.waitFor(`!!document.querySelector(${JSON.stringify(sel)})`, { timeout: 60000, label: 'the overview step button' });
    check('the overview step button comes on screen', await wheelTo(sel));
    await d.clickEl(sel);
    await d
        .waitFor(`__lit.cards.some((c) => c.kind === 'code' && /Overview \\{ phase = 0, step = 1 \\}/.test(c.text))`, { timeout: 30000, label: 'the press wrote back' })
        .catch(() => {});
    const wrote = await ev(`__lit.cards.some((c) => c.kind === 'code' && /Overview \\{ phase = 0, step = 1 \\}/.test(c.text))`);
    check('the overview step writes `step = 1` back', wrote);

    // (4) the theatre. A `use game` page runs as soon as it opens; when
    // it does not (a lens without autorun), ▶ or `g` starts it.
    const on = await ev('__lit.game.on()');
    if (!on) {
        const play = await ev(`document.querySelector('.bigplay') ? '.bigplay' : document.querySelector('.cardplay') ? '.cardplay' : ''`);
        if (play) {
            if (play === '.cardplay') await wheelTo(play);
            await d.clickEl(play);
        } else {
            await ev(`document.activeElement?.blur?.()`);
            await d.key('g');
        }
    }
    await d.waitFor('__lit.game.on() && __lit.game.frames() > 2', { timeout: 120000, label: 'the theatre runs' });
    check('the theatre runs', true);
    await d.waitFor(`/Press 1 to 5/.test(${PRIMS}.filter((p) => p.kind === 'text').map((p) => p.text).join(' '))`, { timeout: 60000, label: 'the theatre waits for a task' });
    check('the theatre opens idle, waiting for a task', true);
    // the maze, by its key: the fit at the article's size, then a search
    await d.key('2');
    await d
        .waitFor(`/Solved after/.test(${PRIMS}.filter((p) => p.kind === 'text').map((p) => p.text).join(' '))`, { timeout: 240000, label: 'the maze is solved', interval: 500 })
        .catch(() => {});
    const t = await frameText();
    check('the theatre fits the maze model and solves a 30×30 maze', /Solved after/.test(t), t.slice(0, 600));
    check('the theatre reports its Nina time', /Nina time: fit/.test(t), t.slice(0, 300));
    // (5) the Sudoku tab, by its key: its 263,169-weight fit begins
    await d.key('1');
    await d.waitFor(`/fitting the Sudoku model/.test(${PRIMS}.filter((p) => p.kind === 'text').map((p) => p.text).join(' '))`, { timeout: 60000, label: 'the Sudoku fit starts' });
    check('the Sudoku tab starts its fit at the article size', true);
} catch (e) {
    check('no exception', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'cram: ok' : 'cram: FAIL');
process.exit(ok ? 0 : 1);
