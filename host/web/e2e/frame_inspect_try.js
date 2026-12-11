/** The frame inspector (scene merge): open it on a running game, read
 *  the frame's tree (a transform parent over a keyed rect, a text leaf,
 *  the backdrop), select a node by a click in game coords and by a row,
 *  see its outline on the canvas and its fields, and jump to the line
 *  of the call that drew it. Closing it stops the call-site record.
 *  `--paint`: the gate instead, the `draw` stage (perf ring) for pong
 *  and asteroids with the inspector closed and open (a node selected,
 *  its outline drawn), alternating, mean and p95 ms over ~4 s each. */
// r[verify page.scene.inspect]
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

const SRC = `use game;
fn init() -> int { 0 }
fn tick(w, i) -> int { w + 1 }
fn draw(w) {
    game::rect(0.0px, 0.0px, 960.0px, 720.0px, "#102030", null, 0.0px);
    game::push_tf(300.0px, 200.0px, 0.0, 1.0);
    game::rect(0.0px, 0.0px, 120.0px, 80.0px, "#ff8800", null, 0.0px);
    game::on("crate");
    game::pop_tf();
    game::text(40.0px, 600.0px, f"tick {w}", 24.0px, "#ffffff");
}`;

/** The canvas pixel under game point (x, y), as [r, g, b]. */
const pixel = (x, y) =>
    driver.eval(`(() => {
        const [cx, cy] = __lit.game.g2s(${x}, ${y});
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

async function paintStats(label, seconds = 4) {
    await driver.eval(`__lit.perfReset()`);
    await sleep(seconds * 1000);
    const durs = JSON.parse(await driver.eval(`JSON.stringify((__lit.trace.dump(${seconds}) || []).filter((e) => e.name === 'draw').map((e) => e.dur ?? 0))`));
    durs.sort((a, b) => a - b);
    const mean = durs.reduce((a, b) => a + b, 0) / Math.max(1, durs.length);
    const p95 = durs[Math.floor(durs.length * 0.95)] ?? 0;
    console.log(`PAINT ${label} mean ${mean.toFixed(4)} p95 ${p95.toFixed(4)} n ${durs.length}`);
}

async function paintGate() {
    for (const g of ['pong', 'asteroids']) {
        await driver.openPage(g, { listed: true });
        await driver.eval(`__lit.game.on() ? true : __lit.cmd.run('game.run')`);
        await driver.waitFor(`__lit.game.on()`, { timeout: 30000, label: `${g} running` });
        await sleep(1500);
        for (let k = 0; k < 2; k++) {
            await driver.eval(`__lit.game.insp.open(false)`);
            await paintStats(`${g} closed`);
            await driver.eval(`__lit.game.insp.open(true)`);
            await sleep(300);
            await driver.eval(`__lit.game.insp.sel(__lit.game.insp.rows().at(-1)?.i ?? -1)`);
            await paintStats(`${g} open`);
        }
        await driver.eval(`__lit.game.insp.open(false)`);
        await driver.eval(`__lit.game.stop()`);
        await sleep(500);
    }
}

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    if (process.argv.includes('--paint')) await paintGate();
    else {
        const name = `frame-insp-${Date.now() % 100000}`;
        await driver.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`, true);
        await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: 'fresh page' });
        await driver.eval(`(() => { const d = __lit.doc; for (const c of d.cards()) d.deleteCard(c.id); d.addCard(48, 48, 600, 'code', ${JSON.stringify(SRC)}); d.dirty(); __lit.syncCards(); __lit.kick(); })()`);
        await sleep(1500);
        let on = false;
        for (let k = 0; k < 4 && !on; k++) {
            await driver.eval(`__lit.cmd.run('game.run')`);
            on = await driver.holds(`__lit.game.on()`, { timeout: 8000 });
        }
        if (!on) throw new Error(`game did not start: ${await driver.eval('__lit.status')}`);
        await sleep(800);

        // (1) the tree, live
        await driver.eval(`__lit.cmd.run('game.inspect')`);
        await driver.waitFor(`__lit.game.insp.state().open && __lit.game.insp.rows().length >= 4 && __lit.game.insp.rows().every((r) => r.line > 0)`, { timeout: 8000, label: 'tree rows' });
        const rows = await driver.eval(`JSON.stringify(__lit.game.insp.rows())`).then(JSON.parse);
        console.log(`rows ${rows.map((r) => `${'.'.repeat(r.depth)}${r.kind}${r.key ? ':' + r.key : ''}@${r.line}`).join(' ')}`);
        const tf = rows.find((r) => r.kind === 'tf');
        const crate = rows.find((r) => r.key === 'crate');
        const text = rows.find((r) => r.kind === 'text');
        ok(rows[0]?.kind === 'rect' && rows[0].depth === 0, 'the backdrop is a top-level leaf');
        ok(tf && tf.depth === 0, 'the transform is a parent at the top');
        ok(crate && crate.kind === 'rect' && crate.depth === 1, 'the keyed rect sits under the transform with its key');
        ok(rows.map((r) => r.line).join() === '5,6,7,10', `each row remembers its call line (${rows.map((r) => r.line)})`);
        ok(text && text.depth === 0 && /^tick \d+/.test(text.label), `the text leaf shows its text (${text?.label})`);
        ok(!rows.some((r) => r.kind === 'poke'), "game::on's region folds into its shape's row");
        ok(await driver.holds(`(() => { const t = __lit.game.insp.rows().find((r) => r.kind === 'text'); return t && t.label !== ${JSON.stringify(text.label)}; })()`, { timeout: 3000 }),
            'the tree follows the running frame');
        ok(await driver.eval(`document.querySelectorAll('.framepanel .firow').length`) === rows.length, 'the dock lists every row');

        // (2) select: a click on the canvas picks the topmost node there
        const picked = await driver.eval(`__lit.game.insp.pick(350, 230)`);
        ok(picked === crate.i, `a click on the crate selects it (${picked} vs ${crate.i})`);
        const back = await driver.eval(`__lit.game.insp.pick(800, 100)`);
        ok(back === rows[0].i, 'a click on the backdrop selects the backdrop');
        // a real pointer click on the canvas does the same
        await driver.eval(`(() => { const [cx, cy] = __lit.game.g2s(360, 240); const el = document.elementFromPoint(cx, cy); el.dispatchEvent(new PointerEvent('pointerdown', { clientX: cx, clientY: cy, button: 0, bubbles: true, pointerId: 1 })); })()`);
        await sleep(100);
        ok(await driver.eval(`__lit.game.insp.state().sel`) === crate.i, 'a pointer click on the canvas selects the crate');
        const outline = await driver.eval(`JSON.stringify(__lit.game.insp.outline())`).then(JSON.parse);
        ok(outline && Math.abs(outline.x - 294) < 2 && Math.abs(outline.w - 132) < 2, `the outline wraps the crate through its transform (${JSON.stringify(outline)})`);
        await sleep(300);
        const edge = await pixel(outline.x, outline.y + outline.h / 2);
        ok(edge[0] > edge[1] + 80 && edge[2] > edge[1] + 60, `the outline is drawn on the canvas (${edge})`);
        ok(await driver.eval(`document.querySelector('.framepanel .firow.sel')?.dataset.i`) === String(crate.i), 'the selected row is marked in the dock');

        // (3) fields
        const fields = Object.fromEntries(await driver.eval(`JSON.stringify(__lit.game.insp.fields())`).then(JSON.parse));
        console.log(`fields ${JSON.stringify(fields)}`);
        ok(fields.x === '0' && fields.w === '120' && fields.h === '80', 'position and size');
        ok(fields.fill === '#ff8800', `colour (${fields.fill})`);
        ok(fields.key === 'crate', 'the key');
        ok(fields.line === '7', `the call-site line (${fields.line})`);
        await driver.eval(`__lit.game.insp.sel(${text.i})`);
        const tfields = Object.fromEntries(await driver.eval(`JSON.stringify(__lit.game.insp.fields())`).then(JSON.parse));
        ok(/^tick \d+/.test(tfields.text ?? ''), `a text node shows its text (${tfields.text})`);
        await driver.eval(`__lit.game.insp.sel(${tf.i})`);
        const ffields = Object.fromEntries(await driver.eval(`JSON.stringify(__lit.game.insp.fields())`).then(JSON.parse));
        ok((ffields.transform ?? '').includes('300') && (ffields.transform ?? '').includes('200'), `a transform shows its matrix (${ffields.transform})`);

        // (5) a parked replay holds the tree still; a scrub moves it
        await driver.waitFor('__lit.game.frames() > 90', { timeout: 8000, label: '90 frames' });
        await driver.eval('__lit.game.stop()', true);
        await driver.eval('__lit.game.saveTape()', true);
        await driver.eval('__lit.game.playTape()', true);
        await driver.waitFor('__lit.game.playback()', { timeout: 8000, label: 'replay playing' });
        await driver.eval(`document.querySelector('.dbgbtn[title="one frame back"]')?.click()`);
        await sleep(400);
        const label = () => driver.eval(`__lit.game.insp.rows().find((r) => r.kind === 'text')?.label ?? ''`);
        const parked = await label();
        await sleep(1000);
        const still = await label();
        ok(/^tick \d+/.test(parked) && parked === still, `a parked replay holds the tree still (${parked} / ${still})`);
        await driver.eval(`__lit.game.replaySeek(20)`, true);
        ok(await driver.holds(`__lit.game.insp.rows().find((r) => r.kind === 'text')?.label === 'tick 21'`, { timeout: 5000 }),
            `a scrub moves the tree to that frame, cursor 20 is the 21st tick (${await label()})`);
        ok(await driver.holds(`__lit.game.insp.rows().every((r) => r.line > 0)`, { timeout: 3000 }),
            "the replay's fresh session records call sites too");

        // (4) jump to source
        await driver.eval(`__lit.game.insp.sel(${crate.i})`);
        await driver.eval(`__lit.game.insp.jump()`);
        await sleep(500);
        const at = await driver.eval(`(() => { const v = document.activeElement?.closest('.cm-editor'); if (!v) return 'no editor'; const s = getSelection(); const line = s?.anchorNode?.parentElement?.closest('.cm-line'); return line?.textContent ?? 'no line'; })()`);
        ok(String(at).includes('120.0px, 80.0px, "#ff8800"'), `the code card opens at the crate's call (${at})`);

        await driver.eval(`__lit.cmd.run('game.inspect')`);
        ok(!(await driver.eval(`__lit.game.insp.state().open`)), 'the command closes it again');
    }
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
