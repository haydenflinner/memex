// Tier 3 Dual-Backend Visual Parity Contact Sheets (?paint=darkly vs ?paint=lina)
// + Interactive Frame-Time & 500-Stroke Soak Benchmark.
// Renders identical deterministic scenes on BOTH backends, computes PSNR / ΔE2000 /
// SSIM / bbox IoU via pure-Lina `golden.gen.ts`, and writes 4 labeled side-by-side
// PNG contact sheets for visual inspection.
import { writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { compareDualBackendBuffers } from '../src/paint/golden.gen.ts';

const OUT_DIR = process.env.PARITY_OUT_DIR || '/tmp/darkly-lina-parity';
mkdirSync(OUT_DIR, { recursive: true });

const ALL_27_BRUSHES = [
    'Fine Ink', 'Ink Pen', 'Calligraphy', 'Rough Ink', 'Highlighter', 'Airbrush', 'Crosshatch', 'Halftone',
    'Pencil', 'Charcoal', 'Hair', 'Sponge',
    'Smooth Watercolor', 'Rough Watercolor',
    'Checker', 'Dashes', 'Diagonals', 'Dither', 'Dot Grid', 'Grid', 'Scanlines', 'Speckle',
    'Smudge', 'Blur', 'Liquify',
    'Rainbow', 'Clone',
];

const ALL_16_BLENDS = [
    'normal', 'multiply', 'darken', 'color_burn',
    'screen', 'lighten', 'color_dodge', 'linear_dodge',
    'overlay', 'soft_light', 'hard_light', 'difference',
    'hue', 'saturation', 'color', 'luminosity',
];

const ALL_14_FILTERS = [
    { id: 'invert', params: {} },
    { id: 'brightness_contrast', params: { brightness: 0.15, contrast: 0.3 } },
    { id: 'hsv', params: { hue: 90, saturation: 0.2, value: 0.05 } },
    { id: 'levels', params: { master: [0.1, 0.9, 1.2, 0.0, 1.0] } },
    { id: 'black_and_white', params: {} },
    { id: 'curves', params: { rgb: [[0, 0], [0.25, 0.15], [0.5, 0.35], [0.75, 0.72], [1, 1]] } },
    { id: 'pixelate', params: { scale: 3 } },
    { id: 'lens_blur', params: { radius: 0.25 } },
    { id: 'chromatic_aberration', params: { aberrations: [{ offset: [4, 0], scale: 1, color: [1, 0, 0], blur: 0 }, { offset: [0, 0], scale: 1, color: [0, 1, 0], blur: 0 }, { offset: [-4, 0], scale: 1, color: [0, 0, 1], blur: 0 }] } },
    { id: 'painting', params: { kernel_size: 3 } },
    { id: 'grain', params: { amount: 0.35, speed: 0 } },
    { id: 'rainy_glass', params: { density: 0.5, speed: 0 } },
    { id: 'vhs', params: { intensity: 0.5, speed: 0 } },
    { id: 'frozen', params: { frost: 0.45, intensity: 0.45 } },
];

const { base: BASE, close } = await serve();

async function runBackendCaptures(mode) {
    process.env.LIT_PAINT = mode;
    const d = await Driver.launch();
    try {
        await d.boot(BASE);
        await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: `${mode}-engine` });

        const captures = await d.eval(`(async () => {
            const mode = ${JSON.stringify(mode)};
            const brushes = ${JSON.stringify(ALL_27_BRUSHES)};
            const blends = ${JSON.stringify(ALL_16_BLENDS)};
            const filters = ${JSON.stringify(ALL_14_FILTERS)};

            const pb = await __lit.mod('paintbackend');
            const sess = pb.createPaintSession();
            const makeEngine = async (w, h) => {
                const c = document.createElement('canvas');
                c.width = w; c.height = h;
                const handle = await sess.createHandle(c, w, h, 100);
                const eng = pb.createPaintEngine(handle);
                eng.api.setViewTransform({ pan_x: 0, pan_y: 0, zoom: 1, rotation: 0, mirror_h: false, screen_w: w, screen_h: h, dpr: 1 });
                // Keep a permanent sentinel bottom layer so removeLayers never hits darkly's "Cannot delete the last layer"
                const sentinel = await eng.api.addRaster({ anchor: null });
                eng.api.setLayerVisible({ id: sentinel, visible: false });
                return eng;
            };
            const exportRgba = async (eng) => {
                for (let i = 0; i < 3; i++) {
                    eng.render(0.5);
                    await new Promise((r) => requestAnimationFrame(r));
                }
                eng.api.startExport();
                for (let i = 0; i < 120; i++) {
                    eng.render(0.5);
                    const img = await eng.api.pollExportResult();
                    if (img && img.bytes && img.bytes.length === img.width * img.height * 4) {
                        return { w: img.width, h: img.height, b64: (() => {
                            let s = '';
                            for (let k = 0; k < img.bytes.length; k += 32768) s += String.fromCharCode(...img.bytes.subarray(k, k + 32768));
                            return btoa(s);
                        })() };
                    }
                    await new Promise((r) => requestAnimationFrame(r));
                }
                throw new Error('export timed out on ' + mode);
            };

            const drawSwatchBase = async (eng, lid, w, h) => {
                // Draw colorful bars + gradient so blends/filters/wet brushes have rich input
                await eng.api.brushLoad({ name: 'Ink Pen' });
                await eng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.08 });
                const cols = [[0.9, 0.18, 0.18, 1], [0.16, 0.72, 0.28, 1], [0.18, 0.36, 0.92, 1], [0.95, 0.78, 0.12, 1]];
                for (let b = 0; b < 4; b++) {
                    eng.api.setForegroundColor({ rgba: cols[b] });
                    await eng.api.beginStroke({ id: lid });
                    const y = Math.round((h * (b + 0.5)) / 4);
                    for (let i = 0; i <= 12; i++) {
                        eng.api.strokeTo({ op: { op: 'brush_stroke', x: 12 + (i * (w - 24)) / 12, y, pressure: 0.9, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: i * 10 } });
                    }
                    eng.api.endStroke();
                }
            };

            // 1. All 27 brushes (160x64 each)
            const brushOut = {};
            const BW = 160, BH = 64;
            const bEng = await makeEngine(BW, BH);
            // Hydrate Nina brushes (Fine Ink)
            const nb = await __lit.mod('ninabrushes');
            await nb.hydrateNinaBrushes(bEng);
            for (const name of brushes) {
                const paper = await bEng.api.addRaster({ anchor: null });
                bEng.api.fillBackgroundColor({ id: paper, rgba: [252, 250, 245, 255] });
                const lid = await bEng.api.addRaster({ anchor: null });
                if (name === 'Smudge' || name === 'Blur' || name === 'Liquify' || name === 'Clone') {
                    await drawSwatchBase(bEng, lid, BW, BH);
                    if (name === 'Clone') bEng.api.setCloneSource({ x: 35, y: 20, layer: null });
                }
                await bEng.api.brushLoad({ name });
                await bEng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: name === 'Fine Ink' ? 0.025 : 0.08 });
                bEng.api.setForegroundColor({ rgba: [0.15, 0.25, 0.72, 1] });
                bEng.api.setStrokeSeed({ seed: 12345 });
                bEng.api.setColorJitter({ jitter: { hue: 0, saturation: 0, value: 0 } });
                bEng.api.clearColorMap();
                await bEng.api.beginStroke({ id: lid });
                for (let i = 0; i <= 24; i++) {
                    const t = i / 24;
                    const x = 18 + t * (BW - 36);
                    const y = BH / 2 + Math.sin(t * Math.PI * 2) * 14;
                    const p = 0.25 + 0.75 * Math.sin(t * Math.PI);
                    bEng.api.strokeTo({ op: { op: 'brush_stroke', x, y, pressure: p, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: i * 12 } });
                }
                bEng.api.endStroke();
                brushOut[name] = await exportRgba(bEng);
                await bEng.api.removeLayers({ ids: [paper, lid] });
            }
            bEng.free();

            // 2. All 16 W3C blend modes (96x64 each)
            const blendOut = {};
            const MW = 96, MH = 64;
            const mEng = await makeEngine(MW, MH);
            for (const bm of blends) {
                const paper = await mEng.api.addRaster({ anchor: null });
                mEng.api.fillBackgroundColor({ id: paper, rgba: [240, 240, 240, 255] });
                const base = await mEng.api.addRaster({ anchor: null });
                await drawSwatchBase(mEng, base, MW, MH);
                const top = await mEng.api.addRaster({ anchor: null });
                await mEng.api.brushLoad({ name: 'Ink Pen' });
                await mEng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.14 });
                mEng.api.setForegroundColor({ rgba: [0.85, 0.35, 0.65, 1] });
                await mEng.api.beginStroke({ id: top });
                for (let i = 0; i <= 10; i++) {
                    mEng.api.strokeTo({ op: { op: 'brush_stroke', x: 16 + i * 6.4, y: 12 + i * 4.0, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: i * 10 } });
                }
                mEng.api.endStroke();
                mEng.api.setBlendMode({ id: top, type_id: bm });
                mEng.api.setOpacity({ id: top, opacity: 0.8 });
                blendOut[bm] = await exportRgba(mEng);
                await mEng.api.removeLayers({ ids: [paper, base, top] });
            }
            mEng.free();

            // 3. All 14 filters & veils (112x72 each)
            const filterOut = {};
            const FW = 112, FH = 72;
            const fEng = await makeEngine(FW, FH);
            for (const flt of filters) {
                const paper = await fEng.api.addRaster({ anchor: null });
                fEng.api.fillBackgroundColor({ id: paper, rgba: [248, 245, 240, 255] });
                const base = await fEng.api.addRaster({ anchor: null });
                await drawSwatchBase(fEng, base, FW, FH);
                const fx = await fEng.api.addFilter({ pipeline: flt.id, params: flt.params, anchor: null });
                filterOut[flt.id] = await exportRgba(fEng);
                await fEng.api.removeLayers({ ids: [paper, base, fx] });
            }
            fEng.free();

            // 4. Tools & multi-layer / mask / LiveSpec composite (192x128 each)
            const toolsOut = {};
            const TW = 192, TH = 128;
            const tEng = await makeEngine(TW, TH);
            // 4a. Flood fill inside closed box
            {
                const paper = await tEng.api.addRaster({ anchor: null });
                tEng.api.fillBackgroundColor({ id: paper, rgba: [255, 255, 255, 255] });
                const lid = await tEng.api.addRaster({ anchor: null });
                await tEng.api.brushLoad({ name: 'Ink Pen' });
                await tEng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.025 });
                tEng.api.setForegroundColor({ rgba: [0.1, 0.1, 0.1, 1] });
                await tEng.api.beginStroke({ id: lid });
                const box = [[36, 24], [156, 24], [156, 104], [36, 104], [36, 24]];
                for (let e = 1; e < box.length; e++) {
                    for (let k = 0; k <= 12; k++) {
                        const x = box[e - 1][0] + ((box[e][0] - box[e - 1][0]) * k) / 12;
                        const y = box[e - 1][1] + ((box[e][1] - box[e - 1][1]) * k) / 12;
                        tEng.api.strokeTo({ op: { op: 'brush_stroke', x, y, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: (e * 13 + k) * 8 } });
                    }
                }
                tEng.api.endStroke();
                await tEng.api.beginStroke({ id: lid });
                tEng.api.strokeTo({ op: { op: 'flood_fill', x: 96, y: 64, r: 230, g: 70, b: 50, a: 255, tolerance: 32 } });
                tEng.api.endStroke();
                toolsOut.flood_fill = await exportRgba(tEng);
                await tEng.api.removeLayers({ ids: [paper, lid] });
            }
            // 4b. Linear gradient
            {
                const paper = await tEng.api.addRaster({ anchor: null });
                tEng.api.fillBackgroundColor({ id: paper, rgba: [255, 255, 255, 255] });
                const lid = await tEng.api.addRaster({ anchor: null });
                await tEng.api.beginStroke({ id: lid });
                tEng.api.strokeTo({ op: { op: 'linear_gradient', x0: 20, y0: 20, x1: 172, y1: 108, r0: 25, g0: 110, b0: 240, a0: 255, r1: 245, g1: 185, b1: 35, a1: 255 } });
                tEng.api.endStroke();
                toolsOut.linear_gradient = await exportRgba(tEng);
                await tEng.api.removeLayers({ ids: [paper, lid] });
            }
            // 4c. Magic Wand selection + clipped paint (available on lina; darkly fallback shows base)
            {
                const paper = await tEng.api.addRaster({ anchor: null });
                tEng.api.fillBackgroundColor({ id: paper, rgba: [255, 255, 255, 255] });
                const lid = await tEng.api.addRaster({ anchor: null });
                tEng.api.selectRect({ x: 24, y: 24, w: 64, h: 80, mode: 'replace' });
                await tEng.api.beginStroke({ id: lid });
                tEng.api.strokeTo({ op: { op: 'flood_fill', x: 40, y: 40, r: 220, g: 200, b: 60, a: 255, tolerance: 255 } });
                tEng.api.endStroke();
                tEng.api.selectRect({ x: 108, y: 24, w: 64, h: 80, mode: 'replace' });
                await tEng.api.beginStroke({ id: lid });
                tEng.api.strokeTo({ op: { op: 'flood_fill', x: 120, y: 40, r: 220, g: 200, b: 60, a: 255, tolerance: 255 } });
                tEng.api.endStroke();
                tEng.api.clearSelection();
                if (typeof tEng.api.selectMagicWand === 'function') {
                    tEng.api.selectMagicWand({ id: lid, seed_canvas: { x: 48, y: 64 }, tolerance: 16, mode: 'replace' });
                    const over = await tEng.api.addRaster({ anchor: lid });
                    await tEng.api.brushLoad({ name: 'Ink Pen' });
                    await tEng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.3 });
                    tEng.api.setForegroundColor({ rgba: [0.12, 0.45, 0.92, 1] });
                    await tEng.api.beginStroke({ id: over });
                    tEng.api.strokeTo({ op: { op: 'brush_stroke', x: 30, y: 64, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: 0 } });
                    tEng.api.strokeTo({ op: { op: 'brush_stroke', x: 160, y: 64, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: 20 } });
                    tEng.api.endStroke();
                    tEng.api.clearSelection();
                    toolsOut.magic_wand = await exportRgba(tEng);
                    await tEng.api.removeLayers({ ids: [paper, lid, over] });
                } else {
                    toolsOut.magic_wand = await exportRgba(tEng);
                    await tEng.api.removeLayers({ ids: [paper, lid] });
                }
            }
            // 4d. Multi-layer + mask + LiveSpec vector composite
            {
                const paper = await tEng.api.addRaster({ anchor: null });
                tEng.api.fillBackgroundColor({ id: paper, rgba: [250, 248, 242, 255] });
                const vec = await tEng.api.addText({ content: '', x: 0, y: 0, anchor: -1, italic: false });
                await tEng.api.setVectorObjects({
                    id: vec.id,
                    objects: [
                        { kind: 'rect', x: 18, y: 18, w: 72, h: 92, fill: [45, 130, 220, 255], stroke: [15, 40, 90, 255], stroke_w: 3, transform: null },
                        { kind: 'ellipse', x: 96, y: 24, w: 78, h: 78, fill: [240, 120, 45, 220], stroke: null, stroke_w: null, transform: null },
                    ],
                });
                const ink = await tEng.api.addRaster({ anchor: null });
                await drawSwatchBase(tEng, ink, TW, TH);
                tEng.api.setBlendMode({ id: ink, type_id: 'multiply' });
                tEng.api.setOpacity({ id: ink, opacity: 0.75 });
                await tEng.api.addMask({ id: ink });
                const tree = await tEng.api.layerTree();
                const node = tree.layers.find((n) => n.id === ink);
                const mid = node?.modifiers?.find((m) => m.kind === 'mask')?.id;
                if (mid != null) {
                    await tEng.api.brushLoad({ name: 'Ink Pen' });
                    await tEng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.14 });
                    tEng.api.setForegroundColor({ rgba: [0, 0, 0, 1] });
                    await tEng.api.beginStroke({ id: mid });
                    tEng.api.strokeTo({ op: { op: 'brush_stroke', x: 56, y: 64, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: 0 } });
                    tEng.api.endStroke();
                }
                toolsOut.composite_mask_vec = await exportRgba(tEng);
                await tEng.api.removeLayers({ ids: [paper, vec.id, ink] });
            }
            tEng.free();

            // 5. Interactive frame-time & 500-stroke VRAM/heap soak (lina only)
            let soak = null;
            if (mode === 'lina') {
                const sEng = await makeEngine(1654, 2339);
                const paper = await sEng.api.addRaster({ anchor: null });
                sEng.api.fillBackgroundColor({ id: paper, rgba: [255, 255, 255, 255] });
                const lid = await sEng.api.addRaster({ anchor: null });
                await sEng.api.brushLoad({ name: 'Ink Pen' });
                await sEng.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.03 });
                const heap0 = performance.memory?.usedJSHeapSize ?? 0;
                const frameTimes = [];
                const tStart = performance.now();
                for (let s = 0; s < 500; s++) {
                    sEng.api.setForegroundColor({ rgba: [(s % 7) / 7, ((s * 3) % 7) / 7, ((s * 5) % 7) / 7, 1] });
                    await sEng.api.beginStroke({ id: lid });
                    const y = 80 + ((s * 17) % 2100);
                    const x0 = 80 + ((s * 53) % 1200);
                    for (let k = 0; k <= 6; k++) {
                        sEng.api.strokeTo({ op: { op: 'brush_stroke', x: x0 + k * 25, y: y + Math.sin(k) * 10, pressure: 0.65, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: k * 8 } });
                    }
                    sEng.api.endStroke();
                    if (s % 10 === 0) {
                        const ft0 = performance.now();
                        sEng.render(s * 0.016);
                        frameTimes.push(performance.now() - ft0);
                    }
                }
                const totalMs = performance.now() - tStart;
                // 30 undo + 30 redo cycles
                for (let u = 0; u < 30; u++) sEng.api.undo();
                for (let u = 0; u < 30; u++) sEng.api.redo();
                const heap1 = performance.memory?.usedJSHeapSize ?? 0;
                frameTimes.sort((a, b) => a - b);
                soak = {
                    strokes: 500,
                    totalMs: Math.round(totalMs),
                    avgStrokeMs: +(totalMs / 500).toFixed(2),
                    frameP50Ms: +(frameTimes[Math.floor(frameTimes.length * 0.5)] ?? 0).toFixed(2),
                    frameP95Ms: +(frameTimes[Math.floor(frameTimes.length * 0.95)] ?? 0).toFixed(2),
                    frameMaxMs: +(frameTimes[frameTimes.length - 1] ?? 0).toFixed(2),
                    heapBeforeMB: +(heap0 / 1048576).toFixed(1),
                    heapAfterMB: +(heap1 / 1048576).toFixed(1),
                    heapDeltaMB: +((heap1 - heap0) / 1048576).toFixed(1),
                };
                sEng.free();
            }

            sess.free();
            return { brushOut, blendOut, filterOut, toolsOut, soak };
        })()`, true);
        return captures;
    } finally {
        await d.close();
    }
}

