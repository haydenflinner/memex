// Scratch: load a .lina game file onto a page, run it, screenshot.
// Usage: node e2e/game_try.js <page-name> <file.lina> [--fs] [--keys s,w] [--gclick x,y]
// --gclick takes game field coords: origin top left, y grows down, the
// field spans 40..1000 × 40..760.
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, readFileSync } from 'node:fs';
import { basename } from 'node:path';

const [page, file] = process.argv.slice(2);
// A driver harness, not a self-contained suite, run.js sweeps it up
// by name, so a bare invocation bows out instead of "running" a blank
// page that never ticks a frame.
if (!file) {
    console.log(`game_try: usage 'node game_try.js <page> <file.lina> [--fs|--keys|--click]' — skipping`);
    process.exit(0);
}
const args = process.argv.slice(4);
const src = file ? readFileSync(file, 'utf8') : null;

const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    const L = (e) => driver.eval(`window.__lit.${e}`);
    // let the running game step `n` more frames, input lands on a frame
    const steps = async (n) => {
        const f0 = await L('game.frames()');
        await driver.holds(`!__lit.game.on() || __lit.game.frames() >= ${f0 + n}`, { timeout: 5000 });
    };
    await driver.openPage(page);
    if (src) {
        const card = await L(`doc.addCard(48, 140, 1050, 'code', ${JSON.stringify(src)})`);
        for (const c of await L('doc.cards()'))
            if (c.id !== card && !c.text.trim()) await L(`doc.deleteCard('${c.id}')`);
        await L('doc.dirty()');
        await L('doc.flush()');
    }
    // Compile directly first, `start()` folds errors into one status line.
    const cerr = await driver.eval(
        `(async () => { try { await __lit.game.simCall('gameStart', __lit.doc.page.source()); await __lit.game.simCall('gameStop'); return null } catch (e) { return String(e) } })()`,
        true,
    );
    if (cerr) {
        console.log('COMPILE ERROR:\n' + cerr);
        process.exitCode = 1;
    }
    let running = false;
    if (!cerr) {
        await driver.eval('__lit.game.start()', true);
        running = await driver
            .waitFor('__lit.game.frames() > 3', { timeout: 8000, label: 'running' })
            .then(() => true)
            .catch(() => false);
    }
    if (!running) {
        if (!cerr) console.log('NOT RUNNING — status:', await L('status'));
        process.exitCode = 1;
    } else {
        console.log('running; prims:', await L('game.prims()'));
        for (const a of args) {
            if (a === '--fs') {
                await driver.eval('__lit.game.fullscreen()', true);
            } else if (a.startsWith('--keys=')) {
                for (let k of a.slice(7).split(',')) {
                    // Chrome key names are capitalized (ArrowLeft, …); the
                    // app lowercases them for the game.
                    k = k.replace(/^arrow(.)/, (_, c) => 'Arrow' + c.toUpperCase());
                    const vk = { ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, ' ': 32 }[k]
                        ?? (k.length === 1 ? k.toUpperCase().charCodeAt(0) : 0);
                    const nvk = { ArrowLeft: 123, ArrowUp: 126, ArrowRight: 124, ArrowDown: 125, ' ': 49 }[k]
                        ?? vk;
                    const text = k.length === 1;
                    const def = {
                        key: k, code: k === ' ' ? 'Space' : k,
                        windowsVirtualKeyCode: vk, nativeVirtualKeyCode: nvk,
                        ...(text ? { text: k } : {}),
                    };
                    // Non-text keys (arrows, esc) go as rawKeyDown, keyDown
                    // implies character input and drops the key name.
                    await driver.send('Input.dispatchKeyEvent', {
                        type: text ? 'keyDown' : 'rawKeyDown', ...def,
                    });
                    await elapse(150, 'a held key: the game samples it over several frames');
                    await driver.send('Input.dispatchKeyEvent', { type: 'keyUp', ...def });
                }
            } else if (a.startsWith('--click=') || a.startsWith('--gclick=')) {
                let [x, y] = a.split('=')[1].split(',').map(Number);
                if (a.startsWith('--gclick=')) {
                    // game coords (y down) → client, through the display's own rect
                    const [sx, sy] = await driver.eval(`__lit.game.g2s(${x},${y})`, true);
                    x = sx;
                    y = sy;
                }
                await driver.mouse('mousePressed', x, y, { button: 'left', clickCount: 1 });
                await driver.mouse('mouseReleased', x, y, { button: 'left', clickCount: 1 });
            }
            await steps(3);
        }
        await steps(20); // let the scene settle into the screenshot
        const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
        const out = `/tmp/game-${basename(page)}.png`;
        writeFileSync(out, Buffer.from(shot.data, 'base64'));
        console.log('shot:', out, '| status:', await L('status'), '| frames:', await L('game.frames()'));
        console.log('log:', JSON.stringify(await L('game.log()')));
    }
    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 3));
} finally {
    await driver.close();
    await closeVite();
}
// vite's child and the CDP socket can keep the loop alive: leave on purpose
process.exit(process.exitCode ?? 0);
