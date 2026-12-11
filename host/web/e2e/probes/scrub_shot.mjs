// Scratch: screenshot the number preview + color tooltip.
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

const driver = await Driver.launch({ headless: false });
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await driver.waitFor(`!!document.querySelector('.cm-line')`, { timeout: 8000 });
    await sleep(500);
    await driver.eval(`__lit.mode = 'edit'`);

    const at = async (needle) => driver.eval(`(() => {
        const card = __lit.doc.cards().find(c => c.text.includes(${JSON.stringify('X')}.replace('X', '') + '${''}' || c.text.includes('${''}'))) 
    })()`);
    const p = await driver.eval(`(() => {
        const card = __lit.doc.cards().find(c => c.text.includes('960.0'));
        const view = __lit.cmView(card.id);
        const i = card.text.indexOf('960.0');
        const co = view.coordsAtPos(i + 2);
        return { x: (co.left + co.right) / 2, y: (co.top + co.bottom) / 2 };
    })()`);
    await driver.mouse('mouseMoved', p.x, p.y, { buttons: 0 });
    await sleep(400);
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/numtip.png', Buffer.from(shot.data, 'base64'));

    const pc = await driver.eval(`(() => {
        const card = __lit.doc.cards().find(c => c.text.includes('#e2554a'));
        const view = __lit.cmView(card.id);
        const i = card.text.indexOf('#e2554a');
        const co = view.coordsAtPos(i + 3);
        return { x: (co.left + co.right) / 2, y: (co.top + co.bottom) / 2 };
    })()`);
    await driver.mouse('mouseMoved', pc.x, pc.y, { buttons: 0 });
    await sleep(800);
    const shot2 = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/colortip.png', Buffer.from(shot2.data, 'base64'));
    console.log('shots written');
} finally {
    driver.close();
    closeVite();
}
