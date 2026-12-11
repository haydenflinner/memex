// Scratch: open the seeded distill + evolve pages, run them live,
// poke the controls, screenshot. The real game.start() path splices
// `use "drive-kit"`. The one-shot page.gameStart(source) can't.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
const L = (e) => driver.eval(`window.__lit.${e}`);
const shot = async (name) => {
    const s = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`/tmp/game-${name}.png`, Buffer.from(s.data, 'base64'));
};

try {
    await driver.boot(BASE, { bundle: true });
    for (const name of ['distill', 'evolve']) {
        await driver.openPage(name, { listed: true });
        await driver.eval('__lit.game.start()', true);
        const running = await driver
            .waitFor('__lit.game.frames() > 3', { timeout: 8000, label: 'running' })
            .then(() => true).catch(() => false);
        if (!running) {
            console.log(`${name}: NOT RUNNING — ${await L('status')}`);
            console.log('log:', await L('game.log()'));
            continue;
        }
        // let it learn/evolve a while, then exercise the controls
        await driver.holds('__lit.game.frames() >= 300', { timeout: 30000 });
        if (name === 'distill') {
            for (const k of ['s', 'd', 'p']) { await driver.key(k); }
        }
        await driver.holds('__lit.game.frames() >= 420', { timeout: 30000 });
        console.log(`${name}: running; prims: ${await L('game.prims()')}, frames: ${await L('game.frames()')}`);
        const log = await L('game.log()');
        if (log) console.log(`${name} log:`, log);
        await shot(name);
        console.log(`shot: /tmp/game-${name}.png | status: ${await L('status')}`);
        await driver.eval('__lit.game.stop()', true).catch(() => {});
    }
    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 3));
} finally {
    await driver.close();
    await closeVite();
}
