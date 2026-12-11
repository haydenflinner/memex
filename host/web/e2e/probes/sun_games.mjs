// SUNDAY round 1c. Play the games a newcomer finds.
// For each: open page, shot idle, press g, shot running, poke inputs,
// read status/log/console-errors, stop.
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';

const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const BASE = 'http://localhost:5173/';
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${name}`);
};

const GAMES = ['pong', 'tetris', 'asteroids', 'brickbreaker', 'keys', 'treepos', 'tictactoe', 'arcade', 'caverave', 'echopiano', 'gamepad'];
const keysFor = {
    pong: ['ArrowUp', 'ArrowDown'],
    tetris: ['ArrowLeft', 'ArrowRight', 'ArrowDown', ' '],
    asteroids: ['ArrowLeft', 'ArrowRight', 'ArrowUp', ' '],
    brickbreaker: ['ArrowLeft', 'ArrowRight'],
    keys: ['a', 's', 'd'],
    tictactoe: [],
    treepos: [],
    arcade: [],
    caverave: [],
    echopiano: ['a', 's'],
    gamepad: [],
};

try {
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1440, height: 900, deviceScaleFactor: 2, mobile: false,
    });
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(1000);
    const errStart = d.consoleErrors.length;

    for (const g of GAMES) {
        const t0 = Date.now();
        const ok = await ev(`(() => { try { __lit.openPage(${JSON.stringify(g)}); return true; } catch (e) { return String(e); } })()`);
        if (ok !== true) { console.log(`\n=== ${g}: openPage threw ${ok}`); continue; }
        const opened = await d.waitFor(`__lit.doc.name() === ${JSON.stringify(g)}`, { timeout: 15000, label: `open ${g}` }).then(() => true).catch(() => false);
        if (!opened) { console.log(`\n=== ${g}: never opened (on ${await ev('__lit.doc.name()')})`); continue; }
        await sleep(900);
        console.log(`\n=== ${g} (open ${((Date.now() - t0) / 1000).toFixed(1)}s)`);
        console.log('  status:', JSON.stringify(await ev('__lit.status')), '| mode:', await ev('__lit.mode'));
        await shot(`20-${g}-idle`);

        // look for the big play button
        const btn = await ev(`(() => {
            const c = [...document.querySelectorAll('button')].filter(b => b.offsetParent).map(b => ({t: (b.title||'') + '|' + b.textContent.trim(), cls: b.className}));
            return c.filter(x => /play|run|▷|▶/i.test(x.t));
        })()`);
        console.log('  play-ish buttons:', JSON.stringify(btn));

        // press g (the documented run key)
        await d.key('g');
        await sleep(2600);
        const on = await ev('__lit.game.on()');
        console.log('  game on?', on, '| frames:', await ev('__lit.game.frames()'), '| status:', JSON.stringify(await ev('__lit.status')));
        const glog = await ev('__lit.game.log()');
        if (glog?.length) console.log('  game log:', JSON.stringify(glog.slice(-4)));
        await shot(`21-${g}-run`);

        for (const k of (keysFor[g] ?? []).slice(0, 4)) { await d.key(k); await sleep(120); }
        await sleep(900);
        const errsNow = d.consoleErrors.length;
        if (errsNow > errStart) {
            for (const e of d.consoleErrors.slice(errStart)) console.log('  console.error:', e);
        }
        // stop: esc then explicit stop for safety
        await d.key('Escape');
        await sleep(400);
        if (await ev('__lit.game.on()')) { await ev('__lit.game.stop()'); await sleep(300); }
        console.log('  stopped, on?', await ev('__lit.game.on()'));
    }
    if (d.consoleErrors.length) {
        console.log('\nALL console errors:');
        for (const e of d.consoleErrors) console.log('  -', e);
    }
} catch (e) {
    console.log('FAIL', e.message);
    await shot('99-games-fail');
} finally {
    await d.close();
}
