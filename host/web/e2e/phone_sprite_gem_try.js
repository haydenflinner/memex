// Two phone pictures that drew wrong (owner reports, 2026-11-27):
//
//   1. mimo's sprite cards in the phone column showed empty frames: a
//      sprite card is a lens over the sheet's canvas, and the column has
//      no canvas under it. The frame now paints the sprite it names.
//   2. the `nina` page's showcase (three.js, the stack and the jewel)
//      drew its scene in the top-left corner of its card: the canvas had
//      no CSS size, so it showed at its drawing buffer's px, which the
//      phone's CSS `zoom` shrank. The canvas now fills its frame.
//
//   node e2e/phone_sprite_gem_try.js
//
// LIT_SHOTS=<dir> keeps the screenshots (tmpdir otherwise).
// r[verify app.phone.flow.sprite]
// r[verify app.showcase.fill]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const { base: BASE, close: closeVite } = await serve();
const SHOTS = process.env.LIT_SHOTS ?? join(tmpdir(), 'phone-sprite-gem');
mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const shot = async (d, name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    const out = join(SHOTS, `${name}.png`);
    writeFileSync(out, Buffer.from(s.data, 'base64'));
    console.log(`    shot: ${out}`);
};
// The view switch names the other view: `▭ sheet` while the column
// shows. (A page's portal can hold a `.cards` layer of its own, so the
// first `.cards` is not always the page's.)
const flowOn = `document.querySelector('.flowtoggle')?.textContent.includes('sheet') ?? false`;
// The phone's view switch (`.flowtoggle`: `▭ sheet` in the column,
// `☰ column` on the sheet).
const toView = async (d, want) => {
    if ((await d.eval(flowOn)) === (want === 'column')) return;
    // a phone plays a game page's session fullscreen, which hides the
    // switch: Esc hands the page back first
    if (await d.eval(`!!__lit.gameFullscreen`)) await d.key('Escape');
    await d.waitForEl('.flowtoggle', { timeout: 10000 });
    await d.eval(`document.querySelector('.flowtoggle').click()`, true);
    const r = await d.poll(flowOn, (v) => v === (want === 'column'), { timeout: 10000 });
    if (!r.ok) {
        const st = await d.eval(`({ label: document.querySelector('.flowtoggle')?.textContent, fs: __lit.gameFullscreen, mode: __lit.mode, page: __lit.doc?.name() })`, true);
        throw new Error(`could not switch to the ${want} view: ${JSON.stringify(st)}`);
    }
};

// The showcase canvas: its drawing buffer against its frame's box, and
// whether the canvas covers the frame.
const gemProbe = `(() => {
    const wrap = document.querySelector('.showcase');
    const cv = wrap?.querySelector('canvas');
    if (!wrap || !cv) return null;
    const w = wrap.getBoundingClientRect(), c = cv.getBoundingClientRect();
    return { ww: w.width, wh: w.height, cw: c.width, ch: c.height, bw: cv.width, bh: cv.height, dpr: Math.min(2, devicePixelRatio) };
})()`;
const gemFills = (g) => !!g && g.ww > 20 && Math.abs(g.cw - g.ww) <= 2 && Math.abs(g.ch - g.wh) <= 2;
// The buffer follows the frame's on-screen box × DPR (the resize runs a
// frame later; a couple of px of rounding is fine).
const gemSharp = (g) => !!g && Math.abs(g.bw - g.ww * g.dpr) <= 4 && Math.abs(g.bh - g.wh * g.dpr) <= 4;
const checkGem = async (d, leg) => {
    await d.eval(`document.querySelector('.showcase')?.scrollIntoView({ block: 'center' })`, true);
    const g = await d.poll(gemProbe, (v) => gemFills(v) && gemSharp(v), { timeout: 20000 }).then((r) => r.value);
    check(`${leg}: the showcase canvas fills its frame`, gemFills(g), JSON.stringify(g));
    check(`${leg}: its drawing buffer is the frame's box × DPR`, gemSharp(g), JSON.stringify(g));
    await shot(d, `${leg}-gem`);
};

const phone = async () => {
    const d = await Driver.launch({ headless: true });
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true }).catch(() => {});
    await d.boot(`${BASE}?desk`);
    await sleep(1500);
    return d;
};

let d = await phone();
try {
    // ---- 1. mimo's sprite cards in the column -------------------------
    await d.openPage('mimo', { listed: true });
    await toView(d, 'column');
    // the frames paint from the page's live pass: wait for it first, so
    // a slow pass (a debug pkg-lite) reads as that, not as a blank frame
    const pass = await d.poll(`!!__lit.liveInfo?.src`, Boolean, { timeout: 120000 });
    check('mimo: the live pass landed', pass.ok, 'no live pass source after 120 s');
    // every frame paints, once the page's live pass has its scenes
    const painted = await d.poll(
        `[...document.querySelectorAll('.card.sprite .spritebake')].map((c) => c.dataset.painted === '1')`,
        (v) => Array.isArray(v) && v.length >= 6 && v.every(Boolean),
        { timeout: 90000 },
    );
    check('column: every mimo sprite frame paints its sprite', painted.ok, JSON.stringify(painted.value));
    // and the pixels are not blank: count opaque pixels in each canvas
    const ink = await d.eval(`[...document.querySelectorAll('.card.sprite .spritebake')].map((c) => {
        const g = c.getContext('2d'); if (!g || c.width < 2) return 0;
        const px = g.getImageData(0, 0, c.width, c.height).data; let n = 0;
        for (let i = 3; i < px.length; i += 4) if (px[i] > 0) n++;
        return n;
    })`, true);
    check('column: each sprite canvas has opaque pixels', Array.isArray(ink) && ink.length >= 6 && ink.every((n) => n > 20), JSON.stringify(ink));
    await d.eval(`document.querySelectorAll('.card.sprite')[2]?.scrollIntoView({ block: 'center' })`, true);
    await sleep(500);
    await shot(d, 'phone-column-mimo');

    // ---- 2. the showcase, phone column then phone sheet --------------
    await d.openPage('nina', { listed: true });
    await toView(d, 'column');
    await checkGem(d, 'phone column');
    await toView(d, 'sheet');
    await checkGem(d, 'phone sheet');
} finally {
    await d.close();
}

// ---- desktop leg -------------------------------------------------------
d = await Driver.launch({ headless: true });
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.boot(`${BASE}?desk`);
    await sleep(1500);
    await d.openPage('nina', { listed: true });
    await checkGem(d, 'desktop');
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'phone_sprite_gem: all ok' : 'phone_sprite_gem: FAILED');
process.exit(ok ? 0 : 1);
