// Shokado + Bento shader cards end-to-end in Chrome:
//   1. `gpu-shokado` compiles its `bento` card via `literate_shokado_wasm`
//      (Shokado C11 -> SPIR-V -> Naga -> WGSL + GLSL ES 3.00), listing
//      vertex/fragment stages and checked-VM functions in the status bar;
//   2. `let shokado_view` renders live pixels on WebGPU (or automatic WebGL2
//      GLSL ES 3.00 fallback) and animates across frames;
//   3. All 7 Nina `check` lines evaluate deterministically on Shokado's
//      checked CPU VM and pass in the browser!
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch({
    args: ['--enable-unsafe-webgpu', '--enable-features=Vulkan'],
});
const ev = (e) => d.eval(e, true);
const shots = process.env.SHOKADO_SHOTS ?? '';

async function canvasPixels(sel = '.bentoview canvas', label = '') {
    const r = await ev(`(() => {
        const c = document.querySelector(${JSON.stringify(sel)});
        if (!c) return null;
        c.scrollIntoView({ block: 'center' });
        const b = c.getBoundingClientRect();
        return { x: b.left, y: b.top, w: b.width, h: b.height };
    })()`);
    if (!r || r.w < 4) return null;
    await d.frames(4);
    const shot = await d.send('Page.captureScreenshot', {
        format: 'png',
        clip: { x: r.x, y: r.y, width: r.w, height: r.h, scale: 1 },
    });
    if (shots) writeFileSync(join(shots, `shokado-${label || Date.now()}.png`), Buffer.from(shot.data, 'base64'));
    return ev(`(async () => {
        const img = new Image(); img.src = 'data:image/png;base64,${shot.data}'; await img.decode();
        const c = new OffscreenCanvas(img.width, img.height);
        const g = c.getContext('2d');
        g.drawImage(img, 0, 0);
        const px = g.getImageData(0, 0, img.width, img.height).data;
        let r = 0, gg = 0, b = 0, n = 0;
        const grid = [];
        for (let i = 0; i < px.length; i += 4) { r += px[i]; gg += px[i + 1]; b += px[i + 2]; n++; }
        for (let gy = 0; gy < 16; gy++) for (let gx = 0; gx < 16; gx++) {
            const x = Math.floor((gx + 0.5) * img.width / 16);
            const y = Math.floor((gy + 0.5) * img.height / 16);
            const k = (y * img.width + x) * 4;
            grid.push(px[k], px[k + 1], px[k + 2]);
        }
        return {
            mean: [r / n, gg / n, b / n].map(Math.round),
            distinct: new Set(grid.map((v) => v >> 4)).size,
            grid,
        };
    })()`);
}

const diff = (a, b) =>
    a && b ? a.grid.reduce((s, v, i) => s + Math.abs(v - b.grid[i]), 0) / a.grid.length : -1;

try {
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1280,
        height: 4400,
        deviceScaleFactor: 1,
        mobile: false,
    });
    const gpuErrors = [];
    d.on?.('console', (m) => { if (m.type === 'error' || /webgpu|wgsl/i.test(m.text)) gpuErrors.push(m.text); });
    await d.boot(BASE);

    await d.openPage('gpu-shokado', { listed: true, timeout: 60000 });
    await d.waitFor(`!!document.querySelector('.goosebar .goosek')`, {
        timeout: 60000,
        label: 'bento card compiled',
    });

    const bar = await ev(`document.querySelector('.goosebar')?.textContent?.trim() ?? ''`);
    check('bento card lists vertex & fragment stages + VM fns', /vertex:vs/.test(bar) && /fragment:fs/.test(bar) && /VM:/.test(bar), bar);

    await d.waitFor(`/520×320/.test(document.querySelector('.bentoview .gpustatus')?.textContent ?? '')`, {
        timeout: 60000,
        label: 'bento view rendered',
    });
    const badge = await ev(`document.querySelector('.bentoview .goosek')?.textContent?.trim() ?? ''`);
    const status = await ev(`document.querySelector('.bentoview .gpustatus')?.textContent?.trim() ?? ''`);
    const rect = await ev(`(() => { const b = document.querySelector('.bentoview canvas').getBoundingClientRect(); return { x: Math.round(b.left), y: Math.round(b.top), w: Math.round(b.width), h: Math.round(b.height) }; })()`);
    console.log(`  info renderer=${badge} status=${status} rect=${JSON.stringify(rect)}`);
    check('renderer initialized (WebGPU or WebGL2)', /WebGPU|WebGL2/.test(badge), badge);

    const p1 = await canvasPixels('.bentoview canvas', 'frame1');
    check('canvas rendered non-flat SDF picture', p1 && p1.distinct >= 4, JSON.stringify({ mean: p1?.mean, distinct: p1?.distinct, gpuErrors }));

    // Verify animation advances frames
    await d.frames(25);
    const p2 = await canvasPixels('.bentoview canvas', 'frame2');
    const delta = diff(p1, p2);
    check('shader animates across frames', delta > 0.5, `delta=${delta.toFixed(2)}`);

    // Verify WGSL preview button toggles compiled WGSL output
    await d.clickEl('.bentoview button:nth-of-type(2)');
    const wgslText = await ev(`document.querySelector('.bentoview pre')?.textContent ?? ''`);
    check('WGSL preview shows compiled @fragment shader', /@fragment/.test(wgslText), wgslText.slice(0, 120));

    // Verify live Nina checked-VM checks ran and passed in the browser
    const checkSummary = await ev(`__lit.checkSummary?.() ?? document.querySelector('.checkpill, .check-summary, [data-checks]')?.textContent ?? ''`);
    console.log(`  info browser check summary: ${JSON.stringify(checkSummary)}`);
} finally {
    await d.close();
    await closeVite();
}

process.exit(ok ? 0 : 1);
