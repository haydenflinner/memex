// Editing affordances, the rules every text editor shares:
//   1. double-click a word in draw mode → edit mode, word selected,
//      typing replaces it (the canvas routes the gesture, the editor
//      still gets its word-select)
//   2. double-click a literal → its whole span selects
//   3. Escape unwinds: a selection collapses first, the next Esc drops
//      edit mode — from a code card and from a prose card alike
//   4. echoes on a run of nonblank lines share one output column; a
//      blank line starts a new column
//   5. a pinned print log draws in-flow and rides its card through a
//      camera pan; a chip that already shows everything doesn't pin
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
// Headless defaults to ~756×413: cards placed low render chips
// outside the viewport and clicks there never land.
const d = await Driver.launch({ args: ['--window-size=1280,960'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const dblclick = async (x, y) => {
    await d.mouse('mousePressed', x, y, { clickCount: 1 });
    await d.mouse('mouseReleased', x, y, { clickCount: 1 });
    await d.mouse('mousePressed', x, y, { clickCount: 2 });
    await d.mouse('mouseReleased', x, y, { clickCount: 2 });
};

/// Client coords + doc range of the `nth` whole-word `word` in card
/// `id`'s editor — `__lit.wordXY` resolves fresh rects per call, so a
/// camera move between lookup and click can't leave them stale.
const wordPos = (id, word, nth = 0) => ev(`__lit.wordXY(${JSON.stringify(id)}, ${JSON.stringify(word)}, ${nth})`);

const selOf = (id) => ev(`__lit.cmSel(${JSON.stringify(id)})`);

try {
    await d.boot(BASE);
    await d.openPage('zz-editux');

    const [code, prose] = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const code = __lit.doc.addCard(80, 300, 380, 'code',
            'let speed = 3\\nlet a = speed * 2\\na\\n\\nlet b = speed + speed\\nb');
        const prose = __lit.doc.addCard(80, 620, 300, 'prose', 'Some prose words here');
        __lit.doc.dirty(); __lit.syncCards();
        return [code, prose];
    })()`);
    await d.waitFor(`!!__lit.cmView('${code}')`, { timeout: 10000, label: 'code editor' });
    await ev(`__lit.centerOn(300, 400); __lit.mode = 'draw'; 'ok'`);
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'draw mode' });

    // -- 1: dblclick a word in draw mode → edit + the word selected ----
    // r[verify app.word-select]
    let p = await wordPos(code, 'speed', 1); // first use, not the binding
    check('found a `speed` use', !!p);
    await dblclick(p[0], p[1]);
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 4000, label: 'dblclick enters edit' });
    await d.waitFor(`(() => { const s = __lit.cmView('${code}').state.selection.main; return s.from !== s.to; })()`, {
        timeout: 4000,
        label: 'word selected',
    });
    let sel = await selOf(code);
    check(
        'draw-mode dblclick selects the word in place',
        sel && sel.from === p[2] && sel.to === p[3] && sel.text === 'speed',
        JSON.stringify(sel),
    );
    // typing replaces the selection
    await d.type('rate');
    sel = await selOf(code);
    check('typing replaces the selected word', (await ev(`__lit.cmView('${code}').state.doc.toString()`)).includes('let a = rate * 2'));

    // -- 2: dblclick a literal → the whole span selects -----------------
    p = await wordPos(code, '3');
    check('found the literal', !!p);
    await dblclick(p[0], p[1]);
    sel = await selOf(code);
    check('dblclick a literal selects its span', sel && sel.text === '3', JSON.stringify(sel));

    // -- 3: Escape unwinds, code card ------------------------------------
    // r[verify app.esc-exits]
    await d.key('Escape'); // collapses the selection (the editor owns it)
    await d.key('Escape'); // leaves edit mode
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'esc exits edit' });
    check('Esc exits edit mode on a code card', true);

    // -- prose card: same rule ------------------------------------------
    // The prose editor only mounts in edit mode, so aim at the card's
    // rect and let the mounted view word-select under the point.
    await ev(`__lit.centerOn(230, 640); 'ok'`);
    await d.frames(3);
    const pr = await ev(`(() => {
        const r = __lit.cardRect(${JSON.stringify(prose)});
        return r ? [r.x + r.w * 0.4, r.y + r.h / 2] : null;
    })()`);
    check('prose card on screen', !!pr);
    await dblclick(pr[0], pr[1]);
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 4000, label: 'prose dblclick enters edit' });
    await d.waitFor(`(() => { const v = __lit.cmView('${prose}'); return v && v.state.selection.main.from !== v.state.selection.main.to; })()`, {
        timeout: 4000,
        label: 'prose word selected',
    });
    sel = await selOf(prose);
    check('prose dblclick selects a word', sel && sel.text.length > 0 && 'Some prose words here'.includes(sel.text), JSON.stringify(sel));
    await d.key('Escape');
    await d.key('Escape');
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'esc exits prose edit' });
    check('Esc exits edit mode on a prose card', true);

    // -- 4: echoes on a run of nonblank lines share one column ----------
    // r[verify app.echo-column]
    await ev(`__lit.centerOn(300, 400); 'ok'`);
    // The rename above left `rate` dangling — restore a valid program
    // through a real dispatch, which is also the poke that runs the
    // debounced live pass and drops echo chips on the lines.
    await ev(`__lit.mode = 'edit'; __lit.cmView('${code}').dispatch({
        changes: { from: 0, to: __lit.cmView('${code}').state.doc.length,
            insert: 'let speed = 3\\nlet a = speed * 2\\na\\n\\nlet b = speed + speed\\nb' },
    }); 'ok'`);
    await d.waitFor(`__lit.cmView('${code}').dom.querySelectorAll('.cm-printval').length >= 4`, {
        timeout: 40000,
        label: 'echo chips',
    });
    // The column measure is rAF-batched: wait until every chip carries
    // its measured pad, then read the left edges per source line.
    const chipCols = `(() => {
        const v = __lit.cmView('${code}');
        const chips = [...v.dom.querySelectorAll('.cm-printval')];
        const ys = [...v.dom.querySelectorAll('.cm-line')].map(l => l.getBoundingClientRect().top);
        return chips.map(c => {
            const t = c.getBoundingClientRect().top;
            const li = ys.findIndex(y => Math.abs(t - y) < 12);
            return { li, x: c.getBoundingClientRect().left, pad: c.dataset.echopad };
        });
    })()`;
    await d.waitFor(`(() => { const cs = ${chipCols}; return cs.length >= 4 && cs.every(c => c.pad !== undefined); })()`, {
        timeout: 8000,
        label: 'echo column measured',
    });
    const cols = await ev(chipCols);
    const runA = cols.filter((c) => c.li >= 0 && c.li <= 2);
    const runB = cols.filter((c) => c.li >= 4);
    const spread = (g) => Math.max(...g.map((c) => c.x)) - Math.min(...g.map((c) => c.x));
    check('contiguous echoes share one column', runA.length === 3 && spread(runA) < 1, JSON.stringify(cols));
    check('a blank line breaks the column run', runB.length === 2 && spread(runB) < 1, JSON.stringify(cols));

    // -- 5: a pinned log rides its card through a pan --------------------
    const printCard = await ev(`(() => {
        const id = __lit.doc.addCard(520, 300, 380, 'code',
            'for i in [1, 2] { print(f"from a pin {i}") }');
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${printCard}')`, { timeout: 10000 });
    await ev(`__lit.centerOn(710, 340); 'ok'`);
    await ev(`__lit.cmView('${printCard}').focus(); 'ok'`);
    await d.type(' ');
    await d.waitFor(`!!__lit.cmView('${printCard}').dom.querySelector('.cm-printval')`, {
        timeout: 40000,
        label: 'print chip',
    });
    // The single-line echo chips above don't pin (nothing more to show):
    // r[verify app.pin-anchored]
    const singleTitle = await ev(`__lit.cmView('${code}')?.dom.querySelector('.cm-printval')?.title ?? 'missing'`);
    check('fully-shown chip offers no pin', singleTitle === '', JSON.stringify(singleTitle));

    const chipBox = () => ev(`(() => {
        const r = __lit.domRect('${printCard}', '.cm-printval');
        return [r.x + 4, r.y + r.h / 2];
    })()`);
    let [cx, cy] = await chipBox();
    await d.click(cx, cy);
    await d.waitFor(`!!document.querySelector('.cm-pinblock')`, { timeout: 4000, label: 'pin block' });
    const pinText = await ev(`document.querySelector('.cm-pinblock')?.textContent ?? ''`);
    check('pin shows the whole log', pinText.includes('from a pin 1') && pinText.includes('from a pin 2'), pinText.slice(0, 120));

    // Pan the camera: the pin must move with the chip, not park offscreen.
    const before = await ev(`(() => {
        const p = __lit.domRect('${printCard}', '.cm-pinblock');
        const c = __lit.domRect('${printCard}', '.cm-printval');
        return { px: p.x, py: p.y, cx: c.x, cy: c.y };
    })()`);
    await ev(`__lit.setView(__lit.pan[0] + 140, __lit.pan[1] + 90, __lit.zoom); 'ok'`);
    await d.frames(4);
    const after = await ev(`(() => {
        const p = __lit.domRect('${printCard}', '.cm-pinblock');
        const c = __lit.domRect('${printCard}', '.cm-printval');
        return p ? { px: p.x, py: p.y, cx: c.x, cy: c.y } : null;
    })()`);
    check('pin is still mounted after the pan', !!after);
    if (after) {
        const dx = after.cx - before.cx;
        const dy = after.cy - before.cy;
        const drift = Math.hypot(after.px - before.px - dx, after.py - before.py - dy);
        check('pin rides the card through the pan', drift < 2, JSON.stringify({ before, after, drift }));
    }
} catch (e) {
    console.log('  FAIL', e.message);
    console.log('  status:', await ev(`__lit.status`));
    console.log('  cardtext:', JSON.stringify(await ev(`__lit.doc.cards().map(c => [c.kind, c.text])`)));
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
