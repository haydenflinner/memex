// repro: start pong → reload page → is the indicator stale?
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const SNAP = `({
    on: __lit.game.on(), frames: __lit.game.frames(),
    tiles: __lit.game.tiles(), canvas: __lit.game.canvas(),
    status: __lit.status, hash: location.hash,
})`;
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(800);
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 30000 });
    await sleep(400);
    if (!(await ev(`__lit.game.on()`))) await ev(`__lit.game.start()`);
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 5`, { timeout: 30000 });
    console.log('before reload:', JSON.stringify(await ev(SNAP)));
    // full reload, what vite does when it can't hot-replace
    await d.send('Page.reload', { ignoreCache: false });
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(2500);
    console.log('after reload :', JSON.stringify(await ev(SNAP)));
    await sleep(3000);
    console.log('after +3s    :', JSON.stringify(await ev(SNAP)));
} finally {
    await d.close();
    await closeVite();
}
