// Seeded-page clash inventory: opens every bookshelf page in draw
// (default) mode and measures the card overlay against the paper,
// pairwise card overlaps, content taller than its frame, rects
// reaching off the sheet's right edge, and anything crossing or
// sitting inside the page-sheet gaps. Writes a PNG per page to
// /tmp/clash/ and a JSON report to /tmp/clash/report.json.
//
//   node e2e/clash_probe.js [name-filter …]
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';

const filters = process.argv.slice(2);
const OUT = '/tmp/clash';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

// Plane-space constants. Mirror App.svelte's PAGE_W/PAGE_H/PAGE_GAP.
const PAGE_W = 1654, PAGE_H = 2339, STRIDE = PAGE_H + 64;

const MEASURE = `(() => {
    const cards = __lit.cards.map((c) => ({ id: c.id, kind: c.kind, x: c.x, y: c.y, w: c.w, h: c.h || 0 }));
    const doms = {};
    for (const el of document.querySelectorAll('.card[data-card-id]'))
        doms[el.dataset.cardId] = { h: el.offsetHeight, scroll: el.scrollHeight };
    const texts = (__lit.doc?.texts() ?? []).map((t) => ({
        x: t.x, y: t.y, size: t.size, content: t.content.slice(0, 50),
        // for collision boxes: the true geometry, not the truncated label
        lines: t.content.split('\\n').length,
        widest: Math.max(...t.content.split('\\n').map((l) => l.length), 1),
    }));
    // a ¶paged container makes this a document page, its sheets sit
    // PAGE_GAP apart; spatial sheets abut, so there's no gap to check
    const paged = __lit.cards.some((k) => k.kind === 'container' && k.text.startsWith('¶paged'));
    return { cards, doms, texts, paged };
})()`;

function analyze({ cards, doms, texts, paged }) {
    const flags = [];
    const rectOf = (c) => ({ x: c.x, y: c.y, w: c.w, h: doms[c.id]?.h || c.h || 60 });
    const isContainer = (c) => c.kind === 'container';
    for (const c of cards) {
        const r = rectOf(c);
        const label = `${c.kind}@${Math.round(c.x)},${Math.round(c.y)}`;
        if (r.x + r.w > PAGE_W + 8) flags.push(`off-sheet: ${label} reaches x=${Math.round(r.x + r.w)} (paper ends ${PAGE_W})`);
        if (r.x < -8) flags.push(`off-sheet: ${label} starts x=${Math.round(r.x)}`);
        // Sheet gaps exist only on document pages, and the ¶paged
        // container itself legitimately spans the whole stack.
        if (paged && !isContainer(c))
            for (let k = 0; ; k++) {
                const gs = k * STRIDE + PAGE_H, ge = (k + 1) * STRIDE;
                if (r.y >= ge) continue;
                if (r.y + r.h <= gs) break;
                if (r.y >= gs && r.y + r.h <= ge) flags.push(`in-gap: ${label} sits inside sheet-${k + 1}→${k + 2} gap`);
                else flags.push(`gap-cut: ${label} crosses sheet ${k + 1}'s cut (y ${Math.round(r.y)}..${Math.round(r.y + r.h)})`);
                break;
            }
        const scroll = doms[c.id]?.scroll ?? 0;
        if (scroll > r.h + 6) flags.push(`overflow: ${label} content ${scroll}px > frame ${Math.round(r.h)}px`);
    }
    // Pairwise overlap, containers own their kids, skip them; a card
    // fully inside a same-column container child is also normal stack.
    const flat = cards.filter((c) => !isContainer(c));
    for (let i = 0; i < flat.length; i++)
        for (let j = i + 1; j < flat.length; j++) {
            const a = rectOf(flat[i]), b = rectOf(flat[j]);
            const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
            if (ox > 8 && oy > 8)
                flags.push(
                    `overlap: ${flat[i].kind}@${Math.round(a.x)},${Math.round(a.y)} × ${flat[j].kind}@${Math.round(b.x)},${Math.round(b.y)} (${Math.round(ox)}×${Math.round(oy)})`,
                );
        }
    for (const t of texts) {
        if (t.x > PAGE_W || t.x < -60)
            flags.push(`text-offsheet: "${t.content.replace(/\n/g, ' ')}" at x=${Math.round(t.x)}`);
    }
    // Canvas-text collisions, text boxes are estimated (x, top y,
    // size): width ≈ longest line × size × 0.55, height ≈ lines × size
    // × 1.2. Flag vs. other texts and vs. content cards, not
    // containers/plates, which legitimately sit under labels.
    const textRect = (t) => {
        const lines = t.lines ?? t.content.split('\n').length;
        const widest = t.widest ?? Math.max(...t.content.split('\n').map((l) => l.length), 1);
        return {
            x: t.x,
            y: t.y,
            w: widest * t.size * 0.55,
            h: lines * t.size * 1.2,
            label: `"${t.content.slice(0, 36).replace(/\n/g, ' ')}"`,
        };
    };
    const trects = texts.map(textRect);
    for (let i = 0; i < trects.length; i++)
        for (let j = i + 1; j < trects.length; j++) {
            const a = trects[i], b = trects[j];
            const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
            // width is an estimate, same-line texts (a `[[link]]` beside
            // a title) kiss by a few px legitimately; flag real overlaps:
            // >12px and >30% of the smaller box, plus half the height.
            if (
                ox > 12 &&
                ox > 0.3 * Math.min(a.w, b.w) &&
                oy > 0.5 * Math.min(a.h, b.h)
            )
                flags.push(
                    `text-clash: ${a.label} × ${b.label} @${Math.round(a.x)},${Math.round(a.y)} (${Math.round(ox)}×${Math.round(oy)})`,
                );
        }
    const CONTENT_KINDS = new Set(['prose', 'code', 'data', 'chart', 'repl']);
    for (const t of trects)
        for (const c of flat) {
            if (!CONTENT_KINDS.has(c.kind)) continue;
            const r = rectOf(c);
            const ox = Math.min(t.x + t.w, r.x + r.w) - Math.max(t.x, r.x);
            const oy = Math.min(t.y + t.h, r.y + r.h) - Math.max(t.y, r.y);
            if (ox > 8 && oy > 8)
                flags.push(
                    `text-clash: ${t.label} × ${c.kind}@${Math.round(r.x)},${Math.round(r.y)} (${Math.round(ox)}×${Math.round(oy)})`,
                );
        }
    return flags;
}

