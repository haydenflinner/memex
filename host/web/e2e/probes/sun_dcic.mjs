// follow-up: the clash sweep died on `dcic`. SetView → pushView NPE
// (`canvas.width` on null). Reproduce + characterize.
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';
const OUT = '/tmp/sun';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(800);
    await ev(`__lit.openPage('dcic')`);
    const opened = await d.waitFor(`__lit.doc.name() === 'dcic'`, { timeout: 20000 }).then(() => true).catch(() => false);
    console.log('opened?', opened, '| now on:', await ev('__lit.doc.name()').catch(() => 'eval-dead'));
    await sleep(1500);
    console.log('cards:', await ev('__lit.cards.length').catch((e) => 'eval-dead: ' + e.message));
    console.log('canvas in dom?', await ev(`!!document.querySelector('canvas')`));
    try {
        await ev(`__lit.setView(48, 24, 0.62)`);
        console.log('setView ok');
    } catch (e) {
        console.log('setView threw:', e.message);
    }
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/40-dcic.png`, Buffer.from(s.data, 'base64'));
    console.log('shot 40-dcic');
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
} finally {
    await d.close();
}
