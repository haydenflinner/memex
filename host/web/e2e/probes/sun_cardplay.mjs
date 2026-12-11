// sanity: .cardplay on a `use game` card, .blankhint on a fresh page,
// draw-mode dblclick → new card under the cursor tool.
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';
const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${name}`);
};
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(800);

    // ——— 1 · a `use game` page at rest wears .cardplay on the card ———
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await sleep(800);
    const cp = await ev(`(() => { const b = document.querySelector('.cardplay'); if (!b) return null; const r = b.getBoundingClientRect(); return { rect: r.toJSON(), text: b.textContent, pe: getComputedStyle(b).pointerEvents }; })()`);
    console.log('cardplay:', JSON.stringify(cp));
    if (cp) await d.clickQuery(`document.querySelector('.cardplay')`);
    await sleep(3000);
    console.log('after click: on?', await ev('__lit.game.on()'), 'frames:', await ev('__lit.game.frames()'), 'status:', JSON.stringify(await ev('__lit.status')));
    console.log('cardplay while running:', await ev(`!!document.querySelector('.cardplay')`));
    await shot('40-cardplay-running');
    // esc stops → chip returns
    await ev(`document.body.focus()`);
    await d.key('Escape');
    await sleep(800);
    console.log('after esc: on?', await ev('__lit.game.on()'), 'cardplay back:', await ev(`!!document.querySelector('.cardplay')`));
    // a non-game page has no chip
    await ev(`__lit.openPage('help')`);
    await d.waitFor(`__lit.doc.name() === 'help'`, { timeout: 15000 });
    await sleep(600);
    console.log('help cardplay (want false):', await ev(`!!document.querySelector('.cardplay')`));

    // ——— 2 · fresh page: blankhint ghost, click → caret in a card ———
    const name = `zz-fresh-${Date.now().toString(36)}`;
    await ev(`__lit.openPage(${JSON.stringify(name)})`);
    await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 15000 });
    await sleep(800);
    const bh = await ev(`(() => { const b = document.querySelector('.blankhint'); if (!b) return null; const r = b.getBoundingClientRect(); return r.toJSON(); })()`);
    console.log('blankhint:', JSON.stringify(bh));
    await shot('41-blankhint');
    if (bh) await d.clickQuery('document.querySelector(".blankhint")');
    await sleep(600);
    console.log('after ghost click: mode:', await ev('__lit.mode'), 'cards:', await ev('__lit.cards.length'));
    await d.type('let ghost = 7');
    await sleep(700);
    console.log('after typing: blankhint (want false):', await ev(`!!document.querySelector('.blankhint')`), 'mode:', await ev('__lit.mode'));

    // ——— 3 · draw-mode dblclick on blank paper → new card (cursor tool) ———
    await ev(`__lit.mode = 'draw'; __lit.tool = 'cursor'`);
    await sleep(400);
    // center the camera on an empty plane spot so the click lands on canvas
    await ev(`__lit.centerOn(1200, 1600)`);
    await sleep(400);
    const pt = await ev(`__lit.p2s(1200, 1600)`);
    console.log('click pt:', JSON.stringify(pt), 'at:', await ev(`__lit.at(${pt[0]}, ${pt[1]})`));
    await d.click(pt[0], pt[1]);
    await d.click(pt[0], pt[1], { clickCount: 2 });
    await sleep(800);
    console.log('after dblclick: mode:', await ev('__lit.mode'), 'cards:', await ev('__lit.cards.length'));
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
} finally {
    await d.close();
}