try {
    await d.navigate(base);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1000);
    const names = (await ev(`__lit.pages.map(p => p.name)`))
        .filter((n) => !filters.length || filters.some((f) => n.includes(f)))
        .sort();
    console.log(`${names.length} pages`);
    const report = {};
    for (const name of names) {
        await ev(`__lit.openPage(${JSON.stringify(name)})`);
        await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: `open ${name}` });
        if (await ev(`__lit.game.on()`)) await ev(`__lit.game.stop()`);
        // settle: prose bake + container reflow are async; poll the
        // overlay till card count matches and heights stop moving
        let last = '';
        for (let i = 0; i < 20; i++) {
            await sleep(300);
            const sig = await ev(
                `[...document.querySelectorAll('.card[data-card-id]')].map(e => e.offsetHeight).join(',')`,
            );
            if (sig === last) break;
            last = sig;
        }
        const m = await ev(MEASURE);
        const flags = analyze(m);
        report[name] = {
            flags,
            cards: m.cards.map((c) => ({ ...c, domH: m.doms[c.id]?.h ?? 0 })),
        };
        // frame the first sheet for the screenshot
        await ev(`__lit.setView(48, 24, 0.62)`);
        await sleep(250);
        const shot = await d.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(`${OUT}/${name.replace(/[^\w-]/g, '_')}.png`, Buffer.from(shot.data, 'base64'));
        console.log(`${flags.length ? 'CLASH' : '  ok '} ${name}${flags.length ? `\n      ${flags.join('\n      ')}` : ''}`);
    }
    writeFileSync(`${OUT}/report.json`, JSON.stringify(report, null, 2));
    const bad = Object.entries(report).filter(([, p]) => p.flags.length);
    console.log(`\n${bad.length}/${names.length} pages flagged — ${OUT}/report.json`);
} finally {
    await d.close();
    await close();
}
