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
    await ev(`(async () => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        const { foldKey } = await import('/src/fold.ts');
        foldKey(__lit.cmView(card.id), 'M');
    })()`);
    await d.waitFor(`document.querySelectorAll('.cm-foldPlaceholder').length > 0`, { timeout: 15000 });
    console.log(await ev(`(() => {
        const ph = document.querySelector('.cm-foldPlaceholder');
        const r = ph.getBoundingClientRect();
        const card = ph.closest('.card').getBoundingClientRect();
        const x = Math.min(r.right + 60, card.right - 12), y = r.top + r.height / 2;
        const card2 = __lit.cards.find((c) => c.kind === 'code');
        const v = __lit.cmView(card2.id);
        const dr = v.dom.getBoundingClientRect();
        const cd = v.contentDOM.getBoundingClientRect();
        const pos = v.posAtCoords({ x, y }, false);
        const co = pos == null ? null : v.coordsAtPos(pos);
        const line = pos == null ? null : v.state.doc.lineAt(pos);
        return { x, y, phr: {l:r.left,r:r.right,t:r.top,b:r.bottom}, vdom: {l:dr.left,r:dr.right,t:dr.top,b:dr.bottom},
            cdom: {l:cd.left,r:cd.right}, pos, co, line: line && line.number, ltext: line && line.text.slice(0,40),
            insideV: x>=dr.left && x<=dr.right && y>=dr.top && y<=dr.bottom,
            leftOfContent: x < cd.left };
    })()`));
} finally {
    await d.close();
    await close();
}
