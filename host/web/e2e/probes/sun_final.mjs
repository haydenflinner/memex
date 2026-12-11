// last sweep items: f fullscreen, #/name hash nav, a running slide deck
// (mimas), portal tool (o drag), and a book's ⇥ step-through.
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';
const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const shot = async (n) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${n}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${n}`);
};
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(900);

    // slide deck running
    await ev(`__lit.openPage('mimas')`);
    await d.waitFor(`__lit.doc.name() === 'mimas'`, { timeout: 20000 });
    await sleep(700);
    await d.key('g');
    await d.waitFor('__lit.game.on()', { timeout: 10000 });
    await sleep(2500);
    await shot('60-mimas-run');
    // advance the deck →
    await d.key('ArrowRight');
    await sleep(1600);
    await shot('61-mimas-slide2');
    console.log('mimas deck frames:', await ev('__lit.game.frames()'));
    // fullscreen
    await d.key('f');
    await sleep(900);
    console.log('fullscreen?', await ev('__lit.game.fs()'));
    await shot('62-fullscreen');
    await d.key('f');
    await sleep(600);
    await ev('__lit.game.stop()');

    // hash nav: does opening a page write the URL? does #/name open it?
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await sleep(1200);
    console.log('url after open:', await ev('location.href'));
    await d.navigate('http://localhost:5173/#/tetris');
    await sleep(300);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await d.waitFor(`__lit.doc.name() === 'tetris'`, { timeout: 20000 }).catch(() => {});
    console.log('#/tetris →', await ev('__lit.doc.name()'));

    // portal tool: o-drag a portal rect on a scratch page → portal card
    await ev(`__lit.openPage('sun-final-scratch')`);
    await d.waitFor(`__lit.doc.name() === 'sun-final-scratch'`, { timeout: 20000 });
    await sleep(600);
    await d.key('o');
    await sleep(400);
    console.log('tool:', await ev('__lit.tool'));
    const n0 = await ev('__lit.cards.length');
    await d.stroke([[300, 550], [300, 620], [380, 700], [460, 760]], { stepMs: 20 });
    await sleep(1500);
    const n1 = await ev('__lit.cards.length');
    console.log(`portal drag: cards ${n0} → ${n1}`);
    await shot('63-portal');

    // ⇥/⇤ book step: on help-cards, ] should step to next help leaf
    await ev(`__lit.openPage('help-cards')`);
    await d.waitFor(`__lit.doc.name() === 'help-cards'`, { timeout: 20000 });
    await sleep(500);
    await d.key(']');
    await sleep(1000);
    console.log('] steps →', await ev('__lit.doc.name()'));

    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
    await shot('99-final-fail');
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} finally {
    await d.close();
}
