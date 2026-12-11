import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { join } from 'node:path';
import { createServer } from 'node:net';
const web = new URL('../..', import.meta.url).pathname;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch({ headless: true });
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    const L = (e) => driver.eval(`window.__lit.${e}`);
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await driver.waitFor(`__lit.cards.some(c => c.text.includes('PADDLE_H'))`, { timeout: 30000 });
    await L(`debug.toggle()`);
    await driver.waitFor('__lit.debug.on()', { timeout: 15000 });
    for (let i = 0; i < 3; i++) await L('debug.stepFrame()');
    const bp = await driver.eval(`(() => {
        const card = __lit.cards.find(c => c.kind === 'code' && c.text.includes('w.b + w.v'));
        const line = card.text.split('\\n').findIndex(l => l.includes('w.b + w.v')) + 1;
        __lit.debug.bp(card.id, line);
        return { line };
    })()`);
    await L('debug.cont()');
    console.log('after cont: line', await L('debug.line()'), 'frames', await L('debug.frames()'));
    console.log('resolve w:', JSON.stringify(await L(`debug.resolve('w')`))?.slice(0, 200));
    const before = await L('debug.frames()');
    await driver.eval(`(() => {
        const card = __lit.cards.find(c => c.kind === 'code' && c.text.includes('PADDLE_H = 110'));
        const v = __lit.cmView(card.id);
        const t = v.state.doc.toString();
        const at = t.indexOf('PADDLE_H = 110.0');
        v.dispatch({ changes: { from: at, to: at + 'PADDLE_H = 110.0'.length, insert: 'PADDLE_H = 140.0' } });
    })()`);
    await sleep(300);
    console.log('doc ok:', await driver.eval(`__lit.doc.source().includes('PADDLE_H = 140.0')`));
    for (let i = 0; i < 30; i++) { await sleep(300); if ((await L('debug.frames()')) === before) break; }
    console.log('after: frames', await L('debug.frames()'), '| on', await L('debug.on()'), '| status', (await L('debug.status()'))?.slice(0, 90));
    const specs = await L('debug.specs()');
    console.log('specs:', specs?.length, JSON.stringify((specs ?? []).filter(s => s.kind === 'rect').map(r => [Math.round(r.x), Math.round(r.h)])));
} finally { driver.close(); closeVite(); }
