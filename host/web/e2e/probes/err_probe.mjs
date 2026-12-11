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
    await driver.eval(`__lit.openPage('errprobe')`, true);
    await driver.waitFor(`__lit.doc.name() === 'errprobe'`, { timeout: 15000 });
    await driver.waitFor(`!!document.querySelector('.cm-content')`, { timeout: 8000 });
    await driver.eval(`__lit.mode = 'edit'`);
    await driver.clickEl('.cm-content');
    await driver.type('let a = 1;\nlet b = nosuch + 2;\nlet c = 3;');
    await sleep(1600);
    console.log('card text:', JSON.stringify(await driver.eval(`__lit.doc.cards()[0].text`)));
    console.log('status:', JSON.stringify(await driver.eval('__lit.status')));
    console.log('errline?', await driver.eval(`!!document.querySelector('.cm-errline')`));
    console.log('cm classes:', await driver.eval(
        `[...document.querySelectorAll('.cm-line')].map(l => l.className).join(' | ')`));
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/err-probe.png', Buffer.from(shot.data, 'base64'));
    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon/i.test(e));
    if (errs.length) console.log('CONSOLE:', errs.slice(0, 5));
} finally {
    driver.close();
    closeVite();
}
