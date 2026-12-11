// Auto-pagination: declared intents, no geometry luck. A `layout:
// 'document'` page the publisher built ships inside its `¶paged`
// container, whose reflow stacks children across numbered sheets;
// every other page is spatial. Its overflow still draws numbered
// continuation sheets, but contiguous ones (cards keep their spots;
// nothing ever wraps at mount). Deleting an authored container is
// respected. A deleted card is just gone.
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
const pagedOf = () =>
    ev(`__lit.cards.find(c => c.kind === 'container' && c.text.startsWith('¶paged')) ?? null`);
const sheetCount = () => ev(`document.querySelectorAll('.pagesheet').length`);

try {
    await d.boot(BASE);
    // The bundle's pages only exist after the publisher builds them,
    // the dev boot mints them onto this shelf in the background (a
    // second publishBundle here would race that mint).
    await d.waitForBundle();

    // --- page A: a doc column running off the sheet -----------------
    await d.openPage('zz-autopage');
    // The blank page's seed card joins the column; lay prose+code at
    // one x, long enough that the last card ends well past the sheet.
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const big = Array.from({ length: 30 }, (_, i) => 'let v' + i + ' = ' + i).join('\\n');
        __lit.doc.addCard(200, 160, 800, 'prose', '= Overflow\\n\\nThis page ran past the sheet.');
        __lit.doc.addCard(200, 500, 800, 'code', big);
        __lit.doc.addCard(200, 1500, 760, 'code', big);
        __lit.doc.addCard(200, 2500, 800, 'code', big);
        __lit.doc.dirty();
        __lit.syncCards();
    })()`);
    check('pre-mount: no container yet', !(await pagedOf()) /* after waitForPage: mount (and any wrap) is done */);

    // Remount, the wrap happens in mountDoc.
    await d.openPage('dcic');
    await d.openPage('zz-autopage');

    // Undeclared pages are spatial, mount never wraps. The column
    // keeps its spots and contiguous sheets draw under the overflow.
    check('undeclared overflow stays unwrapped', !(await pagedOf()));
    check('continuation sheets drawn', await d.holds(`document.querySelectorAll('.pagesheet').length >= 1`), `${await sheetCount()}`);
    check('sheets abut (spatial stride)',
        await ev(`!!document.querySelector('.pagesheet.cont')`));
    check('page numbers drawn', await ev(`[...document.querySelectorAll('.pagefoot')].some(e => e.textContent.includes('/'))`));
    const ys = await ev(`__lit.cards.map(c => c.y).sort((a, b) => a - b)`);
    check('cards keep their spots (no reflow)',
        JSON.stringify(ys) === JSON.stringify([160, 500, 1500, 2500]), JSON.stringify(ys));

    // A second mount doesn't conjure a wrap either.
    await d.openPage('dcic');
    await d.openPage('zz-autopage');
    check('remount keeps the column unwrapped', !(await pagedOf()) /* after waitForPage: mount (and any wrap) is done */);

    // --- page B: a column with a canvas kind mixed in, no wrap -----
    await d.openPage('zz-canvas');
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const big = Array.from({ length: 30 }, (_, i) => 'let w' + i + ' = ' + i).join('\\n');
        __lit.doc.addCard(200, 160, 800, 'code', big);
        __lit.doc.addCard(200, 1500, 800, 'code', big);
        __lit.doc.addCard(200, 2500, 300, 'sprite', '');
        __lit.doc.dirty();
        __lit.syncCards();
    })()`);
    await d.openPage('dcic');
    await d.openPage('zz-canvas');
    check('canvas-kind column left alone', !(await pagedOf()) /* after waitForPage: mount (and any wrap) is done */);
    check('its overflow still draws sheets', await d.holds(`document.querySelectorAll('.pagesheet').length >= 1`), `${await sheetCount()}`);

    // --- dcic-sets ships already paged -------------------------------
    await d.openPage('dcic-sets');
    check('dcic-sets is paged', await eventually(async () => !!(await pagedOf())));
    check('dcic-sets spans sheets', await d.holds(`document.querySelectorAll('.pagesheet').length >= 1`), `${await sheetCount()}`);

    // --- declared pages ----------------------------------------------
    // Spatial bundle pages (a game, an index): a tape/helper card can
    // make one look like a runaway column, no wrap, ever.
    await d.openPage('pong');
    check('declared-freeform pong stays unwrapped', !(await pagedOf()) /* after waitForPage: mount (and any wrap) is done */);

    await d.openPage('games');
    check('games index stays unwrapped', !(await pagedOf()) /* after waitForPage: mount (and any wrap) is done */);

    // `document`-layout bundle pages ship inside a `¶paged` container,
    // no dependence on the overflow threshold.
    await d.openPage('mel-6');
    check('declared-paged mel-6 wrapped at build', await eventually(async () => !!(await pagedOf())));

    await d.openPage('man-transform');
    check('declared-paged man-transform wrapped at build', await eventually(async () => !!(await pagedOf())));

    await d.openPage('chart-kit');
    check('chart-kit published paged (no double layout)', await eventually(async () => !!(await pagedOf())));

    // --- deleting an authored wrap is respected ----------------------
    // Nothing re-adds a ¶paged container the user deleted, no
    // reconcile, no mount-wrap. An unwrapped declared page simply
    // goes spatial.
    await d.openPage('mel-6');
    await ev(`(() => {
        const ct = __lit.cards.find(c => c.kind === 'container');
        __lit.doc.deleteCard(ct.id);
        __lit.doc.dirty();
        __lit.syncCards();
    })()`);
    for (let i = 0; i < 2; i++) {
        await d.openPage('dcic');
        await d.openPage('mel-6');
    }
    check('deleted authored container stays deleted', !(await pagedOf()));
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
