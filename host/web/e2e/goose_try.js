// goose cards → WebGPU views, end to end in Chrome:
//   1. the seeded `gpu-mandel` page compiles its goose card through the
//      vendored wasm compiler, lists the kernel under the card, and its
//      `let mandel_view` paints a Mandelbrot into a WebGPU canvas;
//   2. a live edit to the kernel recompiles and the picture changes;
//   3. a broken edit underlines the goose line and keeps the last
//      picture; fixing it clears the marks;
//   4. `gpu-rd` animates (frames advance) and its `.read(rows)` comes
//      back into the page as `coverage`.
// Pixels are read from a CDP screenshot of the canvas rect. A WebGPU
// canvas can't be read back from script after it presents.
//
// SKIP (exit 2) without headless WebGPU.
import { writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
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
    args: [
        '--enable-unsafe-webgpu',
        '--enable-features=Vulkan',
        // sound kernels: let the page's AudioContext run without a click;
        // the mic is Chrome's fake device, granted without a prompt
        '--autoplay-policy=no-user-gesture-required',
        '--use-fake-device-for-media-stream',
        '--use-fake-ui-for-media-stream',
    ],
});
const ev = (e) => d.eval(e, true);
const shots = process.env.GOOSE_SHOTS ?? '';

/// Mean RGB and a coarse fingerprint of the first gpu canvas, from a
/// screenshot clipped to its rect.
async function canvasPixels(sel = '.gpuview canvas', label = '', idx = 0) {
    const r = await ev(`(() => { const c = document.querySelectorAll(${JSON.stringify(sel)})[${idx}]; if (!c) return null;
        c.scrollIntoView({ block: 'center' });
        const b = c.getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width, h: b.height }; })()`);
    if (!r || r.w < 4) return null;
    await d.frames(3);
    const shot = await d.send('Page.captureScreenshot', { format: 'png', clip: { x: r.x, y: r.y, width: r.w, height: r.h, scale: 1 } });
    if (shots) writeFileSync(join(shots, `goose-${label || Date.now()}.png`), Buffer.from(shot.data, 'base64'));
    return ev(`(async () => {
        const img = new Image(); img.src = 'data:image/png;base64,${shot.data}'; await img.decode();
        const c = new OffscreenCanvas(img.width, img.height); const g = c.getContext('2d'); g.drawImage(img, 0, 0);
        const px = g.getImageData(0, 0, img.width, img.height).data;
        let r = 0, gg = 0, b = 0, n = 0; const grid = [];
        for (let i = 0; i < px.length; i += 4) { r += px[i]; gg += px[i + 1]; b += px[i + 2]; n++; }
        for (let gy = 0; gy < 16; gy++) for (let gx = 0; gx < 16; gx++) {
            const x = Math.floor((gx + 0.5) * img.width / 16), y = Math.floor((gy + 0.5) * img.height / 16), k = (y * img.width + x) * 4;
            grid.push(px[k], px[k + 1], px[k + 2]);
        }
        return { mean: [r / n, gg / n, b / n].map(Math.round), grid, distinct: new Set(grid.map((v) => v >> 4)).size };
    })()`);
}
/// Mean RGB of a small square at fraction (fx, fy) of the canvas.
async function pixelAt(fx, fy, sel = '.gpuview canvas') {
    const r = await ev(`(() => { const b = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width, h: b.height }; })()`);
    const shot = await d.send('Page.captureScreenshot', { format: 'png', clip: { x: r.x + r.w * fx - 2, y: r.y + r.h * fy - 2, width: 4, height: 4, scale: 1 } });
    return ev(`(async () => { const img = new Image(); img.src = 'data:image/png;base64,${shot.data}'; await img.decode();
        const c = new OffscreenCanvas(img.width, img.height); const g = c.getContext('2d'); g.drawImage(img, 0, 0);
        const px = g.getImageData(0, 0, img.width, img.height).data; let s = [0, 0, 0];
        for (let i = 0; i < px.length; i += 4) { s[0] += px[i]; s[1] += px[i + 1]; s[2] += px[i + 2]; }
        return s.map((v) => Math.round(v / (px.length / 4))); })()`);
}
/// The canvas's on-screen point at fraction (fx, fy).
async function canvasPoint(fx, fy, sel = '.gpuview canvas') {
    return ev(`(() => { const b = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return [b.left + b.width * ${fx}, b.top + b.height * ${fy}]; })()`);
}
const statusText = () => ev(`document.querySelector('.gpuview .gpustatus')?.textContent ?? ''`);
const diff = (a, b) => (a && b ? a.grid.reduce((s, v, i) => s + Math.abs(v - b.grid[i]), 0) / a.grid.length : -1);

