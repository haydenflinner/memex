#!/usr/bin/env node
// compare.js: measure two dashboard pictures the same way.
//
//   node openbridge/compare.js --ref <reference.png> --nina <scene.png> [--out DIR]
//
// --ref is a screenshot of the OpenBridge Conning PSV demo. The script crops
// it to the app (everything that is not the recorder's near-black frame).
// The screenshot is NOT in the repo: its redistribution status is unknown.
// --nina is the conning scene's canvas as e2e/conning_try.lina saves it: the
// picture on a transparent margin, 2 canvas px per scene px.
//
// Both pictures are brought to one pixel grid before any measure: the Nina
// scene is area-averaged onto the reference's app size, so a pixel means the
// same physical area in both. Lengths are then reported in CSS px, which is
// the reference's device px divided by its device scale (app width / 1536).
//
// Every measure runs the same code on both images. Nothing is tuned per
// image. The thresholds are named constants below. Writes `compare.json`
// and `compare.md` to --out (default: openbridge/out, untracked).
import { PNG } from 'pngjs';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };

export const CSS_W = 1536;            // the app's CSS width in both pictures
export const TOL_EMPTY = 4;           // max channel distance to a ground colour: empty
export const TOL_NEAR = 12;           // ... near-empty
export const INK_Y = 150;             // luminance below this is ink (text, icons, needles)
export const CELL = 16;               // occupancy grid cell, CSS px
export const BLOB_JOIN = 2;           // CSS px: content closer than this is one element
export const BANDS = [[5, 8], [8, 12], [12, 16], [16, 20], [20, Infinity]]; // glyph cap bands, CSS px

// ---- images ------------------------------------------------------------

function load(p) {
    const im = PNG.sync.read(readFileSync(p));
    return { w: im.width, h: im.height, d: im.data };
}
function crop(im, x0, y0, w, h) {
    const d = Buffer.alloc(w * h * 4);
    for (let y = 0; y < h; y++) im.d.copy(d, y * w * 4, ((y0 + y) * im.w + x0) * 4, ((y0 + y) * im.w + x0 + w) * 4);
    return { w, h, d };
}
/// The bounding box of pixels for which `keep(r, g, b, a)` holds.
function bbox(im, keep) {
    let x0 = im.w, y0 = im.h, x1 = -1, y1 = -1;
    for (let y = 0; y < im.h; y++) for (let x = 0; x < im.w; x++) {
        const i = (y * im.w + x) * 4;
        if (keep(im.d[i], im.d[i + 1], im.d[i + 2], im.d[i + 3])) {
            if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y;
        }
    }
    return { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 };
}
/// Area-average resample to `w`×`h` (each target pixel averages the source
/// area it covers), alpha composited over white.
function resample(im, w, h) {
    const d = Buffer.alloc(w * h * 4);
    const sx = im.w / w, sy = im.h / h;
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
        const fx0 = x * sx, fx1 = (x + 1) * sx, fy0 = y * sy, fy1 = (y + 1) * sy;
        let r = 0, g = 0, b = 0, tot = 0;
        for (let yy = Math.floor(fy0); yy < Math.ceil(fy1); yy++) {
            const wy = Math.min(fy1, yy + 1) - Math.max(fy0, yy);
            for (let xx = Math.floor(fx0); xx < Math.ceil(fx1); xx++) {
                const wx = Math.min(fx1, xx + 1) - Math.max(fx0, xx);
                const i = (Math.min(im.h - 1, yy) * im.w + Math.min(im.w - 1, xx)) * 4;
                const a = im.d[i + 3] / 255, wt = wx * wy;
                r += (im.d[i] * a + 255 * (1 - a)) * wt; g += (im.d[i + 1] * a + 255 * (1 - a)) * wt; b += (im.d[i + 2] * a + 255 * (1 - a)) * wt;
                tot += wt;
            }
        }
        const o = (y * w + x) * 4;
        d[o] = Math.round(r / tot); d[o + 1] = Math.round(g / tot); d[o + 2] = Math.round(b / tot); d[o + 3] = 255;
    }
    return { w, h, d };
}

