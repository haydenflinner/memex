// folded-row click: in draw mode a single click anywhere on a folded
// section's row expands it, not just the `…` placeholder or ▸ gutter
// mark. The slot left of the text column (fold gutter / breakpoints)
// keeps its own meaning.
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
try {
    await d.boot(BASE, { bundle: true });
    await d.openPage('pong', { listed: true });
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 8000, label: 'draw mode' });
    // the browser profile remembers fold state, seed a known fold so
    // the probe doesn't depend on what a previous run left behind
    await ev(`(async () => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        const { foldKey } = await __lit.mod('fold');
        foldKey(__lit.cmView(card.id), 'M');
    })()`);
    await d.waitFor(`document.querySelectorAll('.cm-foldPlaceholder').length > 0`, {
        timeout: 15000,
        label: 'a folded section exists',
    });
    const before = await ev(`document.querySelectorAll('.cm-foldPlaceholder').length`);
    check('folded marks present', before > 0, `${before}`);

    // click the folded row PAST its `…` mark, right side of the same
    // line, still inside the text column
    const spot = await ev(`(() => {
        const ph = document.querySelector('.cm-foldPlaceholder');
        const r = ph.getBoundingClientRect();
        const card = ph.closest('.card').getBoundingClientRect();
        return { x: Math.min(r.right + 60, card.right - 12), y: r.top + r.height / 2 };
    })()`);
    await d.click(spot.x, spot.y);
    const after = await settled(async () => await ev(`document.querySelectorAll('.cm-foldPlaceholder').length`), (after) => after === before - 1);
    check('row click expanded the fold', after === before - 1, `${before} → ${after}`);

    // -- move tool in edit mode: a click on a `fn` opener collapses it ----
    // (the row is the affordance, no aiming at the gutter chevron)
    await ev(`(async () => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        const { foldKey } = await __lit.mod('fold');
        foldKey(__lit.cmView(card.id), 'R');   // unfold everything
    })()`);
    await d.waitFor(`document.querySelectorAll('.cm-foldPlaceholder').length === 0`, {
        timeout: 8000,
        label: 'all folds open',
    });
    // the row click above can leave an editor focused, tab/w must reach
    // the page layer, not type into a card
    await ev(`document.activeElement?.blur?.()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { timeout: 3000, label: 'editor blurred' });
    await d.key('Tab');   // draw → edit
    await d.key('w');     // cursor → move tool
    await d.waitFor(`__lit.mode === 'edit' && __lit.tool === 'move'`, { timeout: 5000, label: 'edit mode + move tool' });
    const fspot = await ev(`(async () => {
        const { foldAt } = await __lit.mod('fold');
        const card = __lit.cards.find((c) => c.kind === 'code');
        const v = __lit.cmView(card.id);
        const r = v.dom.getBoundingClientRect();
        // first foldable row actually on screen (coordsAtPos is null
        // for lines scrolled out of view)
        for (let n = 1; n <= v.state.doc.lines; n++) {
            const l = v.state.doc.line(n);
            if (!foldAt(v.state, l.from, l.to)) continue;
            const co = v.coordsAtPos(l.from);
            if (co && co.top > r.top && co.bottom < r.bottom)
                return { x: r.right - 40, y: (co.top + co.bottom) / 2 };
        }
        return null;
    })()`);
    if (!fspot) {
        check('a visible foldable row exists', false, 'none on screen');
    } else {
        await d.click(fspot.x, fspot.y);
        const folded = await settled(async () => await ev(`document.querySelectorAll('.cm-foldPlaceholder').length`), (folded) => folded === 1);
        check('move-tool row click collapsed the fn', folded === 1, `placeholders: ${folded}`);
    }
} finally {
    for (const err of d.consoleErrors ?? []) console.log('  console.error:', err);
    await d.close();
    await close();
}
process.exit(ok ? 0 : 1);
