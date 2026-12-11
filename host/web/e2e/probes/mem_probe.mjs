// Memory observation probe: boot, open nina-235x, sample heaps on a
// timer. --expose-gc lets us measure live heap, not garbage-in-flight.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
console.log('app up — opening nina-235x');

const SAMPLE = `(() => {
    globalThis.gc?.();
    return {
        js: +(performance.memory.usedJSHeapSize / 1e6).toFixed(1),
        jsTotal: +(performance.memory.totalJSHeapSize / 1e6).toFixed(1),
        wasmMB: __lit.wasmHeapMB ? parseInt(__lit.wasmHeapMB(), 10) : null,
        cards: __lit.cards?.length,
        dom: document.getElementsByTagName('*').length,
        page: __lit.shelf?.names?.[__lit.pageId] ?? __lit.pageId,
        docs: undefined,
    };
})()`;

const sample = async (tag) => {
    const v = await d.eval(SAMPLE).catch((e) => ({ err: String(e).slice(0, 80) }));
    console.log(`${new Date().toISOString().slice(11, 19)} ${tag}`, JSON.stringify(v));
};

await sample('boot');
await d.eval(`__lit.openPage('nina-235x')`, true).catch((e) => console.log('open err', e));
await sleep(3000);
await sample('opened');

for (let i = 0; i < 16; i++) {
    await sleep(20000);
    await sample(`t+${(i + 1) * 20}s`);
}
await d.close().catch(() => {});
await closeVite();
process.exit(0);
