// Boot, open nina-235x, run a sampling heap profile for ~4 minutes.
// Whatever allocates the periodic 200-400MB spike will dominate the
// profile's allocation attribution.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { writeFileSync } from 'fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
await d.eval(`__lit.openPage('nina-235x')`, true).catch(() => {});
await sleep(5000);
console.log('page open — sampling heap for 240s');

await d.send('Performance.enable').catch(() => {});
await d.send('HeapProfiler.startSampling', { samplingInterval: 32768 });
for (let i = 0; i < 12; i++) {
    await sleep(20000);
    const m = await d.send('Performance.getMetrics').catch(() => null);
    const js = m?.metrics?.find((x) => x.name === 'JSHeapUsedSize')?.value;
    const docs = m?.metrics?.find((x) => x.name === 'Documents')?.value;
    console.log(`t+${(i + 1) * 20}s JSHeap=${((js ?? 0) / 1e6).toFixed(0)}MB docs=${docs}`);
}
const { profile } = await d.send('HeapProfiler.stopSampling');
writeFileSync('/tmp/nina-heapprof.json', JSON.stringify(profile));

// Fold the profile tree: sum sizes by function+script+line.
const agg = new Map();
const walk = (n) => {
    const cf = n.callFrame;
    const key = `${cf.functionName || '(anon)'} ${(cf.url || '').split('/').slice(-1)[0]}:${cf.lineNumber}`;
    const a = agg.get(key) ?? { self: 0, n: 0 };
    a.self += n.selfSize;
    a.n++;
    agg.set(key, a);
    for (const c of n.children ?? []) walk(c);
};
walk(profile.head);
const top = [...agg.entries()].sort((a, b) => b[1].self - a[1].self).slice(0, 30);
for (const [k, v] of top) console.log(`${(v.self / 1e6).toFixed(1).padStart(8)}MB  ${k}`);

await d.close().catch(() => {});
await closeVite();
process.exit(0);