function unb64(b64) {
    return Uint8Array.from(Buffer.from(b64, 'base64'));
}

// Render labeled side-by-side contact sheet PNG inside Chrome Canvas2D
async function renderContactSheetPng(driver, title, rows, colsPerRow = 3) {
    const pngB64 = await driver.eval(`(async () => {
        const title = ${JSON.stringify(title)};
        const rows = ${JSON.stringify(rows)};
        const cols = ${colsPerRow};
        const cellPad = 14, labelH = 22, hdrH = 38;
        const sw = rows[0].w, sh = rows[0].h;
        const trioW = sw * 3 + 8;
        const cellW = trioW + cellPad;
        const cellH = sh + labelH + cellPad;
        const nRows = Math.ceil(rows.length / cols);
        const W = cols * cellW + cellPad;
        const H = hdrH + nRows * cellH + cellPad;
        const c = document.createElement('canvas');
        c.width = W; c.height = H;
        const g = c.getContext('2d');
        g.fillStyle = '#181a1f';
        g.fillRect(0, 0, W, H);
        g.fillStyle = '#f2f4f8';
        g.font = 'bold 16px system-ui, sans-serif';
        g.fillText(title + '   [ Left: ?paint=darkly  |  Middle: ?paint=lina  |  Right: 4x |diff| ]', cellPad, 25);

        const putB64 = (b64, dx, dy, w, h) => {
            const bin = atob(b64);
            const u = new Uint8ClampedArray(bin.length);
            for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
            g.putImageData(new ImageData(u, w, h), dx, dy);
        };
        const putDiff = (bA, bB, dx, dy, w, h) => {
            const a = atob(bA), b = atob(bB);
            const u = new Uint8ClampedArray(a.length);
            for (let i = 0; i < a.length; i += 4) {
                u[i] = Math.min(255, Math.abs(a.charCodeAt(i) - b.charCodeAt(i)) * 4);
                u[i + 1] = Math.min(255, Math.abs(a.charCodeAt(i + 1) - b.charCodeAt(i + 1)) * 4);
                u[i + 2] = Math.min(255, Math.abs(a.charCodeAt(i + 2) - b.charCodeAt(i + 2)) * 4);
                u[i + 3] = 255;
            }
            g.putImageData(new ImageData(u, w, h), dx, dy);
        };

        rows.forEach((r, idx) => {
            const col = idx % cols;
            const row = Math.floor(idx / cols);
            const x = cellPad + col * cellW;
            const y = hdrH + row * cellH;
            g.fillStyle = '#262a33';
            g.fillRect(x - 2, y - 2, trioW + 4, sh + labelH + 2);
            putB64(r.darkly, x, y, r.w, r.h);
            putB64(r.lina, x + r.w + 4, y, r.w, r.h);
            putDiff(r.darkly, r.lina, x + (r.w + 4) * 2, y, r.w, r.h);
            g.fillStyle = '#dce2ec';
            g.font = '11px ui-monospace, monospace';
            g.fillText(r.label, x + 2, y + r.h + 15);
        });
        return c.toDataURL('image/png').split(',')[1];
    })()`, true);
    return Buffer.from(pngB64, 'base64');
}

