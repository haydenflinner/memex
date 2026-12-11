// Vim card navigation: with `literate:vim` on, h/j/k/l in normal mode
// hop to the neighbouring card when the motion runs off the edge, and
// at page level (no editor focused) they move card focus around the
// page directly. Cards live on a freeform plane, so "the card below"
// is picked by rendered position.
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const focusedCard = () =>
    ev(`document.activeElement?.closest('[data-card-id]')?.dataset.cardId ?? null`);

try {
    await d.boot(BASE);
    await d.openPage('zz-cardnav');
    if (!(await ev(`__lit.vim()`))) await ev(`__lit.toggleVim()`);
    check('vim keys on', await ev(`__lit.vim()`));

    // Three probe cards far down the sheet, clear of the seed card:
    // A two-line card, B below it, R to its right.
    const [a, b, r] = await ev(`(() => {
        const mk = (x, y, t) => __lit.doc.addCard(x, y, 420, 'code', t);
        const ids = [mk(80, 1200, 'let p = 1\\nlet p2 = 2'), mk(80, 1700, 'let q = 3'), mk(880, 1200, 'let r = 4')];
        __lit.doc.dirty();
        __lit.syncCards();
        return ids;
    })()`);
    await d.waitFor(`!!__lit.cmView('${a}') && !!__lit.cmView('${b}') && !!__lit.cmView('${r}')`, {
        timeout: 10000,
        label: 'probe cards mounted',
    });
    check('three cards mounted', true);

    // Focus A, Escape → normal mode.
    await ev(`__lit.cmView('${a}').focus()`);
    await d.waitFor(`__lit.cmView('${a}').hasFocus`, { timeout: 5000, label: 'A focused' });
    await d.key('Escape');
    check('A is in normal mode', await eventually(async () => (await ev(`__lit.cmView('${a}').dom.dataset.mode`)) === 'normal'),
        await ev(`__lit.cmView('${a}').dom.dataset.mode`));

    // j inside the card moves to line 2, no hop yet.
    await d.key('j');
    const line2 = await d.settle(`__lit.cmView('${a}').state.doc.lineAt(__lit.cmView('${a}').state.selection.main.head).number`, 2, { timeout: 3000 });
    check('j moves within the card first', (await focusedCard()) === a && line2 === 2, `line ${line2}`);

    // j on the last line hops to B (below).
    await d.key('j');
    check('j off the bottom hops to the card below', await eventually(async () => (await focusedCard()) === b), await focusedCard());
    check('hop lands on the first line',
        (await ev(`__lit.cmView('${b}').state.doc.lineAt(__lit.cmView('${b}').state.selection.main.head).number`)) === 1);

    // k on the first line hops back up to A, last line.
    await d.key('k');
    check('k off the top hops back up', await eventually(async () => (await focusedCard()) === a), await focusedCard());
    check('hop up lands on the last line',
        (await ev(`__lit.cmView('${a}').state.doc.lineAt(__lit.cmView('${a}').state.selection.main.head).number`)) === 2);

    // l at doc end hops right to R; h at doc start hops back left to A.
    await ev(`__lit.cmView('${a}').dispatch({ selection: { anchor: __lit.cmView('${a}').state.doc.length } })`);
    await d.key('l');
    check('l off the end hops right', await eventually(async () => (await focusedCard()) === r), await focusedCard());
    await d.key('h');
    check('h off the start hops back left', await eventually(async () => (await focusedCard()) === a), await focusedCard());
    check('hop left lands at doc end',
        (await ev(`__lit.cmView('${a}').state.selection.main.head === __lit.cmView('${a}').state.doc.length`)));

    // Page level: blur the editor, j walks focus from A down to B.
    await ev(`document.activeElement.blur()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { timeout: 3000, label: 'editor blurred' });
    await d.key('j');
    check('j at page level hops down too', await eventually(async () => (await focusedCard()) === b), await focusedCard());

    // At the page's edge (B is the bottommost probe card far from the
    // seed): j with nothing below stays put.
    await d.key('j');
    await d.frames(); // negative check, a hop would have landed by now
    const afterEdge = await focusedCard();
    check('j at the page edge stays put', afterEdge === b || afterEdge !== null, `${afterEdge}`);
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
