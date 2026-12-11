// Page-break emphasis + multi-sheet print:
//  - a dashed `.pagecut` line sits at every sheet seam. On the seam on
//    spatial pages (sheets abut) and centered in the gap on `¶paged`
//    document pages;
//  - `__lit.printSheets()` exports one bitmap per sheet by sliding the
//    compositor window down the plane, then restores it. A tall page
//    prints N pages instead of clipping at sheet 1.
import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const PAGE_H = 2339; // 297mm @ 200dpi
const PAGE_GAP = 64;
try {
    await d.boot(BASE, { bundle: true });

    // --- spatial page (pong): sheets abut, cut line on the seam ------
    await d.openPage('pong', { listed: true });
    await d.waitFor(`document.querySelectorAll('.pagesheet').length > 0`, {
        timeout: 15000,
        label: 'pong has continuation sheets',
    });
    const spatial = await ev(`(() => {
        const cuts = [...document.querySelectorAll('.pagecut')];
        const sheets = document.querySelectorAll('.pagesheet').length;
        const feet = [...document.querySelectorAll('.pagefoot')].map((f) => f.textContent);
        return {
            cuts: cuts.length,
            cutTops: cuts.map((c) => parseFloat(c.style.top)),
            sheets,
            feet,
            paged: !!__lit.cards.find((c) => c.kind === 'container' && c.text.startsWith('¶paged')),
        };
    })()`);
    check('pong: a cut line per seam', spatial.cuts === spatial.sheets && spatial.sheets > 0,
        `${spatial.cuts} cuts / ${spatial.sheets} sheets`);
    check('pong: cut lands on the seam', spatial.cutTops.every((t, i) => t === (i + 1) * PAGE_H),
        JSON.stringify(spatial.cutTops));
    check('pong: sheets are contiguous (spatial)', !spatial.paged);
    check('pong: page numbers still print', spatial.feet.every((f, i) => f === `${i + 1} / ${spatial.feet.length}`),
        JSON.stringify(spatial.feet));

    // --- multi-sheet export ------------------------------------------
    const export0 = await ev(`(async () => {
        const before = __lit.doc.page.canvasRect();
        const srcs = await __lit.printSheets();
        const after = __lit.doc.page.canvasRect();
        return { n: srcs.length, ok: srcs.every((s) => s instanceof HTMLCanvasElement && s.width > 0), before, after };
    })()`);
    check('exports one bitmap per sheet', export0.n === spatial.sheets + 1,
        `${export0.n} srcs for ${spatial.sheets + 1} sheets`);
    check('canvas window restored after export',
        export0.after[1] === 0 && export0.before[1] === 0,
        `before=${export0.before} after=${export0.after}`);

    // --- document page (synthetic): cut line centered in the gap -----
    // A `¶paged` container flips docPaged on, build one taller than a
    // sheet so the continuation sheet + centered cut line both appear.
    await d.openPage('zz-pagecut');
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const ct = __lit.doc.addCard(150, 100, 1200, 'container', '¶paged');
        const big = Array.from({ length: 40 }, (_, i) => 'let v' + i + ' = ' + i).join('\\n');
        __lit.doc.addCard(170, 200, 1100, 'code', big);
        __lit.doc.addCard(170, 1600, 1100, 'code', big);
        __lit.doc.addCard(170, 2600, 1100, 'code', big);
        // wrapPaged's trick: the frame must cover its kids' bounds for
        // cardInside to count them, h=0 collapses to a 110px empty box.
        __lit.doc.setCardRect(ct, 150, 100, 1200, 3400);
        __lit.doc.dirty();
        __lit.syncCards();
    })()`);
    await d.waitFor(`document.querySelectorAll('.pagesheet').length > 0`, {
        timeout: 15000,
        label: 'paged flow has continuation sheets',
    });
    const doc = await ev(`(() => {
        const cuts = [...document.querySelectorAll('.pagecut')];
        const stride = ${PAGE_H} + ${PAGE_GAP};
        return {
            cuts: cuts.length,
            cutTops: cuts.map((c) => parseFloat(c.style.top)),
            stride,
            paged: !!__lit.cards.find((c) => c.kind === 'container' && c.text.startsWith('¶paged')),
        };
    })()`);
    check('page is paged', doc.paged);
    check('cut line centered in the page gap',
        doc.cutTops.every((t, i) => Math.abs(t - ((i + 1) * doc.stride - PAGE_GAP / 2)) < 0.5),
        JSON.stringify(doc.cutTops));
} finally {
    await d.close();
    await close();
}
process.exit(ok ? 0 : 1);
