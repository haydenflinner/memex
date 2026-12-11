// Crop regions of the LIFE scans (boxes in 900-px review coordinates), upscale, OCR.
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
const require = createRequire('/Users/wow/code/dsa/.claude/worktrees/agent-a1b5e1524d3421f3b/vannevar/package.json');
const sharp = require('sharp');
const D = '/private/tmp/claude-501/-Users-wow-orca-workspaces-dsa-pelican/02048d9d-5583-4fe3-b16b-bfa3b6af0283/scratchpad/aswe-page';
const K = 1280 / 900;
const PAGE_IMG = { 112: 0, 113: 1, 114: 2, 116: 3, 118: 4, 121: 5, 123: 6, 124: 7 };
export const REGIONS = process.argv[3] === "ads" ? Object.entries(JSON.parse(fs.readFileSync(`${D}/ads-boxes.json`, "utf8"))).map(([k, [pg, box]]) => ({ id: `ad-${k}`, img: PAGE_IMG[pg], box, psm: 11 })) : JSON.parse(fs.readFileSync(`${D}/regions.json`, "utf8"));
fs.mkdirSync(`${D}/ocr`, { recursive: true });
const only = process.argv[2];
for (const r of REGIONS) {
    if (only && !r.id.startsWith(only)) continue;
    const [x, y, w, h] = r.box.map((v) => Math.round(v * K));
    const png = `${D}/ocr/${r.id}.png`;
    await sharp(`${D}/life-img/p-00${r.img}.png`).extract({ left: x, top: y, width: w, height: h }).grayscale().resize({ width: w * 3 }).sharpen().png().toFile(png);
    execFileSync('tesseract', [png, `${D}/ocr/${r.id}`, '--psm', String(r.psm ?? 6), '-l', 'eng'], { stdio: 'ignore' });
    console.log(r.id, fs.readFileSync(`${D}/ocr/${r.id}.txt`, 'utf8').length);
}