const lum = (r, g, b) => 0.2126 * r + 0.7152 * g + 0.0722 * b;
const dist = (a, b) => Math.max(Math.abs(a[0] - b[0]), Math.abs(a[1] - b[1]), Math.abs(a[2] - b[2]));

// ---- measures ------------------------------------------------------------

/// The ground colours, found by where they are, the same way in both
/// pictures: the panel colour is the most common colour of the body, the
/// app ground is the median colour of the left-most CSS px column of the
/// body (the outer margin), and the bar colour is the median of the top
/// bar's row 22 between CSS x 600 and 1100 (an empty stretch of it).
function grounds(im) {
    const k = im.w / CSS_W;
    const top = Math.round(50 * k);
    const count = new Map();
    for (let y = top; y < im.h; y++) for (let x = 0; x < im.w; x++) {
        const i = (y * im.w + x) * 4;
        const key = (im.d[i] << 16) | (im.d[i + 1] << 8) | im.d[i + 2];
        count.set(key, (count.get(key) ?? 0) + 1);
    }
    const [pk] = [...count].sort((a, b) => b[1] - a[1])[0];
    const med = (pts) => [0, 1, 2].map((c) => median(pts.map(([x, y]) => im.d[(y * im.w + x) * 4 + c])));
    const ground = med(Array.from({ length: im.h - top }, (_, j) => [Math.round(0.5 * k), top + j]));
    const bar = med(Array.from({ length: Math.round(500 * k) }, (_, j) => [Math.round(600 * k) + j, Math.round(22 * k)]));
    return [
        { role: 'panel', rgb: [pk >> 16, (pk >> 8) & 255, pk & 255] },
        { role: 'ground', rgb: ground },
        { role: 'bar', rgb: bar },
    ];
}

/// Flat pixels: every channel varies by at most 8 over the 3×3 CSS px
/// around the pixel. Colour-agnostic: a white ring's inside is flat, its
/// edges are not.
function flatMask(im) {
    const k = im.w / CSS_W, r = Math.max(1, Math.round(1.5 * k));
    const out = new Uint8Array(im.w * im.h);
    for (let y = r; y < im.h - r; y++) for (let x = r; x < im.w - r; x++) {
        let flat = true;
        const i0 = (y * im.w + x) * 4;
        for (let dy = -r; dy <= r && flat; dy++) for (let dx = -r; dx <= r; dx++) {
            const i = ((y + dy) * im.w + x + dx) * 4;
            if (Math.abs(im.d[i] - im.d[i0]) > 8 || Math.abs(im.d[i + 1] - im.d[i0 + 1]) > 8 || Math.abs(im.d[i + 2] - im.d[i0 + 2]) > 8) { flat = false; break; }
        }
        out[y * im.w + x] = flat ? 1 : 0;
    }
    return out;
}

function masks(im, gs) {
    const n = im.w * im.h;
    const empty = new Uint8Array(n), near = new Uint8Array(n), ink = new Uint8Array(n);
    for (let p = 0; p < n; p++) {
        const c = [im.d[p * 4], im.d[p * 4 + 1], im.d[p * 4 + 2]];
        const dmin = Math.min(...gs.map((g) => dist(c, g.rgb)));
        empty[p] = dmin <= TOL_EMPTY ? 1 : 0;
        near[p] = dmin <= TOL_NEAR ? 1 : 0;
        ink[p] = lum(...c) < INK_Y && dmin > TOL_NEAR ? 1 : 0;
    }
    return { empty, near, ink };
}

