// diagnostic for flow_ink_try — same setup, dumps state
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));

try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc`, { timeout: 120000, label: 'boot' });
    const ids = await json(`
        await __lit.openPage("flow-ink-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        const doc = __lit.doc;
        for (const s of doc.strokes()) doc.page.deleteStrokes(JSON.stringify([s.id]));
        const card = doc.addCard(200, 300, 500, "prose", "= a caption\\n\\nthe ink below rides me");
        const seg = (x0, y0, x1, y1, n = 12) => Array.from({ length: n }, (_, i) => [x0 + (x1 - x0) * i / (n - 1), y0 + (y1 - y0) * i / (n - 1), 0.5, i]);
        doc.page.addStrokes("canvas", JSON.stringify([
            { r: 0.9, g: 0.1, b: 0.2, a: 1, size: 0.06, brush: "pen", erase: false, points: seg(220, 330, 400, 345) },
            { r: 0.1, g: 0.3, b: 0.9, a: 1, size: 0.06, brush: "pen", erase: false, points: [...seg(260, 900, 420, 920), ...seg(420, 920, 340, 960)] },
            { r: 0, g: 0, b: 0, a: 1, size: 0.06, brush: "pen", erase: false, points: [] },
        ]));
        doc.dirty(); __lit.syncCards();
        await new Promise(r => setTimeout(r, 500));
        return { card, strokes: doc.strokes().length };`);
    console.log('setup:', JSON.stringify(ids));

    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await d.waitFor(`__lit.mobile === true`, { timeout: 5000, label: 'mobile flip' });
    await sleep(4000);
    const dump = await ev(`(async () => {
        const doc = __lit.doc;
        let flowInk = 'n/a';
        try {
            const m = await import('/src/app/state/ui.svelte.ts');
            const fi = m.ui.flowInk;
            flowInk = { on: [...fi.on.keys()], free: fi.free.length, dropped: fi.dropped };
        } catch (e) { flowInk = 'ERR ' + e; }
        let pageStrokes = 'n/a';
        try {
            const pg = await import('/src/app/pagegeom.ts');
            pageStrokes = pg.pageStrokes(doc.page).map(s => ({ n: s.points.length, op: s.op }));
        } catch (e) { pageStrokes = 'ERR ' + e; }
        return {
            mobile: __lit.mobile,
            strokes: doc.strokes().length,
            phoneflow: !!document.querySelector('.cards.phoneflow'),
            cards: [...document.querySelectorAll('.cards .card')].map(c => ({ id: c.dataset.cardId.slice(0,8), hide: c.className.includes('flowhide'), order: getComputedStyle(c).order })),
            cardink: document.querySelectorAll('.cardink').length,
            inkblob: document.querySelectorAll('.inkblob').length,
            inknote: document.querySelectorAll('.inknote').length,
            flowInk, pageStrokes,
        };
    })()`, true);
    console.log(JSON.stringify(dump, null, 1));
} finally {
    await d.close().catch(() => {});
    await closeVite();
}
