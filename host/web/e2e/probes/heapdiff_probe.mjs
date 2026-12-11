// Decisive leak hunt: heap snapshot at t0 and t0+5min on nina-235x,
// then diff retained sizes by (type,name,script,line).
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { createWriteStream } from 'fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
await d.eval(`__lit.openPage('nina-235x')`, true).catch(() => {});
await sleep(8000);
console.log('page open');

await d.send('HeapProfiler.enable');
const chunks = { cur: [] };
d.ws.addEventListener('message', (ev) => {
    const m = JSON.parse(ev.data);
    if (m.method === 'HeapProfiler.addHeapSnapshotChunk') chunks.cur.push(m.params.chunk);
    if (m.method === 'HeapProfiler.reportHeapSnapshotProgress' && m.params.finished) {
        /* progress events; chunk flush happens with the result */
    }
});

async function snap(path) {
    chunks.cur = [];
    await d.eval('globalThis.gc && gc()').catch(() => {});
    const p = d.send('HeapProfiler.takeHeapSnapshot', {}, { timeout: 300000 });
    await p;
    const w = createWriteStream(path);
    for (const c of chunks.cur) w.write(c);
    w.end();
    await new Promise((r) => w.on('finish', r));
    console.log('snapshot →', path, (chunks.cur.join('').length / 1e6).toFixed(0) + 'MB json');
}

await snap('/tmp/snap-a.json');
for (let i = 0; i < 10; i++) {
    await sleep(30000);
    const v = await d
        .eval('performance.memory ? (performance.memory.usedJSHeapSize/1e6)|0 : -1')
        .catch(() => 'stuck');
    console.log(`t+${(i + 1) * 30}s js=${v}MB`);
}
await snap('/tmp/snap-b.json');
await d.close().catch(() => {});
await closeVite();
process.exit(0);