/// Connected components (8-neighbour) of a mask: bbox and pixel count each.
function components(mask, w, h) {
    const seen = new Uint8Array(w * h), out = [], stack = [];
    for (let s = 0; s < w * h; s++) {
        if (!mask[s] || seen[s]) continue;
        let x0 = w, y0 = h, x1 = 0, y1 = 0, area = 0;
        stack.push(s); seen[s] = 1;
        while (stack.length) {
            const p = stack.pop(), x = p % w, y = (p / w) | 0;
            area++; if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y;
            for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
                const nx = x + dx, ny = y + dy;
                if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
                const q = ny * w + nx;
                if (mask[q] && !seen[q]) { seen[q] = 1; stack.push(q); }
            }
        }
        out.push({ x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1, area });
    }
    return out;
}

function dilate(mask, w, h, r) {
    const out = new Uint8Array(w * h);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
        if (!mask[y * w + x]) continue;
        for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++) {
            const nx = x + dx, ny = y + dy;
            if (nx >= 0 && ny >= 0 && nx < w && ny < h) out[ny * w + nx] = 1;
        }
    }
    return out;
}

const median = (xs) => { if (!xs.length) return null; const s = [...xs].sort((a, b) => a - b); return s[(s.length - 1) >> 1]; };
const r1 = (v) => (v === null ? null : Math.round(v * 10) / 10);
const r3 = (v) => Math.round(v * 1000) / 1000;

/// Glyph-like ink components and the peaks of their heights. A glyph is
/// 5–48 CSS px tall, 0.12–1.1 of its height wide, and fills 12–85% of its
/// box: digits, capitals and most lower-case letters pass, hairlines,
/// panels and long bars do not. Icons of glyph size pass too; that noise
/// is the same for both pictures.
function glyphs(ink, im, k) {
    const comps = components(ink, im.w, im.h).map((c) => ({ ...c, hc: c.h / k, wc: c.w / k }));
    const g = comps.filter((c) => c.hc >= 5 && c.hc <= 48 && c.wc >= 0.12 * c.hc && c.wc <= 1.1 * c.hc && c.area / (c.w * c.h) >= 0.12 && c.area / (c.w * c.h) <= 0.85);
    const bins = new Map();
    for (const c of g) { const b = Math.round(c.hc); bins.set(b, (bins.get(b) ?? 0) + 1); }
    const peaks = [...bins].filter(([b, n]) => n >= 3 && n >= (bins.get(b - 1) ?? 0) && n >= (bins.get(b + 1) ?? 0)).sort((a, b) => b[1] - a[1]).slice(0, 6).map(([b, n]) => ({ height_css: b, count: n }));
    const big = g.filter((c) => c.hc >= 16), small = g.filter((c) => c.hc < 12);
    // stroke width of the big glyphs: ink area over half the ink perimeter
    const stroke = big.map((c) => {
        let area = 0, edge = 0;
        for (let y = c.y; y < c.y + c.h; y++) for (let x = c.x; x < c.x + c.w; x++) {
            const p = y * im.w + x;
            if (!ink[p]) continue;
            area++;
            if (!ink[p - 1] || !ink[p + 1] || !ink[p - im.w] || !ink[p + im.w]) edge++;
        }
        return edge ? (2 * area) / edge / k : 0;
    });
    // each glyph's core colour: the median of its darkest quarter of pixels
    for (const c of g) {
        const px = [];
        for (let y = c.y; y < c.y + c.h; y++) for (let x = c.x; x < c.x + c.w; x++) { const p = y * im.w + x; if (ink[p]) px.push([im.d[p * 4], im.d[p * 4 + 1], im.d[p * 4 + 2]]); }
        px.sort((a, b) => lum(...a) - lum(...b));
        const core = px.slice(0, Math.max(1, px.length >> 2));
        c.core = [0, 1, 2].map((ch) => median(core.map((q) => q[ch])));
    }
    const hs = g.map((c) => c.hc).sort((a, b) => a - b);
    const pct = (q) => (hs.length ? hs[Math.min(hs.length - 1, Math.floor(q * hs.length))] : null);
    const bands = BANDS.map(([lo, hi]) => { const inb = g.filter((c) => c.hc >= lo && c.hc < hi); return { cap_css: `${lo}-${hi === Infinity ? '' : hi}`, count: inb.length, median_cap_css: r1(median(inb.map((c) => c.hc))) }; });
    return {
        glyphs: g.length,
        glyph_list: g,
        cap_p50_css: r1(pct(0.5)),
        cap_p90_css: r1(pct(0.9)),
        cap_bands: bands,
        height_peaks: peaks,
        readout_cap_css: r1(median(big.map((c) => c.hc))),
        readout_glyphs: big.length,
        label_cap_css: r1(median(small.map((c) => c.hc))),
        label_glyphs: small.length,
        readout_stroke_css: r1(median(stroke)),
    };
}

