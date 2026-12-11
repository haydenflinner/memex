// The link card of /printers: 1200 × 630, drawn from the page's own model
// (public/printers/printers.js) at tonight's numbers. This script writes
// the chart SVG and the figures; typst sets them and exports the PNG.
//
//   node scripts/printers-card.mjs && typst compile --ppi 144 \
//     scripts/printers-card.typ public/printers/card.png
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
await import(join(here, '../public/printers/printers.js'));
const { MODEL: m, yearOf, total } = globalThis.__printersModel;
const INK = '#0b0c0e', ACCENT = '#9f0f80', RULE = '#d6d9de';
const W = 560, H = 400, x0 = 10, x1 = W - 70, y0 = H - 30, y1 = 12, PMAX = 40;
const pts = { sq: [], A: [], B: [], C: [] };
for (let p = 0; p <= PMAX; p += 0.5) { const y = yearOf(m, p); for (const k in pts) pts[k].push([p, total(y[k], m)]); }
const ymax = Math.max(...Object.values(pts).flat().map((q) => q[1])) * 1.05;
const X = (p) => x0 + (p / PMAX) * (x1 - x0), Y = (v) => y0 - (v / ymax) * (y0 - y1);
const style = { sq: `stroke="${INK}" stroke-width="2"`, A: `stroke="${ACCENT}" stroke-width="3"`, B: `stroke="${INK}" stroke-width="2" stroke-dasharray="9 6"`, C: `stroke="${ACCENT}" stroke-width="3" stroke-dasharray="2 5" stroke-linecap="round"` };
const label = { sq: 'now', A: 'A: bottle, in the room', B: 'B: used laser', C: 'C: print shop' };
let s = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">`;
for (let i = 1; i <= 4; i++) s += `<line x1="${x0}" x2="${x1}" y1="${Y((ymax / 4.2) * i)}" y2="${Y((ymax / 4.2) * i)}" stroke="${RULE}" stroke-width="1"/>`;
s += `<line x1="${x0}" x2="${x1}" y1="${y0}" y2="${y0}" stroke="${INK}" stroke-width="1.5"/>`;
s += `<line x1="${X(m.pages)}" x2="${X(m.pages)}" y1="${y1}" y2="${y0}" stroke="#777" stroke-width="1.2" stroke-dasharray="3 4"/>`;
s += `<text x="${X(m.pages) + 6}" y="${y1 + 14}" font-family="Helvetica Neue" font-size="15" fill="#555">you: ${m.pages}/day</text>`;
for (const k of ['sq', 'B', 'C', 'A']) {
  s += `<path d="${pts[k].map(([p, v], i) => `${i ? 'L' : 'M'}${X(p).toFixed(1)} ${Y(v).toFixed(1)}`).join('')}" fill="none" ${style[k]}/>`;
  const [lp, lv] = pts[k][pts[k].length - 1];
  s += `<text x="${X(lp) + 6}" y="${Y(lv) + 5}" font-family="Helvetica Neue" font-size="15" fill="${k === 'A' || k === 'C' ? ACCENT : INK}">${k === 'A' ? 'A' : k === 'sq' ? 'now' : k}</text>`;
}
s += `<text x="${x1}" y="${y0 + 24}" text-anchor="end" font-family="Helvetica Neue" font-size="15" fill="#555">sheets a day →</text>`;
s += '</svg>';
writeFileSync(join(here, 'printers-chart.svg'), s);
const y = yearOf(m);
const saved = y.sq.hours - y.A.hours;
const facts = { savedHours: Math.round(saved), savedMoney: Math.round(y.sq.money - y.A.money), refillsNow: Math.round(y.sq.parts.refills), refillsB: Math.round(y.B.parts.refills * 10) / 10 };
writeFileSync(join(here, 'printers-card.json'), JSON.stringify(facts));
console.log(facts, label.sq);
