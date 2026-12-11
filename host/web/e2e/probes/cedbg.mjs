import { Driver } from '../drive.js';
import { serve } from '../serve.js';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await ev(`__lit.openPage('ce-vs-mse')`);
    await d.waitFor(`__lit.doc.name() === 'ce-vs-mse'`, { timeout: 15000 });
    await sleep(1500);
    await ev(`__lit.game.start()`);
    await sleep(3000);
    console.log(await ev(`({ on: __lit.game.on(), frames: __lit.game.frames(), status: __lit.status, err: __lit.error ?? null, log: (__lit.game.log?.() ?? []).slice(-5) })`));
} finally {
    for (const err of d.consoleErrors ?? []) console.log('console.error:', err);
    await d.close();
    await close();
}
