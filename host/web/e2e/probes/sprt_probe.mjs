// smoke: open sprt, walk all three cases end to end, watch for
// page errors (a broken step in the walk/ladder/race draws would raise)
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
    await ev(`__lit.openPage('sprt')`);
    await d.waitFor(`__lit.doc.name() === 'sprt'`, { timeout: 15000 });
    await sleep(800);

    // walk every step of every case (walk 23, ladder 5, race 3) with slack
    for (let i = 0; i < 80; i++) {
        await d.key('ArrowRight');
        await sleep(90);
        if (i % 25 === 24) {
            await d.key('n');
            await sleep(300);
        }
    }
    // exercise reset + case wraparound
    await d.key('r');
    await sleep(300);
    await d.key('n');
    await sleep(400);
    await sleep(400);
    const errs = (d.consoleErrors ?? []).filter((e) => !/fetch|network|CORS/i.test(e));
    console.log(errs.length ? `FAIL — ${errs.join('\n')}` : 'ok  sprt: all cases stepped, no errors');
    process.exitCode = errs.length ? 1 : 0;
} finally {
    await d.close();
    await closeVite();
}
