// Scratch: input-tape save → page card → playback → takeover.
//   node e2e/tape_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    const L = (e) => driver.eval(`window.__lit.${e}`);
    const [cx, cy] = await driver.eval(
        `(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return [r.left, r.top]; })()`,
    );

    await driver.openPage('pong', { listed: true });

    // -- record: run ~90 frames with a held key --------------------------
    await driver.eval('__lit.game.start()', true);
    const running = await driver
        .waitFor('__lit.game.frames() > 30', { timeout: 8000, label: 'pong running' })
        .then(() => true).catch(() => false);
    check('pong running', running, await L('status'));
    // feed a few real events so the tape isn't all-idle
    await driver.eval(`__lit.game.queue({ kind: 'key_down', key: 'w' })`);
    await driver.eval(`__lit.game.queue({ kind: 'key_up', key: 'w' })`);
    await driver.waitFor('__lit.game.frames() > 90', { timeout: 8000, label: '90 frames' });
    await driver.eval('__lit.game.stop()', true);
    const taped = await L('game.tape()');
    check('tape recorded frames after stop', taped >= 90, `tape=${taped}`);

    // -- save: promotes the tape to a `// tape` prose card ---------------
    await driver.eval('__lit.game.saveTape()', true);
    const tapeCard = await driver.settle(
        `__lit.doc.cards().find(c => c.kind === 'prose' && c.text.trimStart().startsWith('// tape'))?.text ?? null`,
        (t) => !!t, { timeout: 5000 },
    );
    check('tape card created', !!tapeCard, 'no // tape card');
    const blobLine = tapeCard?.split('\n').find((l) => l.trim().startsWith('tape:'));
    check('tape card holds a vortex blob', !!blobLine, 'no tape: line');
    check(
        'tape card is compact',
        (tapeCard?.length ?? 1e9) < 8000,
        `len=${tapeCard?.length}`,
    );

    // -- play: ⟲ compiles fresh and feeds the tape in real time ----------
    await driver.eval('__lit.game.playTape()', true);
    const playing = await driver
        .waitFor('__lit.game.playback()', { timeout: 8000, label: 'playback started' })
        .then(() => true).catch(() => false);
    check('playback starts', playing, await L('status'));
    const drained = await driver
        .waitFor('!__lit.game.playback() && __lit.game.frames() > 0', {
            timeout: 15000,
            label: 'tape drained',
        })
        .then(() => true).catch(() => false);
    check('tape drains into live play', drained, await L('status'));
    check('game still running after tape', (await L('game.on()')) === true);
    await driver.eval('__lit.game.stop()', true);

    // -- takeover: a queued key event aborts playback --------------------
    await driver.eval('__lit.game.playTape()', true);
    await driver.waitFor('__lit.game.playback()', { timeout: 8000, label: 'playback 2' });
    await driver.eval(`__lit.game.queue({ kind: 'key_down', key: 's' })`);
    const aborted = await driver
        .waitFor('!__lit.game.playback()', { timeout: 4000, label: 'takeover' })
        .then(() => true).catch(() => false);
    check('key press takes over mid-tape', aborted);
    check('game still running after takeover', (await L('game.on()')) === true);
    await driver.eval('__lit.game.stop()', true);

    // -- stomp: clicking the pedal ditty replays its tape ----------------
    // The ditty renders at the tape card's position (100×140).
    const [stx, sty] = await driver.eval(
        `(() => { const c = __lit.cards.find((c) => c.text.trimStart().startsWith('// tape')); return __lit.p2s(c.x + 50, c.y + 70); })()`,
    );
    await driver.click(cx + stx, cy + sty);
    const stomped = await driver
        .waitFor('__lit.game.playback()', { timeout: 8000, label: 'stomp play' })
        .then(() => true).catch(() => false);
    check('stomping the pedal replays the tape', stomped, await L('status'));
    await driver.eval('__lit.game.stop()', true);

    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 3));
} finally {
    driver.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
