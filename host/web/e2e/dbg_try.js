/**
 * Step-debugger e2e. On the seeded pong page:
 *   - `d` opens a DebugSession over the page's concat source;
 *   - ⇥ steps a frame, feeding the page's `// tape` inputs;
 *   - a gutter breakpoint stops `▶` mid-run at that line;
 *   - `resolve('w')` returns W's rich `draw` scene (hover content);
 *   - editing PADDLE_H re-runs the tape to the same frame, and the
 *     replayed scene shows the new paddle height.
 *
 *   node e2e/dbg_try.js
 */
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch({ headless: true });
try {
    await driver.boot(BASE, { bundle: true });
    // The dev boot mints the bundle with `noTapes` (86532cf), tapes are a
    // publish-time bake. Rebuild pong through the publisher (dry run, no
    // wire) so it carries its seeded // tape card like a published copy.
    await driver.eval(`__lit.publishBundle({ dryRun: true, rebuild: true, only: ['pong'] })`, true, 180000);
    const L = (e) => driver.eval(`window.__lit.${e}`);

    // -- the seeded pong page ships a tape card --------------------------
    await driver.openPage('pong', { listed: true });
    // The tape seeds in the background, give it a moment on a cold boot.
    const tapeOk = await driver
        .waitFor(
            `__lit.cards.some(c => c.kind === 'prose' && c.text.trimStart().startsWith('// tape'))`,
            { timeout: 30000, label: 'tape card seeded' },
        )
        .then(() => true)
        .catch(() => false);
    check('pong ships a seeded // tape card', tapeOk);

    // -- debugger opens on the page --------------------------------------
    await L(`debug.toggle()`);
    const dbgOn = await driver
        .waitFor('__lit.debug.on()', { timeout: 15000, label: 'debug on' })
        .then(() => true)
        .catch(() => false);
    check('debug session opens (d)', dbgOn, await L('status'));

    // -- frame stepping replays the tape ----------------------------------
    for (let i = 0; i < 3; i++) await L('debug.stepFrame()');
    check('paused at a source line', (await L('debug.line()')) > 0, `line=${await L('debug.line()')}`);
    check('stepFrame advances the frame cursor', (await L('debug.frames()')) === 3,
        `frames=${await L('debug.frames()')}`);
    const specs = await L('debug.specs()');
    check('frame preview has prims', Array.isArray(specs) && specs.length >= 5,
        `${specs?.length} prims`);

    // -- breakpoint: `let b = w.b + w.v * dt;` inside tick -----------------
    const bp = await driver.eval(`(() => {
        const card = __lit.cards.find(c => c.kind === 'code' && c.text.includes('w.b + w.v'));
        if (!card) return null;
        const line = card.text.split('\\n').findIndex(l => l.includes('w.b + w.v')) + 1;
        const span0 = __lit.cards.filter(c => c.kind === 'code')
            .slice(0, __lit.cards.filter(c => c.kind === 'code').indexOf(card))
            .reduce((n, c) => n + c.text.split('\\n').length + 1, 1);
        __lit.debug.bp(card.id, line);
        return { card: card.id, line, concat: span0 + line - 1 };
    })()`);
    check('breakpoint set in the code card', !!bp, JSON.stringify(bp));
    await L('debug.cont()');
    check('continue hits the breakpoint', (await L('debug.line()')) === bp?.concat,
        `line=${await L('debug.line()')} want=${bp?.concat} status=${await L('debug.status()')}`);
    check('tape frames replayed to the hit', (await L('debug.frames()')) >= 1,
        `frames=${await L('debug.frames()')}`);

    // -- rich-value resolve: w draws itself -------------------------------
    const rw = await L(`debug.resolve('w')`);
    check('resolve(w) finds the top-level local', !!rw?.found, JSON.stringify(rw)?.slice(0, 120));
    // pong's `impl Draw for W` returns 7 Img nodes; 27 means the debugger
    // called the free `fn draw(w)` (the game scene) instead, see report.
    check('w draws its scene (7 prims)', (rw?.draw?.length ?? 0) === 7,
        `draw=${rw?.draw?.length} inspect=${rw?.inspect?.slice(0, 60)}`);

    // -- live edit: PADDLE_H 110 → 140 re-runs to the same frame ----------
    const before = await L('debug.frames()');
    const paddleSpec = (ss) =>
        (ss ?? []).find((s) => s.kind === 'rect' && Math.round(s.x) === 60 && s.h > 40);
    check('pre-edit paddle is 110 tall', Math.round(paddleSpec(await L('debug.specs()'))?.h ?? 0) === 110);
    await driver.eval(`(() => {
        // pong spells it "const PADDLE_(W, H) = (18.0px, 110.0px);" since c5bad61
        const OLD = 'PADDLE_(W, H) = (18.0px, 110.0px)';
        const card = __lit.cards.find(c => c.kind === 'code' && c.text.includes(OLD));
        const v = __lit.cmView(card.id);
        const at = v.state.doc.toString().indexOf(OLD);
        v.dispatch({ changes: { from: at, to: at + OLD.length, insert: 'PADDLE_(W, H) = (18.0px, 140.0px)' } });
        return at;
    })()`);
    // `frames() === before` is already true pre-restart (the old session
    // holds it), wait on the outcome instead: the replayed scene's
    // paddle reads the new height.
    const reran = await driver
        .waitFor(
            `(() => { const s = __lit.debug.specs(); const p = (s ?? []).find(s => s.kind === 'rect' && Math.round(s.x) === 60 && s.h > 40); return __lit.debug.on() && Math.round(p?.h ?? 0) === 140 })()`,
            { timeout: 20000, label: 'restart replayed with the edit' },
        )
        .then(() => true)
        .catch(() => false);
    check('edit re-ran the session to the same frame', reran && (await L('debug.frames()')) === before,
        `frames=${await L('debug.frames()')} want=${before}`);
    check('replayed scene shows the 140 paddle',
        Math.round(paddleSpec(await L('debug.specs()'))?.h ?? 0) === 140,
        `h=${paddleSpec(await L('debug.specs()'))?.h} status=${await L('debug.status()')} appStatus=${await L('status')}`);

    // -- step out / teardown ----------------------------------------------
    await L('debug.step()');
    await L('debug.toggle()');
    check('debug session closes', !(await L('debug.on()')));
} finally {
    driver.close();
    closeVite();
}
console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
