// Scratch: screenshot the games menu with the theme session running.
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
    await driver.eval(`__lit.openPage('games')`, true);
    await driver.waitFor(`__lit.doc.name() === 'games'`, { timeout: 15000 });
    await driver.waitFor(`__lit.game.on() && __lit.game.frames() > 30`, {
        timeout: 15000,
        label: 'theme playing on the menu',
    });
    await sleep(1200); // let a few steps + bursts land
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/theme.png', Buffer.from(shot.data, 'base64'));
    console.log('tiles:', await driver.eval(`JSON.stringify(__lit.game.tiles())`, true));
    console.log('log:', JSON.stringify((await driver.eval('__lit.game.log()', true)).slice(-8)));
} finally {
    await driver?.close();
    closeVite();
}
