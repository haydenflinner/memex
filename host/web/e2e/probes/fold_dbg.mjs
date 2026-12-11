import { Driver } from '../drive.js';
import { serve } from '../serve.js';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.pages && __lit.pages.length > 10', { timeout: 240000 });
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await sleep(1500);
    console.log(await ev(`(() => ({
        mode: __lit.mode,
        cards: __lit.cards.map(c => c.kind),
        cm: document.querySelectorAll('.cm-content').length,
        ph: document.querySelectorAll('.cm-foldPlaceholder').length,
        views: __lit.cards.map(c => [c.kind, !!__lit.cmView(c.id)]),
        ls: Object.keys(localStorage).filter(k => k.includes('fold')),
    }))()`));
    // try folding directly
    console.log(await ev(`(async () => {
        const card = __lit.cards.find(c => c.kind === 'code');
        const v = card && __lit.cmView(card.id);
        if (!v) return 'no view';
        const { foldKey } = await import('/src/fold.ts');
        foldKey(v, 'M');
        await new Promise(r => setTimeout(r, 300));
        return { lines: v.state.doc.lines, ph: document.querySelectorAll('.cm-foldPlaceholder').length };
    })()`));
} finally {
    for (const err of d.consoleErrors ?? []) console.log('console.error:', err);
    await d.close();
    await close();
}
