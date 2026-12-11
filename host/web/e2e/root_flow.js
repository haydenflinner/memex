// root_flow.js — 📐/card-flow's browser half, self-contained: its own vite
// and Chrome, the doc read directly (not a bridge's live view).
//
//   node e2e/root_flow.js
//
// 1. 50 mixed cards dropped onto each other settle with 0 overlapping
//    rects, and the doc (not only the screen) holds the settled rects.
// 2. A card grown by 300 moves every card below it in its column by
//    exactly 300; cards above and beside stay.
// 3. One undo puts back the growth and every card its reflow moved.
// 4. Leave the page and reopen it: the saved rects are the settled ones,
//    with no drift (a page's first heights are not mistaken for growth).
//
// r[verify page.flow.root] · r[verify page.flow.heights] · r[verify page.flow.undo]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};

const d = await Driver.launch();
try {
    await d.boot(BASE);
    const r = await d.eval(
        `(async () => {
        const doc = __lit.doc;
        const wait = (ms) => new Promise((res) => setTimeout(res, ms));
        // read until the doc's rects hold still for 2 s (prose typesets late)
        const settle = async () => {
            let last = '', still = 0;
            for (let i = 0; i < 80 && still < 8; i++) {
                await wait(250);
                const sig = JSON.stringify(doc.cards().map((c) => [c.id, c.y, c.h]));
                still = sig === last ? still + 1 : 0;
                last = sig;
            }
        };
        const overlaps = () => {
            const v = doc.cards().filter((c) => !c.hidden && c.kind !== 'eye' && c.kind !== 'paper');
            let n = 0;
            for (let i = 0; i < v.length; i++)
                for (let j = i + 1; j < v.length; j++) {
                    const a = v[i], b = v[j];
                    if (a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h) n++;
                }
            return n;
        };
        for (const c of doc.cards()) doc.deleteCard(c.id);
        // 50 mixed cards, each dropped at a random spot over the others
        let seed = 11;
        const rand = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
        let frame = '';
        for (let i = 0; i < 50; i++) {
            const y = Math.floor(rand() * 1500);
            if (i === 25) {
                frame = doc.addCard(48, y, 720, 'frame', '');
                doc.setCardRect(frame, 48, y, 720, 400);
                continue;
            }
            const kinds = [
                ['md', '## card ' + i + '\\n\\nshort.'],
                ['md', '## card ' + i + '\\n\\n' + 'a long paragraph that wraps. '.repeat(20 + i)],
                ['code', Array.from({ length: 3 + (i % 17) }, (_, k) => 'let v' + k + ' = ' + k).join('\\n')],
                ['prose', '= heading ' + i + '\\n\\n' + 'prose text '.repeat(30)],
            ];
            const [kind, text] = kinds[i % 4];
            doc.addCard(48, y, 720, kind, text);
        }
        doc.dirty();
        __lit.syncCards();
        await settle();
        const n50 = doc.cards().length, o50 = overlaps();
        // grow the frame by 300
        // an unrelated edit far to the side, so the growth opens its own
        // undo step (two rect writes to one card in a row coalesce, as a drag does)
        doc.addCard(3000, 0, 200, 'md', 'aside');
        doc.dirty();
        __lit.syncCards();
        await settle();
        const f = doc.cards().find((c) => c.id === frame);
        const before = doc.cards().map((c) => ({ id: c.id, x: c.x, y: c.y, w: c.w }));
        const undo0 = doc.undoLen();
        doc.setCardRect(f.id, f.x, f.y, f.w, f.h + 300);
        doc.dirty();
        __lit.syncCards();
        await settle();
        const now = new Map(doc.cards().map((c) => [c.id, c]));
        const below = (c) => c.id !== f.id && c.y >= f.y + f.h - 0.5 && c.x < f.x + f.w && f.x < c.x + c.w;
        let nBelow = 0, wrong = [];
        for (const c of before) {
            const want = below(c) ? c.y + 300 : c.y;
            if (below(c)) nBelow++;
            if (Math.abs(now.get(c.id).y - want) > 0.5) wrong.push(c.id.slice(0, 8) + ' ' + c.y + '->' + now.get(c.id).y + ' want ' + want);
        }
        const oGrow = overlaps();
        // one undo: the growth and its reflow go back together
        doc.undo();
        __lit.syncCards();
        await settle();
        const back = new Map(doc.cards().map((c) => [c.id, c]));
        const restored = before.every((c) => Math.abs(back.get(c.id).y - c.y) < 0.5) && Math.abs(back.get(f.id).h - f.h) < 0.5;
        // what was saved, not only what is live: leave the page, come back,
        // and the rects must be the ones the flow settled on, with no drift
        const name = doc.name();
        const liveRects = JSON.stringify(__lit.doc.cards().map((c) => [c.id, Math.round(c.y), Math.round(c.h)]).sort());
        await __lit.openPage('welcome');
        await wait(1500);
        await __lit.openPage(name);
        await settle();
        const storedRects = JSON.stringify(__lit.doc.cards().map((c) => [c.id, Math.round(c.y), Math.round(c.h)]).sort());
        const persisted = liveRects === storedRects;
        return {
            persisted, n50, o50, nBelow, wrong, oGrow, restored, undoAdded: doc.undoLen() - undo0, status: __lit.status };
    })()`,
        true,
        120000,
    );
    ok('50 mixed drops settle with 0 overlapping rects in the doc', r.n50 === 50 && r.o50 === 0, `${r.n50} cards, ${r.o50} overlaps`);
    ok('a card grown by 300 moves every card below it by exactly 300', r.nBelow > 0 && r.wrong.length === 0, `${r.nBelow} below, wrong: ${r.wrong.slice(0, 3).join('; ')}`);
    ok('no overlaps after the growth', r.oGrow === 0, String(r.oGrow));
    ok('one undo puts back the growth and the cards its reflow moved', r.restored, JSON.stringify(r));
    ok('the saved page matches what the flow settled on, with no drift on reopen', r.persisted);
    const errs = await d.eval('__lit.status');
    console.log(`status: ${errs}`);
} catch (e) {
    ok('root flow e2e ran', false, String(e?.message ?? e));
} finally {
    await d.close?.();
    await closeVite();
}
process.exit(failed ? 1 : 0);