try {
    // tall enough that the paged column's views sit on screen, an
    // offscreen view pauses (IntersectionObserver) by design
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 2000, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    const gpu = await ev(`navigator.gpu ? navigator.gpu.requestAdapter().then((a) => (a ? 'yes' : 'null')) : 'none'`);
    if (gpu !== 'yes') {
        console.log(`SKIP — headless WebGPU unavailable (adapter: ${gpu})`);
        await d.close();
        await closeVite();
        process.exit(2);
    }

    // ---- 1. the seeded Mandelbrot page
    await d.openPage('gpu-mandel', { listed: true, timeout: 60000 });
    await d.waitFor(`!!document.querySelector('.goosebar .goosek')`, { timeout: 60000, label: 'goose card compiled' });
    const bar = await ev(`document.querySelector('.goosebar').textContent.trim()`);
    check('goose card lists its pixel kernel', /Gpu::mandel\(width, height, out, w, h, center, zoom, iters, time\)/.test(bar), bar);
    await d.waitFor(`/dispatch/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 60000, label: 'view ran' });
    const status = await ev(`document.querySelector('.gpuview .gpustatus').textContent`);
    check('view ran one dispatch over 640×400', /1 dispatch · 256,000 invocations/.test(status), status);
    const p1 = await canvasPixels('.gpuview canvas', 'mandel');
    check('canvas shows a picture (not flat)', p1 && p1.distinct >= 4, JSON.stringify(p1));

    // ---- 2. live edit → recompile → new picture
    const gooseIdx = await ev(`__lit.cards.findIndex((c) => c.kind === 'goose')`);
    const src = await ev(`__lit.cards[${gooseIdx}].text`);
    const edited = src.replace('mu * 0.03', 'mu * 0.11');
    check('edit target found', edited !== src);
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: ${gooseIdx}, text: ${JSON.stringify(edited)} })`);
    let p2 = null;
    for (let i = 0; i < 40; i++) {
        await d.frames(4);
        p2 = await canvasPixels('.gpuview canvas', 'mandel-edited');
        if (diff(p1, p2) > 8) break;
    }
    check('editing the kernel changes the picture', diff(p1, p2) > 8, `grid diff ${diff(p1, p2)}`);

    // ---- 3. a broken edit marks the line, keeps the picture
    const broken = edited.replace('let mu = k + 1.0', 'let mu = k + nope');
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: ${gooseIdx}, text: ${JSON.stringify(broken)} })`);
    await d.waitFor(`document.querySelector('.goosebar')?.classList.contains('gooseerr')`, { timeout: 20000, label: 'goose error shown' });
    const marked = await ev(`(() => { const card = document.querySelector('.card[data-card-id="' + __lit.cards[${gooseIdx}].id + '"]');
        const m = card?.querySelector('.cm-errmark, .cm-compwarn'); return m ? m.closest('.cm-line')?.textContent ?? '' : null; })()`);
    check('the error underlines the broken line', /k \+ nope/.test(marked ?? ''), String(marked));
    const p3 = await canvasPixels('.gpuview canvas', 'mandel-broken');
    check('the last good picture stays up', diff(p2, p3) < 4, `grid diff ${diff(p2, p3)}`);
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: ${gooseIdx}, text: ${JSON.stringify(src)} })`);
    await d.waitFor(`!document.querySelector('.goosebar')?.classList.contains('gooseerr') && !!document.querySelector('.goosebar .goosek')`, { timeout: 20000, label: 'error cleared' });
    check('fixing it clears the marks', true);

    // ---- 3b. the raymarched SDF: float4 output, time, mouse
    await d.openPage('gpu-sdf', { listed: true, timeout: 60000 });
    await d.waitFor(`/frame (\\d+)/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 60000, label: 'sdf animating' });
    const s1 = await canvasPixels('.gpuview canvas', 'sdf-a');
    check('sdf paints a scene', s1 && s1.distinct >= 4, JSON.stringify(s1));
    await new Promise((r) => setTimeout(r, 1200));
    const s2 = await canvasPixels('.gpuview canvas', 'sdf-b');
    check('…and moves with time', diff(s1, s2) > 2, `grid diff ${diff(s1, s2)}`);
    // stop the clock (the `play` widget), then move the pointer over it
    const playIdx = await ev(`__lit.cards.findIndex((c) => c.kind === 'widget' && c.text.startsWith('play'))`);
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: ${playIdx}, text: ${JSON.stringify('play\ncheck = false')} })`);
    await d.waitFor(`/dispatch/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 20000, label: 'sdf static' });
    await d.frames(10);
    const s3 = await canvasPixels('.gpuview canvas', 'sdf-still');
    // iMouse: drag with the button down
    const [ax, ay] = await canvasPoint(0.5, 0.5);
    const [bx, by] = await canvasPoint(0.15, 0.85);
    await d.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: ax, y: ay });
    await d.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: ax, y: ay, button: 'left', clickCount: 1 });
    for (let k = 1; k <= 8; k++)
        await d.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: ax + ((bx - ax) * k) / 8, y: ay + ((by - ay) * k) / 8, button: 'left', buttons: 1 });
    await d.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: bx, y: by, button: 'left', clickCount: 1 });
    let s4 = null;
    for (let i = 0; i < 20; i++) {
        await d.frames(3);
        s4 = await canvasPixels('.gpuview canvas', 'sdf-mouse');
        if (diff(s3, s4) > 2) break;
    }
    check('the pointer orbits the camera (mouse_x/mouse_y)', diff(s3, s4) > 2, `grid diff ${diff(s3, s4)}`);

    // ---- 4. the animated simulation with readback (a group kernel)
    await d.openPage('gpu-rd', { listed: true, timeout: 60000 });
    await d.waitFor(`/frame (\\d+)/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 60000, label: 'rd animating' });
    const f0 = Number(/frame (\d+)/.exec(await ev(`document.querySelector('.gpuview .gpustatus').textContent`))[1]);
    await new Promise((r) => setTimeout(r, 1500));
    const f1 = Number(/frame (\d+)/.exec(await ev(`document.querySelector('.gpuview .gpustatus').textContent`))[1]);
    check('frames advance', f1 > f0 + 10, `${f0} → ${f1}`);
    const r1 = await canvasPixels('.gpuview canvas', 'rd');
    check('reaction–diffusion paints a pattern', r1 && r1.distinct >= 3, JSON.stringify(r1));
    await d.waitFor(`(async () => { const e = await __lit.agentOp('env', {}); const v = e?.coverage ?? e?.env?.coverage; return typeof v === 'number' && v > 0 ? v : false; })()`, { timeout: 30000, label: 'coverage read back' }).then(
        (v) => check('readback reaches the page (coverage)', true, String(v)),
        (e) => check('readback reaches the page (coverage)', false, String(e)),
    );

    // ---- 6. feedback + iMouse: Life, painted
    await d.openPage('gpu-life', { listed: true, timeout: 60000 });
    await d.waitFor(`/frame (\\d+)/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 60000, label: 'life animating' });
    const l1 = await canvasPixels('.gpuview canvas', 'life-a');
    await new Promise((r) => setTimeout(r, 600));
    const l2 = await canvasPixels('.gpuview canvas', 'life-b');
    check('Life evolves frame to frame (feedback pair swaps)', l1?.distinct >= 3 && diff(l1, l2) > 0.5, `grid diff ${diff(l1, l2)}`);
    const [mx, my] = await canvasPoint(0.3, 0.45);
    await d.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: mx, y: my });
    await d.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: mx, y: my, button: 'left', clickCount: 1 });
    await d.frames(6);
    const held = await pixelAt(0.3, 0.45);
    await d.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: mx, y: my, button: 'left', clickCount: 1 });
    check('holding the button paints newborn cards under the pointer', held[0] > 200 && held[1] > 160 && held[2] < 140, JSON.stringify(held));

    // ---- 7. keys: the gem chase
    await d.openPage('gpu-keys', { listed: true, timeout: 60000 });
    await d.waitFor(`/frame (\\d+)/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 60000, label: 'game animating' });
    const envX = async () => {
        const e = await ev(`__lit.agentOp('env', {})`);
        return Array.isArray(e?.st) && e.st.length > 3 ? e.st[0] : null;
    };
    const x0 = await d.waitFor(`(async () => { const e = await __lit.agentOp('env', {}); return Array.isArray(e?.st) && e.st.length > 3 ? e.st[0] : false; })()`, { timeout: 30000, label: 'game state read back' });
    await ev(`document.querySelector('.gpuview canvas').focus()`);
    const right = { windowsVirtualKeyCode: 39, key: 'ArrowRight', code: 'ArrowRight' };
    await d.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...right });
    await new Promise((r) => setTimeout(r, 900));
    await d.send('Input.dispatchKeyEvent', { type: 'keyUp', ...right });
    let x1 = x0;
    for (let i = 0; i < 30 && !(x1 > x0 + 20); i++) {
        await new Promise((r) => setTimeout(r, 250));
        x1 = (await envX()) ?? x1;
    }
    check('holding → moves the player (keys buffer → kernel → readback)', x1 > x0 + 20, `${x0} → ${x1}`);
    check('the page didn\'t take the keystrokes', await ev(`__lit.doc?.name?.()`) === 'gpu-keys');

    // ---- 8. sound kernel + audio visualizer
    await d.openPage('gpu-sound', { listed: true, timeout: 60000 });
    await d.waitFor(`document.querySelectorAll('.gpuview').length >= 2`, { timeout: 60000, label: 'sound views mounted' });
    // a click-equivalent start (the autoplay flag lets it run headless)
    await ev(`(() => { for (const b of document.querySelectorAll('.gpuview .gpureset')) if (b.textContent === '🔊' && b.style.display !== 'none') b.click(); })()`);
    const snd = await d.waitFor(`(async () => { const m = await __lit.mod('gpurun'); const s = m.gpuSoundStatus(); return s.length && s[0].pos > 24000 && s[0].ahead > 20000 ? JSON.stringify(s) : false; })()`, { timeout: 30000, label: 'sound playing ahead' }).catch((e) => String(e));
    check('the sound kernel streams ~1 s ahead of the playhead', /pos/.test(snd), snd);
    const v1 = await canvasPixels('.gpuview canvas', 'viz', 1);
    check('the visualizer hears it (spectrum not flat)', v1 && v1.distinct >= 2, JSON.stringify(v1));
    const bpmIdx = await ev(`__lit.cards.findIndex((c) => c.kind === 'widget' && c.text.startsWith('bpm'))`);
    const before = JSON.parse(await ev(`__lit.mod('gpurun').then((m) => JSON.stringify(m.gpuSoundStatus()))`));
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: ${bpmIdx}, text: ${JSON.stringify('bpm\nnumber 60..200 step 1 = 180')} })`);
    await new Promise((r) => setTimeout(r, 1500));
    const after = JSON.parse(await ev(`__lit.mod('gpurun').then((m) => JSON.stringify(m.gpuSoundStatus()))`));
    check('an edit keeps playback running (playhead advances, still ahead)', after[0]?.pos > before[0]?.pos && after[0]?.ahead > 10000, `${JSON.stringify(before)} → ${JSON.stringify(after)}`);
    const mic = await ev(`(async () => { const m = await __lit.mod('gpusound'); return m.audioIn.useMic(); })()`);
    check('🎤: the fake mic feeds the analyser', mic === true, String(mic));

    // ---- 9. textures: the (fake) webcam through cam_fx
    await d.openPage('gpu-cam', { listed: true, timeout: 60000 });
    await d.waitFor(`!!document.querySelector('.gpuview canvas')`, { timeout: 60000, label: 'cam view mounted' });
    const camBtn = await ev(`(() => { const b = [...document.querySelectorAll('.gpuview .gpureset')].find((b) => b.textContent === '📷'); return b && b.style.display !== 'none' ? (b.click(), true) : false; })()`);
    check('the webcam waits for 📷', camBtn === true);
    await d.waitFor(`/frame (\\d+)/.test(document.querySelector('.gpuview .gpustatus')?.textContent ?? '')`, { timeout: 30000, label: 'cam frames running' }).catch(async () => console.log('    status:', await statusText()));
    await new Promise((r) => setTimeout(r, 1500));
    const c1 = await canvasPixels('.gpuview canvas', 'cam-a');
    await new Promise((r) => setTimeout(r, 800));
    const c2 = await canvasPixels('.gpuview canvas', 'cam-b');
    check('webcam frames reach the kernel (picture, changing)', c1?.distinct >= 3 && diff(c1, c2) > 0.3, `${JSON.stringify(c1?.mean)} diff ${diff(c1, c2)}`);

    // ---- 5. a freeform page: live_* overlay, f32 gray display, u8 +
    //         atomics, a static readback that doesn't accumulate
    // a 2×1 PNG, red then blue, as a data: URL, gpu::image's URL path
    const png = await ev(`(async () => { const c = new OffscreenCanvas(2, 1); const g = c.getContext('2d');
        g.fillStyle = '#ff0000'; g.fillRect(0, 0, 1, 1); g.fillStyle = '#0000ff'; g.fillRect(1, 0, 1, 1);
        const b = await c.convertToBlob({ type: 'image/png' });
        return await new Promise((r) => { const f = new FileReader(); f.onload = () => r(f.result); f.readAsDataURL(b); }); })()`);
    await ev(`__lit.agentOp('goto', { name: 'goose-free', create: true })`);
    await d.waitForPage('goose-free');
    const kern = [
        'import std;',
        'import math;',
        'gpu fn wave(i: u32, out: f32[:], w: u32, time: f32) {',
        '    if i >= w * w { return; }',
        '    let x: f32 = i % w;',
        '    let y: f32 = i / w;',
        '    let s: f32 = (x + y + time * 40.0) / w;',
        '    out[i] = s - floor(s);',
        '}',
        'gpu fn tinted(p: uint2, out: float4[:], w: u32, h: u32, tint: float4) {',
        '    if p.x < w && p.y < h { out[p.y * w + p.x] = tint; }',
        '}',
        'gpu fn halves(p: uint2, img: texture2d, out: float4[:], w: u32, h: u32) {',
        '    if p.x >= w || p.y >= h { return; }',
        '    out[p.y * w + p.x] = fetch(img, if p.x < w / 2 { 0 } else { 1 }, 0);',
        '}',
        'gpu fn hist(i: u32, bytes: const u8[:], counts: u32[:], n: u32) {',
        '    if i < n { atomic_add(counts[bytes[i] as u32 % 4], 1); }',
        '}',
    ].join('\n');
    const nina = [
        'fn live_wave() -> GpuView {',
        '    let img = Gpu::buf("wave", "f32", 64 * 64);',
        '    Gpu::run([Gpu::wave(64 * 64, out = img, w = 64)]).show(img, 64, 64).scale(2.0).place(900.0, 80.0).animate()',
        '}',
        'fn show_hist() -> GpuView {',
        '    let bytes = Gpu::buf_init("bytes", "u8", [0.0, 1.0, 2.0, 3.0, 1.0, 1.0, 2.0]);',
        '    let counts = Gpu::buf("counts", "u32", 4);',
        '    Gpu::run([Gpu::hist(7, bytes = bytes, counts = counts, n = 7)]).read(counts)',
        '}',
        'let counts = Gpu::read("counts") ?? [];',
        'fn show_halves() -> GpuView {',
        '    let o = Gpu::buf("halves", "float4", 32 * 16);',
        `    Gpu::halves(32, 16, img = Gpu::image("${png}"), out = o, w = 32, h = 16).show(o).read(o)`,
        '}',
        'let halves = Gpu::read("halves") ?? [];',
        'fn show_tinted() -> GpuView {',
        '    let o = Gpu::buf("tinted", "float4", 4 * 2);',
        '    Gpu::tinted(4, 2, out = o, w = 4, h = 2, tint = [0.25, 0.5, 0.75, 1.0]).show(o).read(o)',
        '}',
        'let tinted = Gpu::read("tinted") ?? [];',
    ].join('\n');
    await ev(`__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'goose', text: ${JSON.stringify(kern)}, x: 48, y: 48 })`);
    await ev(`__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'code', text: ${JSON.stringify(nina)}, x: 48, y: 600 })`);
    await d.waitFor(`/frame \\d+/.test(document.querySelector('.livegpu .gpustatus')?.textContent ?? '')`, { timeout: 60000, label: 'live_wave overlay animating' });
    check('a live_* view lands in the overlay and animates', true);
    const counts = await d.waitFor(`(async () => { const e = await __lit.agentOp('env', {}); return e?.counts?.length === 4 ? JSON.stringify(e.counts) : false; })()`, { timeout: 30000, label: 'hist read back' }).catch((e) => String(e));
    check('u8 + atomics histogram reads back [1,3,2,1]', counts === '[1,3,2,1]', counts);
    // an unrelated edit re-runs the page; the static hist must not accumulate
    await ev(`__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'code', text: 'let unrelated = 1;', x: 48, y: 900 })`);
    await new Promise((r) => setTimeout(r, 2500));
    const again = await ev(`__lit.agentOp('env', {}).then((e) => JSON.stringify(e.counts))`);
    check('…and stays put across re-runs', again === '[1,3,2,1]', again);
    // read back rather than screenshot: this view lands beside its card, off screen
    const halves = await d.waitFor(`(async () => { const e = await __lit.agentOp('env', {}); const h = e?.halves; return Array.isArray(h) && h.length >= 128 && h[0] > 0.9 ? JSON.stringify([h.slice(0, 4), h.slice(124, 128)]) : false; })()`, { timeout: 30000, label: 'halves read back' }).catch((e) => String(e));
    let lpx, rpx;
    try { [lpx, rpx] = JSON.parse(halves); } catch {}
    const tinted = await d.waitFor(`(async () => { const e = await __lit.agentOp('env', {}); const t = e?.tinted; return Array.isArray(t) && t.length === 32 ? JSON.stringify(t.slice(28)) : false; })()`, { timeout: 30000, label: 'tinted read back' }).catch((e) => String(e));
    check('a float4 struct uniform reaches the kernel (tint = [0.25, 0.5, 0.75, 1])', tinted === '[0.25,0.5,0.75,1]', tinted);
    check('Gpu::image(url) → texture2d → fetch: red | blue', lpx?.[0] > 0.9 && lpx[2] < 0.1 && rpx?.[2] > 0.9 && rpx[0] < 0.1, halves);
    if (!lpx) console.log('    debug:', JSON.stringify(await ev(`(async () => { const e = await __lit.agentOp('env', {}); return { h: (e?.halves ?? null)?.slice?.(0, 8) ?? e?.halves, st: [...document.querySelectorAll('.gpustatus')].map((x) => x.textContent) }; })()`)));
} catch (e) {
    console.log(`  FAIL ${e?.stack ?? e}`);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'goose: all ok' : 'goose: FAILED');
process.exit(ok ? 0 : 1);
