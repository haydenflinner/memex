// Bake the mimo demo's playthrough video into ../games/mimo-demo.mp4,
// the asset the mimo-docs page's video card seeds from.
//
//   node e2e/live.js            # a live app session first
//   node e2e/bake-mimo.js       # writes games/mimo-demo.mp4
//
// The page's own recorder does the work: `__lit.game.bake(s, fps)`
// runs src/bake.ts. Mediabunny's CanvasSource samples the LittleJS
// canvas on a fixed cadence and muxes h264 in the tab. This script
// just plays the game (hold/release → the real input path) while it
// rolls, then ferries the bytes out in base64 slices.
//
// The driver is a tiny bot, not a canned tape: hold →, jump whenever
// the player's x hasn't advanced for ~1.1s. It climbs the staircase
// far enough to show the world scrolling; deaths are content too.
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const PORT = process.env.BAKE_PORT ?? process.argv[2] ?? '7399';
const SECONDS = Number(process.env.BAKE_SECONDS ?? 22);
const FPS = Number(process.env.BAKE_FPS ?? 30);
const OUT = resolve(new URL('.', import.meta.url).pathname, '../../games/mimo-demo.mp4');

async function ev(src) {
    const r = await fetch(`http://127.0.0.1:${PORT}/eval`, { method: 'POST', body: src });
    const j = await r.json();
    if (j.error) throw new Error(`eval: ${j.error}\n  ${src}`);
    return j.value;
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The mimo sprite prim's x — the player's position in field coords —
// straight off last frame's report.
const PX = `(__lit.game.rep()?.prims ?? []).find(p => p.kind === 'sprite' && p.name === 'mimo')?.x ?? -1`;

console.log(`bake: opening mimo on live:${PORT}`);
// /eval doesn't await promises. Stash the nav result and poll.
await ev(`window.__nav=null; __lit.openPage('mimo').then(()=>window.__nav=__lit.doc.name()).catch(e=>window.__nav='ERR')`);
for (let i = 0; i < 60; i++) {
    await sleep(500);
    if ((await ev(`window.__nav`)) === 'mimo') break;
    if (i === 59) throw new Error('mimo never opened');
}
await ev(`__lit.game.start()`);
for (let i = 0; i < 120; i++) {
    await sleep(500);
    if (await ev(`__lit.game.on() && __lit.game.frames() > 30 && __lit.game.tiles()[0]?.name === 'mimo'`)) break;
    if (i === 119) throw new Error('game never got going');
}
const camOk = await ev(`(__lit.game.rep()?.prims ?? []).some(p => p.kind === 'cam')`);
if (!camOk) throw new Error('no cam prim in the frame — is this the new mimo source?');
console.log(`bake: game running, cam engaged — rolling ${SECONDS}s @ ${FPS}fps`);

if (!(await ev(`__lit.game.bake(${SECONDS}, ${FPS})`))) throw new Error('bake() refused — canvas missing or a bake already running');

// The run: hold →, hop when x stalls, never let go until the clock's
// nearly out. A lap of ~19s at 300px/s run crosses the field twice.
const t0 = Date.now();
await ev(`__lit.game.hold('arrowright')`);
let lastX = -1;
let stallAt = Date.now();
while (Date.now() - t0 < (SECONDS - 2.5) * 1000) {
    await sleep(220);
    const x = await ev(PX);
    if (x > lastX + 8) {
        lastX = x;
        stallAt = Date.now();
    } else if (Date.now() - stallAt > 1100) {
        // Stalled, a wall or a ledge. Hop, and if that did nothing the
        // next stall walks back left for a stretch of exploring.
        await ev(`__lit.game.hold('arrowup')`);
        await sleep(140);
        await ev(`__lit.game.release('arrowup')`);
        stallAt = Date.now() - 700; // retry sooner if the hop didn't move us
        const x2 = await ev(PX);
        if (x2 <= lastX) {
            await ev(`__lit.game.release('arrowright')`);
            await ev(`__lit.game.hold('arrowleft')`);
            await sleep(900);
            await ev(`__lit.game.release('arrowleft')`);
            await ev(`__lit.game.hold('arrowright')`);
        }
    }
}
for (const k of await ev(`__lit.game.held()`)) await ev(`__lit.game.release('${k}')`);

// /eval doesn't await promises — stash bakeStop's count on window and poll.
await ev(`window.__bakeN = null; __lit.game.bakeStop().then(n => window.__bakeN = n).catch(e => window.__bakeN = -1)`);
let n = null;
for (let i = 0; i < 60 && n === null; i++) {
    await sleep(500);
    n = await ev(`window.__bakeN`);
}
if (!n || n < 0) throw new Error(`bake produced no bytes (${n})`);
console.log(`bake: ${n} bytes in the page — ferrying out`);
const parts = [];
const CHUNK = 400_000;
for (let off = 0; off < n; off += CHUNK) {
    parts.push(await ev(`__lit.game.bakeBytes(${off}, ${CHUNK})`));
}
const buf = Buffer.concat(parts.map((p) => Buffer.from(p, 'base64')));
if (buf.length !== n) throw new Error(`byte count drifted: ${buf.length} != ${n}`);
writeFileSync(OUT, buf);
console.log(`bake: wrote ${OUT} (${(buf.length / 1e6).toFixed(1)}MB)`);
