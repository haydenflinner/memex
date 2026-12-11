// Scratch: screenshot a sprite card frame on the asteroids page.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch({ headless: true });
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('asteroids')`, true);
    await driver.waitFor(`__lit.doc.name() === 'asteroids'`, { timeout: 15000 });
    // Frame live_ship's art; draw-mode shows the dashed frame + caption.
    await driver.eval(`(() => {
        const id = __lit.doc.addCard(1100, 250, 110, 'sprite', 'ship');
        __lit.doc.setCardRect(id, 1100, 250, 110, 100);
        __lit.doc.dirty();
        __lit.syncCards();
    })()`);
    await sleep(400);
    // Centre the ship frame, pan enters the affine linearly, so add the
    // measured css-px delta (×dpr) to the current pan.
    await driver.eval(`__lit.setView(0, 0, 1.5)`);
    await sleep(300);
    const pan = await driver.eval(`(() => {
        const cnv = document.querySelector('canvas');
        const dpr = window.devicePixelRatio || 1;
        const [sx, sy] = __lit.p2s(1155, 300); // css px under current view
        return [(cnv.width / dpr / 2 - sx) * dpr, (cnv.height / dpr / 2 - sy) * dpr];
    })()`, true);
    await driver.eval(`__lit.setView(${pan[0]}, ${pan[1]}, 1.5)`);
    await sleep(400);
    console.log('p2s after:', await driver.eval(`__lit.p2s(1155, 300)`, true));
    const shot1 = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/sprite_draw.png', Buffer.from(shot1.data, 'base64'));
    // Edit mode: name input + resize grip.
    await driver.eval(`window.__lit.mode = 'edit'`);
    await sleep(400);
    const shot2 = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/sprite_edit.png', Buffer.from(shot2.data, 'base64'));
    console.log('shot draw + edit');
} finally {
    await driver.close();
    closeVite();
}