try {
    console.log('Capturing ?paint=darkly reference swatches...');
    const darkly = await runBackendCaptures('darkly');
    console.log('Capturing ?paint=lina swatches + 500-stroke soak...');
    const lina = await runBackendCaptures('lina');

    const summarize = (cat, names, mapA, mapB) => {
        const rows = [];
        let psnrSum = 0, deSum = 0, ssimSum = 0, iouSum = 0, n = 0;
        for (const name of names) {
            const a = mapA[name], b = mapB[name];
            if (!a || !b) continue;
            const m = compareDualBackendBuffers(unb64(a.b64), unb64(b.b64), a.w, a.h);
            const psnr = Number.isFinite(m.psnr) ? m.psnr : 99.9;
            psnrSum += psnr; deSum += m.meanDeltaE; ssimSum += m.ssim; iouSum += m.bboxIoU; n++;
            rows.push({
                name, w: a.w, h: a.h, darkly: a.b64, lina: b.b64,
                label: `${name}  PSNR:${psnr.toFixed(1)}dB dE:${m.meanDeltaE.toFixed(2)} SSIM:${m.ssim.toFixed(2)} IoU:${m.bboxIoU.toFixed(2)}`,
                metrics: { psnrDb: +psnr.toFixed(2), meanDeltaE2000: +m.meanDeltaE.toFixed(3), ssim: +m.ssim.toFixed(3), bboxIoU: +m.bboxIoU.toFixed(3) },
            });
        }
        return {
            category: cat,
            count: n,
            avgPsnrDb: +(psnrSum / n).toFixed(2),
            avgDeltaE2000: +(deSum / n).toFixed(3),
            avgSsim: +(ssimSum / n).toFixed(3),
            avgBboxIoU: +(iouSum / n).toFixed(3),
            rows,
        };
    };

    const sBrushes = summarize('brushes_27', ALL_27_BRUSHES, darkly.brushOut, lina.brushOut);
    const sBlends = summarize('blends_16', ALL_16_BLENDS, darkly.blendOut, lina.blendOut);
    const sFilters = summarize('filters_veils_14', ALL_14_FILTERS.map((f) => f.id), darkly.filterOut, lina.filterOut);
    const sTools = summarize('tools_composite', ['flood_fill', 'linear_gradient', 'magic_wand', 'composite_mask_vec'], darkly.toolsOut, lina.toolsOut);

    // Render all 4 PNG contact sheets using one lightweight Chrome canvas
    const dPng = await Driver.launch();
    try {
        await dPng.boot(BASE);
        writeFileSync(join(OUT_DIR, 'contact_brushes_27.png'), await renderContactSheetPng(dPng, '27 Built-in Brushes', sBrushes.rows, 3));
        writeFileSync(join(OUT_DIR, 'contact_blends_16.png'), await renderContactSheetPng(dPng, '16 W3C Blend Modes', sBlends.rows, 4));
        writeFileSync(join(OUT_DIR, 'contact_filters_veils_14.png'), await renderContactSheetPng(dPng, '10 Static Filters + 4 Animated Veils', sFilters.rows, 3));
        writeFileSync(join(OUT_DIR, 'contact_tools_composite.png'), await renderContactSheetPng(dPng, 'Flood Fill, Linear Gradient, Magic Wand (Lina) & Mask/Vector Composite', sTools.rows, 2));
    } finally {
        await dPng.close();
    }

    const report = {
        outDir: OUT_DIR,
        brushes_27: { count: sBrushes.count, avgPsnrDb: sBrushes.avgPsnrDb, avgDeltaE2000: sBrushes.avgDeltaE2000, avgSsim: sBrushes.avgSsim, avgBboxIoU: sBrushes.avgBboxIoU },
        blends_16: { count: sBlends.count, avgPsnrDb: sBlends.avgPsnrDb, avgDeltaE2000: sBlends.avgDeltaE2000, avgSsim: sBlends.avgSsim, avgBboxIoU: sBlends.avgBboxIoU },
        filters_veils_14: { count: sFilters.count, avgPsnrDb: sFilters.avgPsnrDb, avgDeltaE2000: sFilters.avgDeltaE2000, avgSsim: sFilters.avgSsim, avgBboxIoU: sFilters.avgBboxIoU },
        tools_composite: {
            count: sTools.count,
            avgPsnrDb: sTools.avgPsnrDb,
            avgDeltaE2000: sTools.avgDeltaE2000,
            avgSsim: sTools.avgSsim,
            perItem: Object.fromEntries(sTools.rows.map((r) => [r.name, r.metrics])),
        },
        soak_500_strokes: lina.soak,
    };
    writeFileSync(join(OUT_DIR, 'parity_report.json'), JSON.stringify(report, null, 2));
    console.log('PARITY_REPORT:', JSON.stringify(report, null, 2));
} finally {
    await close();
}
