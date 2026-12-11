// smoke: open ce-vs-mse, walk all four cases end to end, watch for
// page errors (a broken step in the new "loop" case would raise)
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1000);
    await ev(`__lit.openPage('ce-vs-mse')`);
    await d.waitFor(`__lit.doc.name() === 'ce-vs-mse'`, { timeout: 15000 });
    await sleep(800);

    // walk every step of every case (belt 9, curves 9, compass 3, loop 8)
    for (let i = 0; i < 40; i++) {
        await d.key('ArrowRight');
        await sleep(90);
        if (i % 10 === 9) {
            await d.key('n');
            await sleep(300);
        }
    }
    await sleep(500);
    const errs = (d.consoleErrors ?? []).filter((e) => !/fetch|network|CORS/i.test(e));
    console.log(errs.length ? `FAIL — ${errs.join('\n')}` : 'ok  ce-vs-mse: all cases stepped, no errors');
    process.exitCode = errs.length ? 1 : 0;
} finally {
    await d.close();
    await closeVite();
}
