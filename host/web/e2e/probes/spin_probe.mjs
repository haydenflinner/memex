// One-off probe: boot the app, wait for the renderer to start
// spinning, then Debugger.pause + dump the JS stack a few times.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
await d.navigate(BASE);
await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
console.log('app up');

// arm the debugger BEFORE the spin: Debugger.pause interrupts JS at the
// next safepoint even while the main thread is busy.
const pauses = [];
d.addEventListener?.('Debugger.paused', (m) => pauses.push(m));
// ws onmessage is wired inside Driver; hook raw by wrapping send path.
// Simpler: register our own listener on the socket.
const raw = d.ws;
raw.addEventListener('message', (ev) => {
    const m = JSON.parse(ev.data);
    if (m.method === 'Debugger.paused') pauses.push(m.params);
});
await d.send('Debugger.enable');

for (let i = 0; i < 8; i++) {
    await d.send('Debugger.pause').catch(() => {});
    const t0 = Date.now();
    while (!pauses.length && Date.now() - t0 < 4000) await sleep(100);
    const p = pauses.shift();
    if (!p) {
        console.log(`--- pause ${i}: no pause event in 4s (thread may be in wasm/idle)`);
    } else {
        console.log(`--- pause ${i} (${p.callFrames.length} frames):`);
        for (const f of p.callFrames.slice(0, 18)) {
            const loc = `${f.url.split('/').slice(-1)[0]}:${f.location.lineNumber}`;
            console.log(`    ${f.functionName || '(anon)'}  ${loc}`);
        }
        await d.send('Debugger.resume').catch(() => {});
    }
    await sleep(1500);
}
await d.close().catch(() => {});
await closeVite();
process.exit(0);
