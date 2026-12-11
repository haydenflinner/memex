// diag: read __lit.perf(), is the rAF loop running but slow?
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1500);
    console.log('perf1:', JSON.stringify(await ev(`__lit.perf()`)));
    await ev(`__lit.perfReset()`);
    await sleep(3000);
    console.log('perf2 (3s window):', JSON.stringify(await ev(`__lit.perf()`)));
} finally {
    await d.close();
    await closeVite();
}
