// Cut the LIFE pictures (Crimi's plates, the Bush photograph and the
// advertisements) out of the scanned pages for the /as-we-may-think
// reproduction.
//
//   node scripts/life-art.mjs <dir of page PNGs>
//
// The pages come from the PDF that host/web/aswe/life/life.json names
// (`pdfimages -png <pdf> <dir>/p` gives p-000.png … p-007.png). Each box
// in life.json is cut, set in grey, given an even tone (levels stretched
// to the page's own black and white), sharpened a little and written as
// AVIF and WebP at two sizes to life-art/ (1x: half the scan's width,
// 2x: the scan's width). life-art/ is not public/: astro.config.mjs
// copies it into dist/life/ only when ESSAY_TEXT in site.mjs is 'full',
// because the scans are LIFE's, under copyright (the devlog has the
// renewal record). life-art/sizes.json records each picture's size.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const sharp = require('sharp');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const life = JSON.parse(fs.readFileSync(path.join(root, '../host/web/aswe/life/life.json'), 'utf8'));
const src = process.argv[2];
if (!src) {
    console.error('usage: node scripts/life-art.mjs <dir with p-000.png … p-007.png>');
    process.exit(2);
}
const out = path.join(root, 'life-art');
fs.mkdirSync(out, { recursive: true });
const K = 1280 / 900;
const pageImg = (pg) => path.join(src, `p-00${life.source.pages.indexOf(pg)}.png`);
const items = [...life.plates.map((p) => ({ id: `plate-${p.id}`, page: p.page, box: p.box })), ...life.ads.map((a) => ({ id: `ad-${a.id}`, page: a.page, box: a.box }))];
const sizes = {};
let bytes = 0;
for (const it of items) {
    const [x, y, w, h] = it.box.map((v) => Math.round(v * K));
    const base = sharp(pageImg(it.page)).extract({ left: x, top: y, width: w, height: h }).grayscale().normalise({ lower: 1, upper: 99 }).sharpen({ sigma: 0.6 });
    const buf = await base.png().toBuffer();
    for (const [tag, width] of [['1x', Math.round(w / 2)], ['2x', w]]) {
        const img = sharp(buf).resize({ width });
        const a = await img.clone().avif({ quality: 52, effort: 6 }).toBuffer();
        const wb = await img.clone().webp({ quality: 74, effort: 6 }).toBuffer();
        fs.writeFileSync(path.join(out, `${it.id}-${tag}.avif`), a);
        fs.writeFileSync(path.join(out, `${it.id}-${tag}.webp`), wb);
        bytes += a.length + wb.length;
    }
    sizes[it.id] = { w, h };
}
fs.writeFileSync(path.join(out, 'sizes.json'), JSON.stringify(sizes, null, 1) + '\n');
console.log(`life-art: ${items.length} pictures, ${(bytes / 1024).toFixed(0)} KB in AVIF and WebP at 1x and 2x`);