/// Gutters: columns (then rows inside each column band) where at least 92%
/// of the body pixels are the ground colour that is not the panel colour.
function gutters(im, gs, k, barCss) {
    const panel = gs.find((g) => g.role === 'panel').rgb, ground = gs.find((g) => g.role === 'ground').rgb;
    const top = Math.round((barCss + 2) * k);
    const isG = (x, y) => { const i = (y * im.w + x) * 4; return dist([im.d[i], im.d[i + 1], im.d[i + 2]], ground) <= TOL_NEAR; };
    const runs = (n, test) => { const out = []; let s = -1; for (let i = 0; i <= n; i++) { const t = i < n && test(i); if (t && s < 0) s = i; if (!t && s >= 0) { out.push([s, i - 1]); s = -1; } } return out; };
    const colG = runs(im.w, (x) => { let c = 0; for (let y = top; y < im.h; y++) c += isG(x, y); return c / (im.h - top) >= 0.92; });
    const toCss = ([a, b]) => ({ at: r1(a / k), width: r1((b - a + 1) / k) });
    const vert = colG.map(toCss);
    // bands between vertical gutters, then their horizontal gutters
    const edges = [0, ...colG.flatMap(([a, b]) => [a, b + 1]), im.w];
    const bands = [];
    for (let i = 0; i + 1 < edges.length; i += 2) if (edges[i + 1] - edges[i] > 20 * k) bands.push([edges[i], edges[i + 1]]);
    const horiz = bands.map(([x0, x1]) => ({
        band_css: [r1(x0 / k), r1(x1 / k)],
        gutters: runs(im.h - top, (j) => { let c = 0; for (let x = x0; x < x1; x++) c += isG(x, top + j); return c / (x1 - x0) >= 0.92; })
            .map(([a, b]) => ({ at: r1((a + top) / k), width: r1((b - a + 1) / k) })).filter((g) => g.width < 40),
    }));
    return { panel_rgb: panel, ground_rgb: ground, vertical: vert, horizontal: horiz };
}

/// Panel insets: for each panel (a band cut at its horizontal gutters), the
/// distance from its edge to the nearest ink pixel, in CSS px.
function insets(ink, im, g, k) {
    const out = [];
    for (const band of g.horizontal) {
        const [bx0, bx1] = band.band_css.map((v) => Math.round(v * k));
        const cuts = [Math.round((44 + 2) * k), ...band.gutters.flatMap((gt) => [Math.round(gt.at * k), Math.round((gt.at + gt.width) * k)]), im.h];
        for (let i = 0; i + 1 < cuts.length; i += 2) {
            const y0 = cuts[i], y1 = cuts[i + 1];
            if (y1 - y0 < 30 * k) continue;
            let x0 = Infinity, x1 = -1, yy0 = Infinity, yy1 = -1;
            for (let y = y0; y < y1; y++) for (let x = bx0; x < bx1; x++) if (ink[y * im.w + x]) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); yy0 = Math.min(yy0, y); yy1 = Math.max(yy1, y); }
            if (x1 < 0) continue;
            out.push({ panel_css: [r1(bx0 / k), r1(y0 / k), r1((bx1 - bx0) / k), r1((y1 - y0) / k)], left: r1((x0 - bx0) / k), top: r1((yy0 - y0) / k), right: r1((bx1 - 1 - x1) / k), bottom: r1((y1 - 1 - yy1) / k) });
        }
    }
    return out;
}

