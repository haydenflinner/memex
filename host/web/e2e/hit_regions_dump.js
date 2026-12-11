// one-off: dump canvas rect, drawn-dot clusters and all .vizpoke rects on a geoboard page
import { readFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
try {
    const ev = (e) => d.eval(e, true);
    await d.boot(BASE);
    const GEO = readFileSync(new URL('../../../bots/society/georgie/geoboard.lina', import.meta.url), 'utf8');
    await d.openPage('hit-dump');
    await ev(`(() => { __lit.doc.addCard(40, 40, 760, 'code', ${JSON.stringify(GEO)}); __lit.doc.dirty(); __lit.syncCards(); return true; })()`);
    await d.waitForIdle({ timeout: 60000 }).catch(() => {});
    await d.waitFor(`document.querySelector('.vizpoke[title="p0"]')`, { timeout: 120000, label: 'pins' });
    await ev(`(() => { const el = document.querySelector('.vizbody'); const r = el.getBoundingClientRect(); const cr = document.querySelector('canvas').getBoundingClientRect(); const p = __lit.s2p(r.x + r.width/2 - cr.x, r.y + r.height/2 - cr.y); __lit.centerOn(p[0], p[1]); })()`, true);
    await d.frames(2);
    const dump = await ev(`(() => {
        const cnv = document.querySelector('.vizbody canvas');
        const cr = cnv.getBoundingClientRect();
        const k = cr.width / cnv.width; // css per backing px
        // drawn dark clusters in backing px
        const g = cnv.getContext('2d');
        const { width: W, height: H } = cnv;
        const img = g.getImageData(0, 0, W, H).data;
        const dark = new Uint8Array(W * H);
        for (let i = 0; i < W * H; i++) {
            const o = i * 4;
            if (img[o] < 90 && img[o + 1] < 90 && img[o + 2] < 90 && img[o + 3] > 200) dark[i] = 1;
        }
        const seen = new Uint8Array(W * H);
        const clusters = [];
        for (let i = 0; i < W * H; i++) {
            if (!dark[i] || seen[i]) continue;
            const q = [i]; seen[i] = 1;
            let n = 0, sx = 0, sy = 0, x0 = W, y0 = H, x1 = 0, y1 = 0;
            while (q.length) {
                const p = q.pop();
                const x = p % W, y = (p - x) / W;
                n++; sx += x; sy += y;
                if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y;
                for (const [dx, dy] of [[1,0],[-1,0],[0,1],[0,-1],[1,1],[1,-1],[-1,1],[-1,-1]]) {
                    const nx = x + dx, ny = y + dy;
                    if (nx < 0 || ny < 0 || nx >= W || ny >= H) continue;
                    const j = ny * W + nx;
                    if (dark[j] && !seen[j]) { seen[j] = 1; q.push(j); }
                }
            }
            clusters.push([sx / n, sy / n, n, x1 - x0 + 1, y1 - y0 + 1]);
        }
        const dots = clusters.filter(([, , n]) => n >= 40 && n <= 900);
        // pokes in backing coords (css rect - canvas css origin) / k
        const pokes = [...document.querySelectorAll('.vizbody .vizpoke')].map((p) => {
            const r = p.getBoundingClientRect();
            return [p.title,
                +((r.x - cr.x) / k).toFixed(1), +((r.y - cr.y) / k).toFixed(1),
                +(r.width / k).toFixed(1), +(r.height / k).toFixed(1)];
        }).filter(([t]) => /^p\\d+$/.test(t));
        return JSON.stringify({ canvasCss: [cr.x, cr.y, cr.width, cr.height], backing: [cnv.width, cnv.height], k,
            ndots: dots.length, dots: dots.slice(0, 30),
            npokes: pokes.length, p0: pokes.slice(0, 6), plast: pokes.slice(-6) });
    })()`, true);
    console.log(dump);
} finally {
    await d.close();
    closeVite();
}
