/** Pixel-rule collision in a real browser: page ink is the game's ground.
 *
 *  1. The shipped `ink-hill` page opens with seeded ink in its `hill`
 *     frame. Its game reads the frame's pixels through `ink::color`; the
 *     ball must land on the green ink and roll down it, never through it.
 *  2. With that same session still running (no restart, no rebuild), the
 *     ink is erased and a gentle green line is drawn with the pen through
 *     real pointer events. A click in the game drops a ball: it rests on
 *     the new line and rolls slowly.
 *  3. The line is redrawn steeper; the next ball rolls faster.
 *
 *  The ball is read from the frame's own prims (the drawn ellipse and the
 *  HUD's `top N px/s` text), the pixels the player sees.
 *
 *    cd host/web && node e2e/ink_hill_try.js
 */
// r[verify game.ink.read]
// r[verify game.ink.feed]
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LIT_BASE
    ? { base: process.env.LIT_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// The `hill` frame's sheet rect (src/games.ts) and the game's spot for it.
const FRAME = { x: 1140, y: 140, w: 900, h: 560 };
// game px of the frame's top-left corner: the page stands the frame on
// the field's floor, `hill_y() = FIELD.y + FIELD.h - ink::height(HILL)`,
// so its top is 40 + 720 - 560 = 200. Game y grows down, as sheet y does.
const HILL = { x: 40, y: 200 };
const BALL_R = 14;

// wide enough that the hill frame sits beside the floating game panel
const driver = await Driver.launch({ args: ['--window-size=1600,1200'] });
await driver.send('Emulation.setDeviceMetricsOverride', { width: 1600, height: 1000, deviceScaleFactor: 1, mobile: false });

/// The ball's centre and the HUD's speeds, from the last frame's prims.
async function ball() {
    return driver.eval(`(() => {
        const r = __lit.game.rep();
        if (!r) return null;
        const b = r.prims.find((p) => p.kind === 'ellipse');
        const t = r.prims.find((p) => p.kind === 'text' && /top/.test(p.text ?? ''));
        const m = /speed (-?\\d+)(?:\\.\\d+)? px\\/s +top (\\d+)/.exec(t?.text ?? '');
        return b ? { x: b.x + ${BALL_R}, y: b.y + ${BALL_R}, speed: m ? +m[1] : NaN, top: m ? +m[2] : NaN, frames: __lit.game.frames() } : null;
    })()`);
}

/// Sample the ball every 100 ms for `ms`.
async function watch(ms) {
    const out = [];
    for (let t = 0; t < ms; t += 100) {
        out.push(await ball());
        await sleep(100);
    }
    return out.filter(Boolean);
}

/// A sheet point in client px: `p2s` is canvas-local, so add the canvas's
/// own offset (the toolbar sits above it).
async function toScreen(x, y) {
    return driver.eval(`(() => { const r = document.querySelector('.canvas-wrap canvas').getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]]; })()`);
}

/// A pen stroke along sheet points, through CDP mouse events.
async function penStroke(pts) {
    const screen = [];
    for (const [x, y] of pts) screen.push(await toScreen(x, y));
    // densify so the pen gets a sample every few px
    const dense = [];
    for (let i = 1; i < screen.length; i++) {
        const [ax, ay] = screen[i - 1], [bx, by] = screen[i];
        const n = Math.max(1, Math.ceil(Math.hypot(bx - ax, by - ay) / 8));
        for (let k = i === 1 ? 0 : 1; k <= n; k++) dense.push([ax + ((bx - ax) * k) / n, ay + ((by - ay) * k) / n]);
    }
    await driver.stroke(dense, { stepMs: 4 });
}

/// Rub out the frame with the eraser (wide erase strokes across it, the
/// reader's own tool; the seeded strokes belong to the page's author, so
/// rubbing out is how a reader removes them), then draw `pts` in green
/// with the pen.
async function redraw(pts) {
    // `ink.erase` is the eraser toggle the command menu runs
    await driver.eval(`(() => { __lit.mode = 'draw'; __lit.tool = 'draw'; __lit.pen.set({ brush: 'Ink Pen', size: 0.3 }); __lit.cmd.run('ink.erase'); return 1; })()`);
    await sleep(200);
    for (let y = FRAME.y + 60; y < FRAME.y + FRAME.h; y += 110) await penStroke([[FRAME.x - 20, y], [FRAME.x + FRAME.w + 20, y]]);
    await driver.eval(`(() => { __lit.cmd.run('ink.erase'); __lit.pen.set({ brush: 'Ink Pen', size: 0.03 }); __lit.inkColor = [0.18, 0.66, 0.31, 1]; return 1; })()`);
    await sleep(200);
    await penStroke(pts);
    await sleep(300);
    await driver.eval(`(() => { __lit.tool = 'cursor'; return 1; })()`);
}

/// Click the game canvas at game point `(x, y)`: the page drops a ball there.
async function dropAt(x, y) {
    const [sx, sy] = await driver.eval(`__lit.game.g2s(${x}, ${y})`);
    await driver.click(Math.round(sx), Math.round(sy));
}

/// The newest ink stroke's first and last sheet points, as the pen recorded them.
async function strokeEnds() {
    return driver.eval(`(() => { const p = __lit.doc.strokes().filter((s) => !s.erase).at(-1).points; return [p[0].slice(0, 2), p[p.length - 1].slice(0, 2)]; })()`);
}

/// The frame's line from sheet `(x0, y0)` to `(x1, y1)` at game x: its
/// centre line's game y, for "the ball rests on the line" checks. Frame
/// px and game px agree and both grow down, so only the origin moves.
function lineY([x0, y0], [x1, y1], gx) {
    const sx = FRAME.x + (gx - HILL.x);
    const sy = y0 + ((y1 - y0) * (sx - x0)) / (x1 - x0);
    return HILL.y + (sy - FRAME.y);
}

try {
    await driver.boot(BASE);
    await driver.openPage('ink-hill', { listed: true, timeout: 60000 });
    const cards = await driver.eval(`__lit.cards.map((c) => ({ kind: c.kind, text: c.text.split('\\n')[0], x: c.x, y: c.y, w: c.w, h: c.h }))`);
    const frame = cards.find((c) => c.kind === 'sprite' && c.text === 'hill');
    ok(frame && frame.x === FRAME.x && frame.w === FRAME.w, `the page has its hill frame (${JSON.stringify(frame)})`);
    const seeded = await driver.eval(`__lit.doc.strokes().map((s) => s.color.slice(0, 3).map((v) => Math.round(v * 255)))`);
    ok(seeded.length === 2, `two seeded strokes, plain page ink (${JSON.stringify(seeded)})`);

    // 1. the shipped page: the game starts with the page and lands the
    // ball on the seeded ink
    if (!(await driver.eval(`__lit.game.on()`))) await driver.eval(`__lit.game.start()`);
    await driver.waitFor(`__lit.game.on() && (__lit.game.rep()?.prims ?? []).some((p) => p.kind === 'ellipse')`, { timeout: 30000, label: 'game drawing' });
    await driver.waitFor(`/top/.test((__lit.game.rep()?.prims ?? []).find((p) => p.kind === 'text')?.text ?? '')`, { timeout: 30000, label: 'hill pixels fed' });
    ok((await driver.eval(`__lit.game.kinds()`)).includes('sprite'), 'the game draws the hill frame as a sprite');
    const run1 = await watch(4000);
    const maxY = Math.max(...run1.map((b) => b.y));
    const maxX = Math.max(...run1.map((b) => b.x));
    // the seeded floor's lowest point is sheet y 640, game y 700; a ball
    // resting there has its centre near 700 - 7 - 14 = 679. A ball through
    // it falls past the field's bottom (y > 840) and respawns at y = 200
    ok(maxY < 720, `the ball never sinks through the seeded green ink (lowest centre y ${maxY.toFixed(0)})`);
    ok(maxX > 300, `it rolls down the seeded hill (rightmost x ${maxX.toFixed(0)})`);
    // a respawn jumps the ball up to y = 200: its y drops by hundreds
    ok(!run1.some((b, i) => i > 0 && b.y < run1[i - 1].y - 200), 'no respawn: the ball stayed on the ink');

    // 2. same session, ink redrawn by hand: a gentle line
    const framesBefore = await driver.eval(`__lit.game.frames()`);
    await driver.eval(`__lit.centerOn(${FRAME.x + FRAME.w / 2 - 313}, ${FRAME.y + FRAME.h / 2})`);
    await sleep(400);
    const fx = (await toScreen(FRAME.x, FRAME.y))[0];
    const rect = { fx, gr: await driver.eval(`__lit.game.rootRect().right`) };
    ok(rect.fx > rect.gr, `the frame sits beside the running game on screen (frame x ${rect.fx.toFixed(0)} > game right ${rect.gr.toFixed(0)})`);
    const gentle = [[1150, 480], [2030, 590]];
    await redraw(gentle);
    const drawn = await driver.eval(`__lit.doc.strokes().map((s) => ({ erase: s.erase, n: s.points.length, c: s.color.slice(0, 3).map((v) => Math.round(v * 255)) }))`);
    const pen = drawn.at(-1);
    ok(drawn.filter((s) => s.erase).length >= 4 && !pen.erase && pen.n > 10 && pen.c[1] > 150, `eraser strokes, then one green pen stroke, all through pointer events (${drawn.length} strokes, last ${JSON.stringify(pen)})`);
    const ends2 = await strokeEnds();
    await dropAt(100, 200);
    const run2 = await watch(2500);
    const last2 = run2[run2.length - 1];
    // the centre sits above the line: half the pen width (~7 px) and the
    // ball's radius less than the line's y
    const want2 = lineY(ends2[0], ends2[1], last2.x) - 7 - BALL_R;
    ok(Math.abs(last2.y - want2) < 12, `the ball rests on the hand-drawn line (centre y ${last2.y.toFixed(0)}, expected ≈ ${want2.toFixed(0)} from the stroke's points ${JSON.stringify(ends2.map((p) => p.map(Math.round)))})`);
    ok(last2.x > 130, `it rolls along the new line (x ${last2.x.toFixed(0)})`);
    const topGentle = Math.max(...run2.map((b) => b.top));
    const at1sGentle = run2[10]?.x ?? NaN;

    // 3. redrawn steeper, still the same session
    const steep = [[1150, 260], [2030, 660]];
    await redraw(steep);
    await dropAt(100, 200);
    const run3 = await watch(2500);
    const topSteep = Math.max(...run3.map((b) => b.top));
    ok(topSteep > topGentle * 1.3, `the steeper ink rolls faster: top ${topSteep} px/s vs ${topGentle} px/s`);
    // compared 1 s after each drop: by 2.5 s the steep ball has rolled off
    // the frame's end and the page has dropped a new one
    const at1sSteep = run3[10]?.x ?? NaN;
    ok(at1sSteep > at1sGentle, `and farther in the same time (x ${at1sSteep.toFixed(0)} vs ${at1sGentle.toFixed(0)} after 1 s)`);
    const framesAfter = await driver.eval(`__lit.game.frames()`);
    ok(framesAfter > framesBefore + 200 && (await driver.eval(`__lit.game.on()`)), `one session the whole time, no restart (frames ${framesBefore} → ${framesAfter})`);

    // optional local services the app probes at boot (the OCR ink reader
    // on :7347, the diff server behind /__diff) are not part of this run
    const errs = driver.consoleErrors.filter((e) => !/127\.0\.0\.1:7347|__diff\/health|favicon/.test(e));
    ok(errs.length === 0, `no console errors${errs.length ? `: ${errs.slice(0, 3).join(' | ')}` : ''}`);
    if (process.env.INK_HILL_SHOT) {
        const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(process.env.INK_HILL_SHOT, Buffer.from(shot.data, 'base64'));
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