/// Edge sharpness: across each vertical gutter's two edges, on 40 rows of
/// the body, the 10%–90% rise of the panel-to-ground step, in device px.
/// A crisp edge rises in 1–2 px; a scaled or video-compressed capture
/// spreads it. This says how far the capture itself softens marks.
function edgeRise(im, g, k) {
    const out = [];
    const y0 = Math.round(80 * k), y1 = Math.round(820 * k);
    for (const gt of g.vertical.slice(1, -1)) {
        const a = Math.round(gt.at * k), b = Math.round((gt.at + gt.width) * k);
        for (let j = 0; j < 40; j++) {
            const y = Math.round(y0 + ((y1 - y0) * j) / 39);
            for (const [from, dir] of [[a - 1, 1], [b, -1]]) {
                const L = (x) => lum(im.d[(y * im.w + x) * 4], im.d[(y * im.w + x) * 4 + 1], im.d[(y * im.w + x) * 4 + 2]);
                const hi = L(from - 6 * dir), lo = L(from + dir * Math.round(gt.width * k / 2));
                if (hi - lo < 10) continue;
                let x10 = null, x90 = null;
                for (let s = -6; s <= Math.round(gt.width * k / 2); s++) {
                    const t = (hi - L(from + s * dir)) / (hi - lo);
                    if (x10 === null && t >= 0.1) x10 = s;
                    if (x90 === null && t >= 0.9) x90 = s;
                }
                if (x10 !== null && x90 !== null) out.push(x90 - x10 + 1);
            }
        }
    }
    return { median_px: median(out), samples: out.length };
}

// ---- angular size and the sunlight model ---------------------------------

/// Assumptions, stated: the 1536-px-wide CSS viewport fills a 1920×1080
/// panel at 125% scaling (1920 / 1536 = 1.25, the Windows default for that
/// size), so one CSS px is 1.25 device px. Two panels: a 24-inch and a
/// 27-inch 16:9 monitor. Two eye distances: 600 mm seated at the console,
/// 1000 mm standing. These are assumptions about a bridge, not measures.
export const VIEWING = {
    css_per_device: 1 / 1.25,
    screens: [{ name: '24in 1920x1080', pitch_mm: 0.2767 }, { name: '27in 1920x1080', pitch_mm: 0.3113 }],
    distances_mm: [600, 1000],
};
const arcmin = (mm, d) => (2 * Math.atan(mm / 2 / d) * 180 / Math.PI) * 60;
function angular(capCss) {
    if (capCss === null) return null;
    return VIEWING.screens.flatMap((s) => VIEWING.distances_mm.map((d) => ({ screen: s.name, distance_mm: d, cap_mm: r1(capCss * 1.25 * s.pitch_mm), arcmin: r1(arcmin(capCss * 1.25 * s.pitch_mm, d)) })));
}

