// Scratch: verify the checks report on a game page, no phantom compile
// error, and it dims (stale) once the source is edited.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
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
    await driver.waitFor(`!!__lit.report`, { timeout: 15000 });

    const r1 = await driver.eval(`JSON.stringify({ summary: __lit.report?.summary, stale: __lit.reportStale })`);
    console.log('initial report:', r1);
    if (r1.includes('compile error')) throw new Error('phantom compile error still present');

    // Edit a card → report should go stale.
    await driver.eval(`__lit.mode = 'edit'`);
    await driver.eval(`document.querySelector('.cm-content').focus()`);
    await driver.type(' ');
    await sleep(300);
    const r2 = await driver.eval(`JSON.stringify({ stale: __lit.reportStale })`);
    console.log('after edit:', r2);
    if (!r2.includes('true')) throw new Error('report did not go stale on edit');

    // Re-run checks → fresh, unstale.
    await driver.clickEl('button[aria-label="run checks"]');
    await sleep(600);
    const r3 = await driver.eval(`JSON.stringify({ summary: __lit.report?.summary, stale: __lit.reportStale })`);
    console.log('after re-run:', r3);
    if (r3.includes('true')) throw new Error('report still stale after re-run');

    console.log('ok checks report correct + staleness works');
} finally {
    driver.close();
    closeVite();
}
