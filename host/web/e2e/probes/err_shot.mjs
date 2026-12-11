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
const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await driver.waitFor(`!!document.querySelector('.cm-content')`, { timeout: 8000 });
    await driver.eval(`__lit.mode = 'edit'`);
    await driver.eval(`document.querySelector('.cm-content').focus()`);
    await driver.key('a', { modifiers: 4 }); // select all
    await driver.type('let a = 1;\nlet b = nosuch + 2;\nlet c = 3;');
    await driver
        .waitFor(`!!document.querySelector('.cm-errline')`, { timeout: 6000, label: 'errline' })
        .catch(() => console.log('no errline'));
    await sleep(300);
    const clip = await driver.eval(`(() => {
        const el = document.querySelector('.cm-errline');
        const r = (el?.closest('.card') ?? el).getBoundingClientRect();
        return { x: Math.max(0, r.left - 8), y: Math.max(0, r.top - 8),
                 width: Math.min(r.width + 16, 900), height: Math.min(r.height + 16, 300), scale: 2 };
    })()`);
    const shot = await driver.send('Page.captureScreenshot', { format: 'png', clip });
    writeFileSync('/tmp/err-card.png', Buffer.from(shot.data, 'base64'));
    console.log('clip:', JSON.stringify(clip));
    console.log('errline text:', await driver.eval(`document.querySelector('.cm-errline')?.textContent`));
} finally {
    driver.close();
    closeVite();
}
