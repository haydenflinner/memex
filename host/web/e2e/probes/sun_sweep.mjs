// SUNDAY round 2. Resilient seeded-page sweep.
// clash_probe's measure + flags, but: per-page try/catch, report written
// incrementally (a crash can't lose the run), skips pages already
// screenshotted in a previous run. Reuses my dev server (LIT_BASE).
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync, existsSync, readFileSync } from 'node:fs';

const OUT = '/tmp/sun/sweep';
mkdirSync(OUT, { recursive: true });
const REPORT = `${OUT}/report.json`;
const report = existsSync(REPORT) ? JSON.parse(readFileSync(REPORT, 'utf8')) : {};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

const PAGE_W = 1654, PAGE_H = 2339, STRIDE = PAGE_H + 64;
const MEASURE = `(() => {
    const cards = __lit.cards.map((c) => ({ id: c.id, kind: c.kind, x: c.x, y: c.y, w: c.w, h: c.h || 0 }));
    const doms = {};
    for (const el of document.querySelectorAll('.card[data-card-id]'))
        doms[el.dataset.cardId] = { h: el.offsetHeight, scroll: el.scrollHeight };
    const texts = (__lit.doc?.texts() ?? []).map((t) => ({ x: t.x, y: t.y, size: t.size, content: t.content.slice(0, 50) }));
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
    const flat = cards.filter((c) => !isContainer(c));
    for (let i = 0; i < flat.length; i++)
        for (let j = i + 1; j < flat.length; j++) {
            const a = rectOf(flat[i]), b = rectOf(flat[j]);
            const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
            if (ox > 8 && oy > 8)
                flags.push(`overlap: ${flat[i].kind}@${Math.round(a.x)},${Math.round(a.y)} × ${flat[j].kind}@${Math.round(b.x)},${Math.round(b.y)} (${Math.round(ox)}×${Math.round(oy)})`);
        }
    for (const t of texts)
        if (t.x > PAGE_W || t.x < -60) flags.push(`text-offsheet: "${t.content.replace(/\n/g, ' ')}" at x=${Math.round(t.x)}`);
    return flags;
}

try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(1000);
    const names = (await ev(`__lit.pages.map(p => p.name)`)).sort();
    console.log(`${names.length} pages (${Object.keys(report).length} already done)`);
    let prevErrs = 0;
    for (const name of names) {
        if (report[name]) continue;
        const entry = { flags: [], cards: [], errors: [] };
        try {
            await ev(`__lit.openPage(${JSON.stringify(name)})`);
            await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: `open ${name}` });
            if (await ev(`__lit.game.on()`)) await ev(`__lit.game.stop()`);
            let last = '';
            for (let i = 0; i < 20; i++) {
                await sleep(300);
                const sig = await ev(`[...document.querySelectorAll('.card[data-card-id]')].map(e => e.offsetHeight).join(',')`);
                if (sig === last) break;
                last = sig;
            }
            const m = await ev(MEASURE);
            entry.flags = analyze(m);
            entry.cards = m.cards.map((c) => ({ ...c, domH: m.doms[c.id]?.h ?? 0 }));
            await ev(`__lit.setView(48, 24, 0.62)`).catch((e) => entry.errors.push('setView: ' + e.message));
            await sleep(250);
            const s = await d.send('Page.captureScreenshot', { format: 'png' });
            writeFileSync(`${OUT}/${name.replace(/[^\w-]/g, '_')}.png`, Buffer.from(s.data, 'base64'));
        } catch (e) {
            entry.errors.push(e.message.slice(0, 300));
        }
        const errs = d.consoleErrors.slice(prevErrs);
        prevErrs = d.consoleErrors.length;
        if (errs.length) entry.errors.push(...errs.map((e) => 'console: ' + e.slice(0, 300)));
        report[name] = entry;
        writeFileSync(REPORT, JSON.stringify(report, null, 2));
        console.log(`${entry.flags.length || entry.errors.length ? 'FLAG ' : '  ok '} ${name}${entry.flags.length ? `\n      ${entry.flags.join('\n      ')}` : ''}${entry.errors.length ? `\n      ERR ${entry.errors.join('\n      ERR ')}` : ''}`);
    }
    const bad = Object.entries(report).filter(([, p]) => p.flags.length || p.errors.length);
    console.log(`\n${bad.length}/${names.length} flagged — ${REPORT}`);
} catch (e) {
    console.log('FATAL', e.message);
} finally {
    await d.close();
}
