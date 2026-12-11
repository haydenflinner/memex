// Error diagnostics UX: a compile error's squiggle shows the diagnostic
// on hover, and a tap on the ghosted ⚠ chip pins it open in the text
// flow (readable, copyable, rides the line through pan/zoom). The mark
// is set by markCompileError from the live checker's <compile>:l:c
// report.
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

try {
    await d.boot(BASE);
    await d.openPage('zz-errtip');

    // A code card with a guaranteed compile error.
    const id = await ev(`(() => {
        const id = __lit.doc.addCard(80, 400, 420, 'code', 'let a = 1\\nlet b = nosuch + 2');
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${id}')`, { timeout: 10000 });

    // The live checker marks the bad line (errline + squiggle mark),
    // poke the card so its debounced refresh recompiles the new source.
    await ev(`__lit.mode = 'edit'`);
    await ev(`__lit.cmView('${id}').focus()`);
    await d.type(' ');
    await d.waitFor(`!!__lit.cmView('${id}').dom.querySelector('.cm-errmark')`, {
        timeout: 15000,
        label: 'err mark',
    });
    check('squiggle lands on the bad line', true);

    // Hover the squiggle → the diagnostic tooltip.
    const [hx, hy] = await ev(`(() => {
        const r = __lit.cmView('${id}').dom.querySelector('.cm-errmark').getBoundingClientRect();
        return [r.left + Math.min(4, r.width / 2), r.top + r.height / 2];
    })()`);
    await d.mouse('mouseMoved', hx, hy);
    await d.waitFor(`!!document.querySelector('.cm-errtip')`, { timeout: 4000, label: 'hover tip' });
    const tipText = await ev(`document.querySelector('.cm-errtip')?.textContent ?? ''`);
    check('hover shows the diagnostic', tipText.includes('nosuch'), tipText.slice(0, 120));

    // Move away → the hover tip hides.
    await d.mouse('mouseMoved', hx + 400, hy + 400);
    check('mouseout hides the hover tip', await eventually(async () => !(await ev(`!!document.querySelector('.cm-errtip')`))));

    // The first real click on the card fires focusin → the edit-entry
    // relayout (pinCard camera + chrome) shifts the text ~a row. Click
    // once to settle that before measuring.
    const markXYpre = () =>
        ev(`(() => {
            const r = __lit.cmView('${id}').dom.querySelector('.cm-errmark').getBoundingClientRect();
            return [r.left + Math.min(4, r.width / 2), r.top + r.height / 2];
        })()`);
    {
        const [sx, sy] = await markXYpre();
        await d.mouse('mouseMoved', sx, sy);
        await d.mouse('mousePressed', sx, sy);
        await d.mouse('mouseReleased', sx, sy);
        // the edit-entry relayout moves the mark, wait until it holds still
        let last = null;
        for (let t0 = Date.now(); Date.now() - t0 < 8000; ) {
            await d.frames(3);
            const now = JSON.stringify((await markXYpre()).map(Math.round));
            if (now === last) break;
            last = now;
        }
    }

    // Tap the ghosted ⚠ chip → the pinned diagnostic draws in-flow under
    // its line (a block widget, not a viewport tooltip). The chip can
    // drift between runs (focus/scroll relayout), so re-query its rect.
    const chipXY = () =>
        ev(`(() => {
            const r = __lit.cmView('${id}').dom.querySelector('.cm-errval').getBoundingClientRect();
            return [r.left + Math.min(4, r.width / 2), r.top + r.height / 2];
        })()`);
    const tap = async () => {
        const [x, y] = await chipXY();
        await d.mouse('mouseMoved', x, y);
        await d.mouse('mousePressed', x, y);
        await d.mouse('mouseReleased', x, y);
    };
    // r[verify app.pin-anchored]
    await tap();
    check('chip tap pins the diagnostic', await eventually(async () => !!(await ev(`!!document.querySelector('.cm-pinblock-err')`))));
    const pinText = await ev(`document.querySelector('.cm-pinblock-err')?.textContent ?? ''`);
    check('pin carries the diagnostic', pinText.includes('nosuch'), pinText.slice(0, 140));
    await d.mouse('mouseMoved', 40, 40);
    // negative check, barrier: the mouseout has been handled (no hover tip left)
    await d.holds(`!document.querySelector('.cm-errtip')`, { timeout: 3000 });
    await d.frames(2);
    check('pin survives mouseout', await ev(`!!document.querySelector('.cm-pinblock-err')`));

    // A second chip tap unpins.
    await tap();
    check('second chip tap unpins', await eventually(async () => !(await ev(`!!document.querySelector('.cm-pinblock-err')`))));
    // The page shows one compile error at a time: mend the first card so
    // the next one is the page's error.
    await ev(`(() => { const v = __lit.cmView('${id}'); v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: 'let a = 1\\nlet b = a + 2' } }); })()`);
    // r[verify app.err.unit-fix] A bare number into a px slot: the tip
    // offers "write 40px", and a press writes the unit.
    const uid = await ev(`(() => {
        const id = __lit.doc.addCard(560, 400, 380, 'code', 'fn r(x: px) -> px { x }\\nlet q = r(40)');
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${uid}')`, { timeout: 10000 });
    await ev(`__lit.cmView('${uid}').focus()`);
    await d.type(' ');
    const unitMark = await eventually(async () => await ev(`!!__lit.cmView('${uid}').dom.querySelector('.cm-errmark')`), { timeout: 15000 });
    if (unitMark) {
        const [ux, uy] = await ev(`(() => { const r = __lit.cmView('${uid}').dom.querySelector('.cm-errmark').getBoundingClientRect(); return [r.left + Math.min(4, r.width / 2), r.top + r.height / 2]; })()`);
        await d.mouse('mouseMoved', ux, uy);
        const fixText = await eventually(async () => await ev(`document.querySelector('.cm-errtip .cm-errtip-fix')?.textContent ?? ''`), { timeout: 4000 });
        check('a px error offers "write 40px"', fixText === 'write 40px', String(fixText));
        if (fixText) {
            const [fx, fy] = await ev(`(() => { const r = document.querySelector('.cm-errtip .cm-errtip-fix').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
            await d.mouse('mousePressed', fx, fy, { button: 'left', clickCount: 1 });
            await d.mouse('mouseReleased', fx, fy, { button: 'left', clickCount: 1 });
            check('…and the press writes it', await eventually(async () => (await ev(`__lit.cmView('${uid}').state.doc.toString()`)).includes('r(40px)')), await ev(`__lit.cmView('${uid}').state.doc.toString()`));
        }
        await d.mouse('mouseMoved', ux + 400, uy + 400);
    } else check('a px error marks the literal', false);
} catch (e) {
    console.log('  FAIL', e.message);
    console.log('  status:', await ev(`__lit.status`));
    console.log('  report:', JSON.stringify(await ev(`__lit.report?.summary ?? __lit.report?.compileError ?? null`)));
    console.log('  cardtext:', JSON.stringify(await ev(`__lit.doc.cards().map(c => [c.kind, c.text])`)));
    console.log('  errline:', await ev(`!!document.querySelector('.cm-errline')`));
    console.log('  checks btn:', await ev(`!!document.querySelector('button[aria-label="run checks"]')`));
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
