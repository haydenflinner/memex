// Crash-loop probe: open nina-235x, watch for targetCrashed, log every
// console line, sample heaps at 5s so the pre-crash trajectory shows.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });

d.ws.addEventListener('message', (ev) => {
    const m = JSON.parse(ev.data);
    if (m.method === 'Inspector.targetCrashed' || m.method === 'Target.targetCrashed')
        console.log('!!! TARGET CRASHED');
    if (m.method === 'Log.entryAdded') {
        const e = m.params.entry;
        if (e.level === 'error' || e.level === 'warning')
            console.log(`  log[${e.level}] ${String(e.text).slice(0, 160)}`);
    }
    if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error')
        console.log('  console.error:', JSON.stringify(m.params.args?.[0]?.value ?? m.params.args?.[0]?.description ?? '').slice(0, 160));
});
await d.send('Inspector.enable').catch(() => {});

const t0 = Date.now();
await d.eval(`__lit.openPage('nina-235x')`, true).catch(() => {});
for (let i = 0; i < 180; i++) {
    await sleep(5000);
    const v = await d
        .eval(`(async()=>({js:+(performance.memory.usedJSHeapSize/1e6).toFixed(0), wh: __lit.wasmHeaps?await __lit.wasmHeaps():null, status:__lit.status, err:__litErr||undefined}))()`, true)
        .catch((e) => ({ err: String(e).slice(0, 100) }));
    console.log(`t+${Math.round((Date.now() - t0) / 1000)}s`, JSON.stringify(v));
    while (d.consoleErrors.length) console.log('  cerr:', d.consoleErrors.shift());
}
await d.close().catch(() => {});
await closeVite();
process.exit(0);
