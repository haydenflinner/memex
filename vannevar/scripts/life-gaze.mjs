// The glance for LIFE's opening picture: Crimi's scientist looks down
// the page; on a hover or a tap his eyes turn toward the reader.
//
//   node scripts/life-gaze.mjs
//
// Nothing is drawn. Each iris is moved by a smooth warp of the scan
// itself (a rigid core, so the sighting square in the left lens stays
// square, and a smoothstep falloff, so the lids and lashes stay put).
// Six frames of the move are written as one vertical strip with alpha,
// cropped to the band that holds both eyes, to
// life-art/plate-cyclops-gaze.webp, and the band's place in the picture
// to life-art/gaze.json. LifePage.astro sets the strip over the picture
// and public/gaze.js steps through it. The strip is cut from LIFE's
// scan, so like the rest of life-art/ it ships only in a full build.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const sharp = require('sharp');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const art = path.join(root, 'life-art');
const SRC = path.join(art, 'plate-cyclops-2x.webp');

// In the 2x scan's pixels: iris centre, how far it moves at the end of
// the glance, the rigid radius and the radius where the warp ends.
const EYES = [
    { cx: 628, cy: 482, dx: -11, dy: 2, r0: 30, r1: 62 },
    { cx: 930, cy: 452, dx: -10, dy: 6, r0: 18, r1: 42 },
];
const FRAMES = [0, 0.12, 0.35, 0.65, 0.88, 1];
const FEATHER = 6; // px of alpha fade past r1, where the warp is already identity

const { data, info } = await sharp(SRC).grayscale().raw().toBuffer({ resolveWithObject: true });
const W = info.width, H = info.height;
const pad = FEATHER + 2;
const bx0 = Math.floor(Math.min(...EYES.map((e) => e.cx - e.r1))) - pad;
const by0 = Math.floor(Math.min(...EYES.map((e) => e.cy - e.r1))) - pad;
const bx1 = Math.ceil(Math.max(...EYES.map((e) => e.cx + e.r1))) + pad;
const by1 = Math.ceil(Math.max(...EYES.map((e) => e.cy + e.r1))) + pad;
const bw = bx1 - bx0, bh = by1 - by0;

const px = (x, y) => data[Math.min(H - 1, Math.max(0, y)) * W + Math.min(W - 1, Math.max(0, x))];
function sample(x, y) {
    const x0 = Math.floor(x), y0 = Math.floor(y), fx = x - x0, fy = y - y0;
    const a = px(x0, y0), b = px(x0 + 1, y0), c = px(x0, y0 + 1), d = px(x0 + 1, y0 + 1);
    return (a * (1 - fx) + b * fx) * (1 - fy) + (c * (1 - fx) + d * fx) * fy;
}
const smooth = (u) => u * u * (3 - 2 * u);

const strip = Buffer.alloc(bw * bh * FRAMES.length * 2); // grey + alpha
FRAMES.forEach((t, f) => {
    for (let j = 0; j < bh; j++) {
        for (let i = 0; i < bw; i++) {
            const x = bx0 + i, y = by0 + j;
            let sx = x, sy = y, alpha = 0;
            for (const e of EYES) {
                const d = Math.hypot(x - e.cx, y - e.cy);
                const g = 1 - smooth(Math.min(1, Math.max(0, (d - e.r0) / (e.r1 - e.r0))));
                sx -= e.dx * t * g;
                sy -= e.dy * t * g;
                alpha = Math.max(alpha, 1 - smooth(Math.min(1, Math.max(0, (d - e.r1) / FEATHER))));
            }
            const o = ((f * bh + j) * bw + i) * 2;
            strip[o] = Math.round(sample(sx, sy));
            strip[o + 1] = Math.round(alpha * 255);
        }
    }
});
const out = path.join(art, 'plate-cyclops-gaze.webp');
await sharp(strip, { raw: { width: bw, height: bh * FRAMES.length, channels: 2 } }).webp({ quality: 88, alphaQuality: 90 }).toFile(out);
const geo = { w: W, h: H, x: bx0, y: by0, bw, bh, frames: FRAMES.length };
fs.writeFileSync(path.join(art, 'gaze.json'), JSON.stringify(geo, null, 1) + '\n');
console.log(out, fs.statSync(out).size, 'bytes', geo);
