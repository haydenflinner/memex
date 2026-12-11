/** H4, group alpha as an offscreen layer, and the paint cost of the game
 *  track. (1) A game fades a group of two overlapping squares to 0.5:
 *  the overlap and a single square read the same colour (no seam).
 *  (2) The `draw` stage (gameloop's paint of a frame's prims, perf ring)
 *  for `pong` and `asteroids`, mean and p95 ms over ~5 s of play, and the
 *  same for a game drawing one faded group per frame against the same
 *  game with no fade. Print `PAINT name mean p95 n` lines for the devlog. */
// r[verify page.scene.layer]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const ONLY = process.argv.includes('--paint-only');

const fadeGame = (alpha) => `use game;
fn init() -> int { 0 }
fn tick(w, i) -> int { w + 1 }
fn draw(w) {
    game::rect(0.0px, 0.0px, 960.0px, 720.0px, "#000000", null, 0.0px);
    game::push_alpha(${alpha});
    game::rect(300.0px, 300.0px, 200.0px, 200.0px, "#ffffff", null, 0.0px);
    game::rect(400.0px, 300.0px, 200.0px, 200.0px, "#ffffff", null, 0.0px);
    game::pop_alpha();
}`;

async function paintStats(label, seconds = 5) {
    await driver.eval(`__lit.perfReset()`);
    await sleep(seconds * 1000);
    const durs = JSON.parse(await driver.eval(`JSON.stringify((__lit.trace.dump(${seconds}) || []).filter((e) => e.name === 'draw').map((e) => e.dur ?? 0))`));
    durs.sort((a, b) => a - b);
    const mean = durs.reduce((a, b) => a + b, 0) / Math.max(1, durs.length);
    const p95 = durs[Math.floor(durs.length * 0.95)] ?? 0;
    console.log(`PAINT ${label} mean ${mean.toFixed(4)} p95 ${p95.toFixed(4)} n ${durs.length}`);
    return { mean, p95, n: durs.length };
}

async function runPage(name) {
    await driver.openPage(name, { listed: true });
    await driver.eval(`__lit.game.on() ? true : __lit.cmd.run('game.run')`);
    await driver.waitFor(`__lit.game.on()`, { timeout: 30000, label: `${name} running` });
    await sleep(1500);
}

async function runSource(src) {
    const name = `h4-layer-${Date.now() % 100000}`;
    await driver.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`, true);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: 'fresh page' });
    await driver.eval(`(() => { const d = __lit.doc; for (const c of d.cards()) d.deleteCard(c.id); d.addCard(48, 48, 600, 'code', ${JSON.stringify(src)}); d.dirty(); __lit.syncCards(); __lit.kick(); })()`);
    await sleep(1500);
    // the first start after boot can land before the page's cards do:
    // ask again, as a user pressing ▶ twice would
    let on = false;
    for (let k = 0; k < 4 && !on; k++) {
        await driver.eval(`__lit.cmd.run('game.run')`);
        on = await driver.holds(`__lit.game.on()`, { timeout: 8000 });
    }
    if (!on) {
        console.log(`status: ${await driver.eval('__lit.status')}; log: ${JSON.stringify(await driver.eval('__lit.game.log()'))}`);
        throw new Error('game did not start');
    }
    await sleep(1500);
}

/** The canvas pixel under game point (x, y), as [r, g, b]. */
const pixel = (x, y) =>
    driver.eval(`(() => {
        const [cx, cy] = __lit.game.g2s(${x}, ${y});
        // the engine's canvas2d under the point (the GL canvas has no 2d context)
        const cnv = [...document.querySelectorAll('canvas')].find((k) => {
            const r = k.getBoundingClientRect();
            return cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom && k.width > 100 && k.getContext('2d');
        });
        const r = cnv.getBoundingClientRect();
        const px = Math.round(((cx - r.left) / r.width) * cnv.width);
        const py = Math.round(((cy - r.top) / r.height) * cnv.height);
        const d = cnv.getContext('2d').getImageData(px, py, 1, 1).data;
        return JSON.stringify([d[0], d[1], d[2]]);
    })()`).then(JSON.parse);

const driver = await Driver.launch();
try {
    // The checks read a black backdrop and white squares. Under the
    // system theme a machine in dark mode (at night) swaps pure black and
    // white in a game's colours, and the backdrop read white.
    await driver.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    if (!ONLY) {
        await runSource(fadeGame(0.5));
        const single = await pixel(350, 400);
        const overlap = await pixel(450, 400);
        const outside = await pixel(100, 100);
        console.log(`pixels single ${single} overlap ${overlap} outside ${outside}`);
        const same = single.every((v, k) => Math.abs(v - overlap[k]) <= 2);
        ok(single[0] > 100 && single[0] < 160 && same, `a faded group has no seam: single ${single}, overlap ${overlap}`);
        ok(outside[0] < 10, `the backdrop stays black around it (${outside})`);
        await driver.eval(`__lit.game.stop()`);
    }
    // paint cost: two games with no alpha, then one faded group per frame
    for (const g of ['pong', 'asteroids']) {
        await runPage(g);
        await paintStats(g);
        await driver.eval(`__lit.game.stop()`);
        await sleep(500);
    }
    await runSource(fadeGame(1.0));
    await paintStats('group-alpha-1');
    await driver.eval(`__lit.game.stop()`);
    await runSource(fadeGame(0.5));
    await paintStats('group-alpha-0.5');
    await driver.eval(`__lit.game.stop()`);
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
