// Longer soak: open nina-235x, sample JS heap + DOM + frames every 30s
// for ~12min. Renderer RSS sampled externally (see ps loop). Reloads
// show up as __lit vanishing.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });

const SAMPLE = `(() => {
    globalThis.gc?.();
    return {
        js: +(performance.memory.usedJSHeapSize / 1e6).toFixed(1),
        cards: __lit.cards?.length,
        dom: document.getElementsByTagName('*').length,
        frames: document.querySelectorAll('iframe').length,
        page: __lit.shelf?.names?.[__lit.pageId] ?? __lit.pageId,
        watches: __lit.shellWatches ? __lit.shellWatches.size : undefined,
    };
})()`;

const t0 = Date.now();
const sample = async (tag) => {
    const v = await d.eval(SAMPLE).catch((e) => ({ err: String(e).slice(0, 80) }));
    console.log(`t+${Math.round((Date.now() - t0) / 1000)}s ${tag}`, JSON.stringify(v));
};

await sample('boot');
await d.eval(`__lit.openPage('nina-235x')`, true).catch((e) => console.log('open err', e));
await sleep(5000);
for (let i = 0; i < 24; i++) {
    await sleep(30000);
    await sample(`s${i}`);
}
await d.close().catch(() => {});
await closeVite();
process.exit(0);