/// MODEL, not a measure: the contrast a reader gets when sunlight reflects
/// off the screen. Display white is 300 cd/m² and a colour's luminance is
/// its relative luminance times that; the screen reflects 2% of the
/// illuminance as a diffuse surface (L = E·R/π). Ambient: 500 lx (lit
/// bridge), 10 000 lx (overcast daylight through windows), 50 000 lx (sun
/// on the screen). It uses the ink and ground colours measured from each
/// picture, so it says how the measured colours fare, nothing about a real
/// monitor's anti-glare or brightness.
export const SUN = { white_cd: 300, reflect: 0.02, lux: [500, 10000, 50000] };
const lin = (c) => { c /= 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
const relLum = ([r, g, b]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
function sunModel(inkRgb, groundRgb) {
    return SUN.lux.map((E) => {
        const amb = (E * SUN.reflect) / Math.PI;
        const lt = relLum(inkRgb) * SUN.white_cd + amb, lg = relLum(groundRgb) * SUN.white_cd + amb;
        return { lux: E, contrast_ratio: r1(Math.max(lt, lg) / Math.min(lt, lg)) };
    });
}
/// MODEL: the share of text glyphs a reader can take in at a distance and
/// an ambient light, counting a glyph when its cap height is at least 16
/// arcmin (on the 24 inch assumption) and its core colour keeps 3:1
/// contrast against the panel colour under the sun model. Thresholds are
/// the commonly cited ISO 9241-303 minimum and a common 3:1 floor.
export const LEGIBLE = [[600, 500], [800, 10000], [1000, 10000], [1000, 50000]];
function legibility(gl, panel) {
    const pitch = VIEWING.screens[0].pitch_mm * 1.25;
    return LEGIBLE.map(([d, E]) => {
        const amb = (E * SUN.reflect) / Math.PI;
        const ok = gl.filter((c) => {
            const lt = relLum(c.core) * SUN.white_cd + amb, lg = relLum(panel) * SUN.white_cd + amb;
            return arcmin(c.hc * pitch, d) >= 16 && Math.max(lt, lg) / Math.min(lt, lg) >= 3;
        }).length;
        return { distance_mm: d, lux: E, legible_glyphs: ok, share: r3(gl.length ? ok / gl.length : 0) };
    });
}

/// The ink of the readout glyphs: for each glyph 16 CSS px or taller, the
/// median colour of its darkest quarter of pixels (the stroke core, not
/// the anti-aliased rim); then the glyph whose core is the median by
/// luminance. Blue and black readouts both count, as they stand.
function inkColour(ink, im, k) {
    const comps = components(ink, im.w, im.h).filter((c) => c.h / k >= 16 && c.h / k <= 48 && c.w / k >= 0.12 * c.h / k && c.w <= 1.1 * c.h && c.area / (c.w * c.h) >= 0.12 && c.area / (c.w * c.h) <= 0.85);
    const cores = comps.map((c) => {
        const px = [];
        for (let y = c.y; y < c.y + c.h; y++) for (let x = c.x; x < c.x + c.w; x++) { const p = y * im.w + x; if (ink[p]) px.push([im.d[p * 4], im.d[p * 4 + 1], im.d[p * 4 + 2]]); }
        px.sort((a, b) => lum(...a) - lum(...b));
        const core = px.slice(0, Math.max(1, px.length >> 2));
        return [0, 1, 2].map((ch) => median(core.map((q) => q[ch])));
    }).sort((a, b) => lum(...a) - lum(...b));
    return cores.length ? cores[(cores.length - 1) >> 1] : [0, 0, 0];
}

// ---- the report ------------------------------------------------------------

export function measure(im, name) {
    const k = im.w / CSS_W;
    const gs = grounds(im);
    const m = masks(im, gs);
    const n = im.w * im.h;
    const sum = (a) => a.reduce((s, v) => s + v, 0);
    // occupancy: grid cells holding any non-near-empty pixel
    const cw = CELL * k, cols = Math.floor(im.w / cw), rows = Math.floor(im.h / cw);
    let occ = 0;
    for (let gy = 0; gy < rows; gy++) for (let gx = 0; gx < cols; gx++) {
        let hit = false;
        for (let y = Math.floor(gy * cw); y < Math.floor((gy + 1) * cw) && !hit; y++) for (let x = Math.floor(gx * cw); x < Math.floor((gx + 1) * cw); x++) if (!m.near[y * im.w + x]) { hit = true; break; }
        occ += hit;
    }
    const content = m.near.map((v) => 1 - v);
    const blobs = components(dilate(content, im.w, im.h, Math.max(1, Math.round(BLOB_JOIN * k / 2))), im.w, im.h).filter((c) => c.area / (k * k) >= 4);
    const areaCss = (im.w / k) * (im.h / k);
    const g = gutters(im, gs, k, 44);
    const gl = glyphs(m.ink, im, k);
    const inkRgb = inkColour(m.ink, im, k);
    const flat = flatMask(im);
    return {
        name,
        size_px: [im.w, im.h],
        device_per_css: r3(k),
        grounds: gs,
        flat_fraction: r3(sum(flat) / n),
        empty_fraction: r3(sum(m.empty) / n),
        near_empty_fraction: r3(sum(m.near) / n),
        content_fraction: r3(1 - sum(m.near) / n),
        ink_fraction: r3(sum(m.ink) / n),
        occupied_cells_fraction: r3(occ / (cols * rows)),
        elements: blobs.length,
        elements_per_10k_css_px2: r1(blobs.length / (areaCss / 10000)),
        ...Object.fromEntries(Object.entries(gl).filter(([k2]) => k2 !== 'glyph_list')),
        readout_angular: angular(gl.readout_cap_css),
        label_angular: angular(gl.label_cap_css),
        gutters: g,
        edge_rise: edgeRise(im, g, k),
        insets: insets(m.ink, im, g, k),
        ink_rgb: inkRgb,
        sun_model: sunModel(inkRgb, g.panel_rgb),
        legibility_model: legibility(gl.glyph_list, g.panel_rgb),
    };
}

function table(a, b) {
    const row = (label, x, y, better = '') => `| ${label} | ${x ?? '–'} | ${y ?? '–'} | ${better} |`;
    const gv = (r) => r.gutters.vertical.map((g) => g.width).join(', ');
    const gh = (r) => r.gutters.horizontal.map((h) => h.gutters.map((g) => g.width).join('/')).join('; ');
    const ins = (r, side) => r1(median(r.insets.map((i) => i[side])));
    const ang = (r, key, i) => r[key]?.[i]?.arcmin;
    const L = [
        `| measure | ${a.name} | ${b.name} | note |`, '|---|---|---|---|',
        row('flat fraction (no edge within 1.5 CSS px)', a.flat_fraction, b.flat_fraction),
        row('empty fraction (≤4 from panel/ground/bar colour)', a.empty_fraction, b.empty_fraction),
        row('near-empty fraction (≤12)', a.near_empty_fraction, b.near_empty_fraction),
        row('content fraction', a.content_fraction, b.content_fraction),
        row('ink fraction (dark marks)', a.ink_fraction, b.ink_fraction),
        row(`occupied ${CELL}px cells`, a.occupied_cells_fraction, b.occupied_cells_fraction),
        row('elements (blobs joined at 2px)', a.elements, b.elements),
        row('elements per 10k CSS px²', a.elements_per_10k_css_px2, b.elements_per_10k_css_px2),
        row('cap height of glyphs ≥16 px, CSS px (median)', a.readout_cap_css, b.readout_cap_css),
        row('readout glyphs counted', a.readout_glyphs, b.readout_glyphs),
        row('readout stroke width, CSS px', a.readout_stroke_css, b.readout_stroke_css),
        row('label cap height, CSS px (median, glyphs <12px)', a.label_cap_css, b.label_cap_css),
        row('label glyphs counted', a.label_glyphs, b.label_glyphs),
        row('largest band (≥20 px): median cap, CSS px', a.cap_bands.at(-1).median_cap_css, b.cap_bands.at(-1).median_cap_css),
        row('glyph cap p50 / p90, CSS px', `${a.cap_p50_css} / ${a.cap_p90_css}`, `${b.cap_p50_css} / ${b.cap_p90_css}`),
        row(`glyphs by cap band ${BANDS.map(([l, h]) => `${l}-${h === Infinity ? '' : h}`).join(' | ')}`, a.cap_bands.map((x) => x.count).join(' | '), b.cap_bands.map((x) => x.count).join(' | ')),
        row('glyph height peaks (px×count)', a.height_peaks.map((p) => `${p.height_css}×${p.count}`).join(' '), b.height_peaks.map((p) => `${p.height_css}×${p.count}`).join(' ')),
        row('vertical gutters, CSS px', gv(a), gv(b)),
        row('horizontal gutters per column, CSS px', gh(a), gh(b)),
        row('panel inset left/top/right/bottom (median)', ['left', 'top', 'right', 'bottom'].map((s) => ins(a, s)).join('/'), ['left', 'top', 'right', 'bottom'].map((s) => ins(b, s)).join('/')),
        row('readout cap, arcmin: 24in @600 / @1000 mm', `${ang(a, 'readout_angular', 0)} / ${ang(a, 'readout_angular', 1)}`, `${ang(b, 'readout_angular', 0)} / ${ang(b, 'readout_angular', 1)}`, 'assumed screen'),
        row('label cap, arcmin: 24in @600 / @1000 mm', `${ang(a, 'label_angular', 0)} / ${ang(a, 'label_angular', 1)}`, `${ang(b, 'label_angular', 0)} / ${ang(b, 'label_angular', 1)}`, 'assumed screen'),
        row('edge rise 10–90%, device px (capture sharpness)', a.edge_rise.median_px, b.edge_rise.median_px),
        row('readout ink, median glyph core RGB', a.ink_rgb.join(','), b.ink_rgb.join(',')),
        ...LEGIBLE.map(([d, E], i) => row(`MODEL legible glyph share at ${d} mm, ${E} lx (≥16 arcmin and ≥3:1)`, `${a.legibility_model[i].share} (${a.legibility_model[i].legible_glyphs})`, `${b.legibility_model[i].share} (${b.legibility_model[i].legible_glyphs})`, 'model, not measured')),
        ...SUN.lux.map((E, i) => row(`MODEL contrast ratio at ${E} lx`, a.sun_model[i].contrast_ratio, b.sun_model[i].contrast_ratio, 'model, not measured')),
    ];
    return L.join('\n');
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    const refPath = arg('--ref', process.env.OB_REF), ninaPath = arg('--nina'), out = arg('--out', join(here, 'out'));
    if (!refPath || !ninaPath) { console.error('usage: compare.js --ref <openbridge.png> --nina <scene.png> [--out DIR]'); process.exit(2); }
    const refRaw = load(refPath);
    // the app is everything brighter than the recorder's frame
    const app = bbox(refRaw, (r, g, b) => lum(r, g, b) > 40);
    const ref = crop(refRaw, app.x, app.y, app.w, app.h);
    const ninaRaw = load(ninaPath);
    const sc = bbox(ninaRaw, (r, g, b, a) => a > 0);
    const nina = resample(crop(ninaRaw, sc.x, sc.y, sc.w, sc.h), ref.w, ref.h);
    const a = measure(ref, 'OpenBridge demo'), b = measure(nina, 'Nina conning');
    mkdirSync(out, { recursive: true });
    const report = { generated_by: 'host/web/openbridge/compare.js', ref_crop: app, nina_crop: sc, constants: { CSS_W, TOL_EMPTY, TOL_NEAR, INK_Y, CELL, BLOB_JOIN }, viewing: VIEWING, sun_model: SUN, openbridge: a, nina: b };
    writeFileSync(join(out, 'compare.json'), JSON.stringify(report, null, 1) + '\n');
    const md = table(a, b);
    writeFileSync(join(out, 'compare.md'), md + '\n');
    writeFileSync(join(out, 'nina-on-ref-grid.png'), PNG.sync.write(Object.assign(new PNG({ width: nina.w, height: nina.h }), { data: nina.d })));
    console.log(md);
}
