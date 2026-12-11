// paint_probe, does the welcome view ever frame content, and when?
// Polls itemsInView + camera + bounds for 40s after join to tell a
// slow-refit flake from a never-fits regression.
import { Driver } from '../drive.js';

const TARGET = process.env.LIT_TARGET ?? 'https://nina.family/';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch({ headless: true, args: ['--window-size=1600x1200'] });
const ev = (expr) => d.eval(`(() => { ${expr} })()`);
const lit = (expr) => ev(`const l = window.__lit; if (!l) return null; ${expr}`);

await d.navigate(TARGET);
const t0 = Date.now();
for (;;) {
    const j = await lit(`return { conn: l.library?.().connected ?? false, doc: !!l.doc }`).catch(() => null);
    if (j?.conn && j?.doc) break;
    if (Date.now() - t0 > 120000) { console.log('join timeout'); process.exit(1); }
    await sleep(500);
}
console.log(`joined at ${((Date.now() - t0) / 1000).toFixed(1)}s`);

const probe = () =>
    lit(`
        const el = document.querySelector('.cards');
        if (!el || !l.doc) return { noEl: true };
        const m = getComputedStyle(el).transform;
        const p = m === 'none' ? [1,0,0,1,0,0] : m.match(/matrix\\(([^)]+)\\)/)[1].split(',').map(Number);
        const inv = (px, py) => {
            const det = p[0]*p[3] - p[1]*p[2];
            return det === 0 ? {x:0,y:0} : {
                x: ( p[3]*(px - p[4] - 0) - p[2]*(py - p[5])) / det,
                y: (-p[1]*(px - p[4] - 0) + p[0]*(py - p[5])) / det,
            };
        };
        const tl = inv(0, 0), br = inv(innerWidth, innerHeight);
        const items = [
            ...l.cards.map(c => ({ x0: c.x, y0: c.y, x1: c.x + (c.w || 300), y1: c.y + (c.h || 120) })),
            ...(l.doc?.texts?.() ?? []).map(t => ({ x0: t.x, y0: t.y - (t.size || 20), x1: t.x + (t.content||'').length * (t.size||20) * .6, y1: t.y })),
        ];
        const vis = items.filter(i => i.x1 >= tl.x && i.x0 <= br.x && i.y1 >= tl.y && i.y0 <= br.y);
        return {
            vis: vis.length, total: items.length,
            view: l.doc?.page?.view?.() ?? null,
            viewRect: { x0: tl.x|0, y0: tl.y|0, x1: br.x|0, y1: br.y|0 },
            bounds: items.length ? {
                x0: Math.min(...items.map(i=>i.x0))|0, y0: Math.min(...items.map(i=>i.y0))|0,
                x1: Math.max(...items.map(i=>i.x1))|0, y1: Math.max(...items.map(i=>i.y1))|0,
            } : null,
        };
    `);

for (let i = 0; i < 80; i++) {
    const r = await probe();
    if (r && !r.noEl)
        console.log(`${((Date.now() - t0) / 1000).toFixed(1)}s  vis=${r.vis}/${r.total}  view=${JSON.stringify(r.view)}  rect=${JSON.stringify(r.viewRect)}  bounds=${JSON.stringify(r.bounds)}`);
    if (r?.vis > 0 && i > 4) break;
    await sleep(500);
}
await d.close();
