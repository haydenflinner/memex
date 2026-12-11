// Regression probe for the tour OOM (3J72472): a `use host` driver
// session runs via vm.debug_step, which never collected, so every value
// the program dropped stayed in the GC arena until the wasm memory grew
// out. This driver allocates a list per tick; usedJSHeapSize must stay
// flat rather than climb linearly.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;

const CHURN = `use game;
use host;
let junk = "";
while !game::quitting() {
    // garbage every tick, uncollected, this is the leak
    let bits = [junk, junk, junk, junk, junk];
    junk = f"{bits.len()} {game::input().dt}";
    game::yield_frame();
}`;

const heapMB = async () =>
    (await ev(`performance.memory ? Math.round(performance.memory.usedJSHeapSize / 1048576) : -1`));

try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(800);

    await ev(`__lit.tour.start(${JSON.stringify(CHURN)})`);
    await d.waitFor(`__lit.tour.on()`, { timeout: 15000, label: 'driver up' });

    // warm up ~20s, then compare two readings a minute of churn apart
    await sleep(20000);
    const mid = await heapMB();
    await sleep(40000);
    const end = await heapMB();
    console.log(`  heap ${mid}MB -> ${end}MB over 40s of per-tick churn`);
    // generous bound (page churn/typesetting shares this heap) but a
    // linear alloc-per-tick leak blows straight through it
    if (end - mid > 80) {
        console.log('  FAIL heap still climbing — collection not running on the step path');
        ok = false;
    } else {
        console.log('  ok heap bounded on the step path');
    }
    await ev(`__lit.tour.stop()`);
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
