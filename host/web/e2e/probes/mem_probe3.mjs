// Soak: open nina-235x, sample js heap + wasm heaps + a Debugger.pause
// stack every 20s for ~10min. Stack dumps name whatever's hot.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--js-flags=--expose-gc'] });
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });

const pauses = [];
d.ws.addEventListener('message', (ev) => {
    const m = JSON.parse(ev.data);
    if (m.method === 'Debugger.paused') pauses.push(m.params);
});
await d.send('Debugger.enable');

const SAMPLE = `(async () => {
    globalThis.gc?.();
    const wh = __lit.wasmHeaps ? await __lit.wasmHeaps() : null;
    return {
        js: +(performance.memory.usedJSHeapSize / 1e6).toFixed(1),
        dom: document.getElementsByTagName('*').length,
        wh,
        page: __lit.shelf?.names?.[__lit.pageId] ?? __lit.pageId,
    };
})()`;

const t0 = Date.now();
async function cycle() {
    const v = await d.eval(SAMPLE, true).catch((e) => ({ err: String(e).slice(0, 90) }));
    console.log(`t+${Math.round((Date.now() - t0) / 1000)}s`, JSON.stringify(v));
    // a quick pause/resume samples whatever JS is on the stack
    pauses.length = 0;
    await d.send('Debugger.pause').catch(() => {});
    const tp = Date.now();
    while (!pauses.length && Date.now() - tp < 1500) await sleep(60);
    const p = pauses.shift();
    if (p) {
        const top = p.callFrames
            .slice(0, 6)
            .map((f) => `${f.functionName || '·'}@${(f.url.split('/').pop() || '').split('?')[0]}:${f.location.lineNumber}`)
            .join(' ‹ ');
        console.log(`   stack: ${top}`);
        await d.send('Debugger.resume').catch(() => {});
    }
}

await cycle();
await d.eval(`__lit.openPage('nina-235x')`, true).catch((e) => console.log('open err', e));
await sleep(5000);
for (let i = 0; i < 28; i++) {
    await sleep(20000);
    await cycle();
}
await d.close().catch(() => {});
await closeVite();
process.exit(0);
