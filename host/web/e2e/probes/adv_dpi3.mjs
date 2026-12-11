// adv prose sharpness vs zoom: if the live vector layer rasters at
// 1px/unit, glyph edges stay equally soft regardless of zoom.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import zlib from 'node:zlib';
import fs from 'node:fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

function png(buf) {
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  if (!buf.subarray(0, 8).equals(sig)) throw 'not png';
  let off = 8, w = 0, h = 0, idat = [];
  while (off < buf.length) {
    const len = buf.readUInt32BE(off), typ = buf.subarray(off + 4, off + 8).toString();
    if (typ === 'IHDR') { w = buf.readUInt32BE(off + 8); h = buf.readUInt32BE(off + 12); }
    else if (typ === 'IDAT') idat.push(buf.subarray(off + 8, off + 8 + len));
    off += 12 + len;
  }
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = w * 4 + 1, px = Buffer.alloc(w * h * 4);
  let prev = Buffer.alloc(w * 4);
  for (let y = 0; y < h; y++) {
    const ft = raw[y * stride], cur = raw.subarray(y * stride + 1, (y + 1) * stride), out = px.subarray(y * w * 4, (y + 1) * w * 4);
    for (let x = 0; x < w * 4; x++) {
      const a = x >= 4 ? out[x - 4] : 0, b = prev[x], c = x >= 4 ? prev[x - 4] : 0;
      let v = cur[x];
      if (ft === 1) v = (v + a) & 255; else if (ft === 2) v = (v + b) & 255;
      else if (ft === 3) v = (v + ((a + b) >> 1)) & 255;
      else if (ft === 4) { const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c); v = (v + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c)) & 255; }
      out[x] = v;
    }
    prev = out;
  }
  return { w, h, px };
}

function stats(name, path, clip) {
  const { w, h, px } = png(fs.readFileSync(path));
  const [x0, y0, x1, y1] = clip;
  const at = (x, y) => px[((y | 0) * w + (x | 0)) * 4];
  const inkRows = new Map();
  for (let y = Math.max(0, y0); y < Math.min(h, y1); y++)
    for (let x = Math.max(0, x0); x < Math.min(w, x1); x++) {
      const g = at(x, y);
      if (g < 170) inkRows.set(y, (inkRows.get(y) || 0) + 1);
    }
  const rows = [...inkRows.keys()].filter((y) => inkRows.get(y) > 2);
  const bands = []; let run = [];
  for (const y of rows) {
    if (run.length && y - run[run.length - 1] > 3) { if (run.length > 2) bands.push([run[0], run[run.length - 1]]); run = []; }
    run.push(y);
  }
  if (run.length > 2) bands.push([run[0], run[run.length - 1]]);
  // edge softness: walk the row through the first text band's darkest
  // column and count px in each paper->ink transition
  let soft = 0, n = 0;
  if (bands.length) {
    const [by0, by1] = bands[0];
    for (let y = by0 + 1; y < by1; y++) {
      let prev = at(x0, y), t0 = -1;
      for (let x = x0 + 1; x < x1; x++) {
        const g = at(x, y);
        if (t0 < 0 && g < 220) t0 = x;                    // left paper
        else if (t0 >= 0 && g < 120 && prev >= 120) {      // crossing down
          const w2 = x - t0; if (w2 < 12) { soft += w2; n++; }
          t0 = -1;
        }
        prev = g;
      }
    }
  }
  console.log(name, 'bands:', bands.map((b) => `${b[0]}-${b[1]} (${b[1] - b[0] + 1}px)`).join(', '),
    '| avg edge px:', n ? (soft / n).toFixed(2) : 'n/a', `(n=${n})`);
}

try {
  await d.navigate(BASE);
  await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
  await ev(`if (__lit.game.on()) __lit.game.stop()`);
  await ev(`__lit.openPage('adv-room')`);
  await d.waitFor(`__lit.doc.name() === 'adv-room'`, { timeout: 30000 });
  await sleep(1500);

  // the carved overlay should hold the scene's prose blocks
  const dom = await ev(`(() => {
    const els = [...document.querySelectorAll('.liveprose .proseimg')];
    return els.map((c) => ({ w: c.offsetWidth, h: c.offsetHeight, css: [c.style.width, c.style.height], svg: !!c.querySelector('svg') }));
  })()`);
  console.log('liveprose canvases:', JSON.stringify(dom));
  if (!dom?.length) throw new Error('no .liveprose canvases — carve failed');

  for (const vz of [0.6, 2.0]) {
    await ev(`__lit.setView(0, 0, ${vz})`);
    await ev(`__lit.centerOn(400, 740)`);
    await sleep(1500);
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(`/tmp/adv_${vz}.png`, Buffer.from(s.data, 'base64'));
    const r = await ev(`(() => {
      const c = document.querySelector('.liveprose .proseimg');
      if (!c) return null;
      const b = c.getBoundingClientRect();
      return [b.left, b.top, b.right, b.bottom];
    })()`);
    stats(`zoom ${vz}`, `/tmp/adv_${vz}.png`, [r[0] + 2, r[1] + 2, Math.min(756, r[2] - 2), Math.min(413, r[3] - 2)]);
    console.log('  zoom=', await ev(`__lit.zoom`), 'dpr=', await ev('devicePixelRatio'), 'rect:', JSON.stringify(r));
  }
} finally {
  await d.close();
  await closeVite();
}
console.log('done');
