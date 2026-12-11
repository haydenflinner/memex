// Scratch: screenshot the tiled game grid.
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
    // ▷ → ⧉ all, tiled (first row)
    await driver.eval(`document.querySelector('.playwrap .tb').click()`);
    await driver.waitFor(`document.querySelector('.playmenu')`, { timeout: 8000 });
    await driver.key('Enter');
    await driver.waitFor(`__lit.game.tiles().length >= 5 && __lit.game.frames() > 5`, {
        timeout: 20000,
        label: 'all games tiled',
    });
    await sleep(800);
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/tiles.png', Buffer.from(shot.data, 'base64'));
    console.log('tiles:', await driver.eval(`__lit.game.tiles().map(t=>t.name).join(',')`, true));
    // Fullscreen, tiles stretched across the window.
    await driver.eval(`__lit.game.fullscreen()`, true);
    await sleep(800);
    const shot2 = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/tiles_fs.png', Buffer.from(shot2.data, 'base64'));
    // Focus a tile, click its centre, look for the ring.
    const rects = await driver.eval('__lit.game.tileRects()', true);
    const rr = await driver.eval('__lit.game.rootRect()', true);
    const t = rects[1];
    await driver.click(
        rr.x + ((t.x + t.w / 2) / 1280) * rr.width,
        rr.y + ((t.y + t.h / 2) / 720) * rr.height,
    );
    await sleep(500);
    console.log('focus:', await driver.eval('__lit.game.focus()', true));
    const shot3 = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/tiles_focus.png', Buffer.from(shot3.data, 'base64'));
} finally {
    await driver?.close();
    closeVite();
}
