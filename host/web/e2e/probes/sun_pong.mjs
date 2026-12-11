// follow-up: why didn't `g` start pong? where is .bigplay?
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
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await sleep(800);
    const bp = await ev(`(() => { const b = document.querySelector('.bigplay'); if (!b) return null; const r = b.getBoundingClientRect(); return {rect: r.toJSON(), display: getComputedStyle(b).display, opacity: getComputedStyle(b).opacity, vis: getComputedStyle(b).visibility}; })()`);
    console.log('bigplay:', JSON.stringify(bp));
    // click it directly
    if (bp) await d.clickQuery(`document.querySelector('.bigplay')`);
    await sleep(2500);
    console.log('after click: on?', await ev('__lit.game.on()'), 'frames:', await ev('__lit.game.frames()'), 'status:', JSON.stringify(await ev('__lit.status')));
    console.log('rep error:', JSON.stringify(await ev('__lit.game.rep()')).slice(0, 500));
    await shot('22-pong-clicked');
    // now the 'g' key with focus on body
    if (!(await ev('__lit.game.on()'))) {
        await ev('document.body.focus()');
        await d.key('g');
        await sleep(2000);
        console.log('after g: on?', await ev('__lit.game.on()'), 'status:', JSON.stringify(await ev('__lit.status')));
    }
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
} finally {
    await d.close();
}
