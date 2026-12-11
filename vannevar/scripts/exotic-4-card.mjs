// The link card of /exotic-4: 1200 × 630, drawn from the page's own
// figures. The knot frames come from the same code the page runs
// (public/exotic-4/s4.js: the trefoil arc, its slices and their
// crossings), the chart from the same cited |Θn| table. This script
// writes two SVGs; typst lays them out with the words and exports the PNG.
//
//   node scripts/exotic-4-card.mjs && typst compile --ppi 144 \
//     scripts/exotic-4-card.typ public/exotic-4/card.png
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const src = readFileSync(join(here, '../public/exotic-4/s4.js'), 'utf8');
const a = src.indexOf('  const ARC'), b = src.indexOf('  const film');
const { sliceSpun, crossings, RMAX } = new Function(src.slice(a, b) + '; return { RMAX, sliceSpun, crossings };')();
const t0 = src.indexOf('  const THETA'), t1 = src.indexOf('\n', t0);
const THETA = new Function(src.slice(t0, t1) + '; return THETA;')();

const INK = '#0b0c0e', ACCENT = '#9f0f80', PAPER = '#ffffff', RULE = '#c9cdd4';

// One frame at time t as SVG paths: every curve in ink, then a short run of
// the upper strand on a paper halo at each crossing.
function frame(t, cx, cy, scale, lw) {
  const loops = sliceSpun(Math.abs(t) * RMAX);
  const over = [];
  crossings(loops, over);
  const d = (pts) => pts.map((p, k) => `${k ? 'L' : 'M'}${(cx + p.x * scale).toFixed(2)} ${(cy - p.w * scale).toFixed(2)}`).join('');
  const col = (li) => (li % 2 ? INK : ACCENT);
  let out = loops.map((L, li) => `<path d="${d(L)}" fill="none" stroke="${col(li)}" stroke-width="${lw}" stroke-linecap="round" stroke-linejoin="round"/>`).join('');
  for (const [li, i] of over) {
    const run = loops[li].slice(Math.max(0, i - 3), Math.min(loops[li].length, i + 5));
    out += `<path d="${d(run)}" fill="none" stroke="${PAPER}" stroke-width="${lw * 3.6}" stroke-linecap="round"/>`;
    out += `<path d="${d(run)}" fill="none" stroke="${col(li)}" stroke-width="${lw}" stroke-linecap="round"/>`;
  }
  return out;
}

// the film: the middle frame large, a strip of five frames below it
{
  const W = 520, H = 560;
  let s = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">`;
  s += `<line x1="40" y1="215" x2="${W - 40}" y2="215" stroke="${RULE}" stroke-width="1.5" stroke-dasharray="5 6"/>`;
  s += frame(0, W / 2, 215, 37, 4.2);
  const ts = [-0.9, -0.6, -0.3, 0.3, 0.6, 0.9];
  ts.forEach((t, i) => {
    const x = 14 + i * 84;
    s += `<rect x="${x}" y="440" width="76" height="76" rx="6" fill="${PAPER}" stroke="${RULE}" stroke-width="1.5"/>`;
    s += frame(t, x + 38, 478, 5.6, 1.6);
  });
  s += `<text x="${W / 2}" y="548" text-anchor="middle" font-family="Helvetica Neue" font-size="17" fill="${INK}">t →   the film of Artin’s spun trefoil, computed</text>`;
  s += '</svg>';
  writeFileSync(join(here, 'exotic-4-film.svg'), s);
}

// the chart: |Θn| for n = 1..15, log scale, n = 4 an empty dashed column
{
  const W = 560, H = 210, x0 = 8, base = 170, top = 18;
  const lg = (v) => base - (Math.log10(v) / Math.log10(16256)) * (base - top - 22) - 10;
  const bw = (W - x0 - 4) / 15;
  let s = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">`;
  s += `<line x1="${x0}" y1="${base}" x2="${W}" y2="${base}" stroke="${INK}" stroke-width="1.5"/>`;
  for (let n = 1; n <= 15; n++) {
    const v = THETA[n], x = x0 + (n - 1) * bw + 4, w = bw - 8;
    if (v === null) {
      s += `<rect x="${x}" y="${top}" width="${w}" height="${base - top}" fill="none" stroke="${ACCENT}" stroke-width="3" stroke-dasharray="7 6"/>`;
      s += `<text x="${x + w / 2}" y="${top + 62}" text-anchor="middle" font-family="Helvetica Neue" font-weight="bold" font-size="34" fill="${ACCENT}">?</text>`;
    } else {
      const y = lg(v);
      s += `<rect x="${x}" y="${y}" width="${w}" height="${base - y}" fill="${INK}"/>`;
      if (v > 1) s += `<text x="${x + w / 2}" y="${y - 6}" text-anchor="middle" font-family="Helvetica Neue" font-size="14" fill="${INK}">${v.toLocaleString('en-US')}</text>`;
    }
    s += `<text x="${x + w / 2}" y="${base + 22}" text-anchor="middle" font-family="Helvetica Neue" font-size="15" fill="${n === 4 ? ACCENT : INK}"${n === 4 ? ' font-weight="bold"' : ''}>${n}</text>`;
  }
  s += '</svg>';
  writeFileSync(join(here, 'exotic-4-chart.svg'), s);
}
const mid = sliceSpun(0);
console.log(`middle frame: ${mid.length} curve, ${crossings(mid)} crossings`);
