// Code dragging (Alt+press on code → refactorings as drop zones): on a
// fresh page with a short program, Alt-dragging the `let c` line above
// `let a` moves it there and the page still checks; the zones offered
// never include a slot below the statement that reads `c`; an argument
// Alt-dragged onto its sibling swaps the two. r[verify app.code-drag]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
/// Bundled dev serves its last good bundle while a rebuild runs: boot
/// only once `/__build-health` says the bundle is current.
const waitFresh = async (base) => {
    for (let k = 0; k < 180; k++) {
        const h = await fetch(base + '__build-health').then((r) => r.json()).catch(() => null);
        if (h && !h.stale) return h;
        await new Promise((r) => setTimeout(r, 1000));
    }
    return null;
};
const d = await Driver.launch();
lap('launched');
const ev = (e) => d.eval(e, true);
const PROGRAM = 'let a = 1;\nlet b = a + 1;\nlet c = 2;\nlet d = b + c;\nprint(d);\nfn g(x: int, y: int) -> int { x - y }\nlet q = g(3, 4);\n';
let cardId = '';
/// Client coords of a text needle in the program, through the editor's
/// own position mapping.
const spotOf = (needle) => ev(`(() => {
    const v = __lit.cmView('${cardId}'); if (!v) return null;
    const i = v.state.doc.toString().indexOf(${JSON.stringify(needle)}); if (i < 0) return null;
    const c = v.coordsAtPos(i); return c ? [c.left + 1, (c.top + c.bottom) / 2] : null;
})()`);
/// Alt+press at `from`, glide to `to`, release. The press on the editor's
/// content so CodeMirror's handler sees it; moves and the release on the
/// window, where the drag listens.
const altDrag = (from, to) => d.eval(`(async () => {
    const cm = __lit.cmView('${cardId}').contentDOM;
    const fire = (el, type, [x, y]) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 9, isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, altKey: true, clientX: x, clientY: y }));
    const [fx, fy] = ${JSON.stringify(from)}; const [tx, ty] = ${JSON.stringify(to)};
    fire(cm, 'pointerdown', [fx, fy]);
    for (let k = 1; k <= 6; k++) { await new Promise((r) => setTimeout(r, 120)); fire(window, 'pointermove', [fx + ((tx - fx) * k) / 6, fy + ((ty - fy) * k) / 6]); }
    // give the eval time to answer before the release
    for (let k = 0; k < 1500 && !__lit.codeDrag && !/drag:|nowhere/.test(__lit.status); k++) await new Promise((r) => setTimeout(r, 100));
    fire(window, 'pointermove', [tx, ty]);
    await new Promise((r) => setTimeout(r, 60));
    const snap = __lit.codeDrag ? { zones: __lit.codeDrag.zones.length, active: __lit.codeDrag.active, labels: __lit.codeDrag.cands.map((c) => c.label) } : { status: __lit.status };
    fire(window, 'pointerup', [tx, ty]);
    return snap;
})()`, true, 180000);
const cardText = () => ev(`__lit.cards.find((c) => c.id === '${cardId}')?.text ?? ''`);
try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE);
    await d.openPage('zz-codedrag');
    lap('booted');
    const ins = await ev(`__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'code', text: ${JSON.stringify(PROGRAM)}, x: 80, y: 120 })`);
    cardId = ins.id;
    await d.waitFor(`!!__lit.cmView('${cardId}')`, { timeout: 20000 });
    await ev(`__lit.mode = 'edit'`);
    await d.waitFor(`__lit.liveInfo?.src?.includes('let q = g(3, 4)')`, { timeout: 120000, label: 'program live' });
    lap('program live');

    // the eval side first: what can `let c` do?
    const raw = await d.eval(`__lit.codeDragsAt('${cardId}', __lit.cmView('${cardId}').state.doc.toString().indexOf('let c'))`, true, 180000);
    check('the eval offers moves for `let c`', !!raw?.answer?.cands?.length, JSON.stringify(raw).slice(0, 300));
    lap('eval answered');

    // `let c` above `let a`: the zones offered are lines 1 and 2 only
    const from = await spotOf('let c');
    const to = await spotOf('let a');
    check('found the lines', !!from && !!to, JSON.stringify([from, to]));
    const snap = await altDrag(from, [to[0] - 2, to[1] - 4]);
    check('zones were offered', !!snap && snap.zones === 2, JSON.stringify(snap));
    check('no zone below the statement that reads c', !!snap && !snap.labels.some((l) => /line [5-9]|end of the block/.test(l)), JSON.stringify(snap));
    check('the nearest zone was lit', !!snap && snap.active !== null, JSON.stringify(snap));
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${cardId}')?.text ?? '').startsWith('let c = 2;\\nlet a = 1;')`, { timeout: 20000, label: 'moved' }).catch(() => {});
    const t1 = await cardText();
    check('dropping moved `let c` to the top', t1.startsWith('let c = 2;\nlet a = 1;\nlet b = a + 1;\nlet d = b + c;'), t1.slice(0, 80));
    lap('move done');

    // an argument onto its sibling: `g(3, 4)` → `g(4, 3)`
    const a3 = await spotOf('3, 4');
    const a4 = await spotOf('4);');
    const snap2 = await altDrag(a3, a4);
    check('the argument swap was offered', !!snap2 && snap2.labels.includes('swap with argument 2'), JSON.stringify(snap2));
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${cardId}')?.text ?? '').includes('g(4, 3)')`, { timeout: 20000, label: 'swapped' }).catch(() => {});
    check('dropping swapped the arguments', (await cardText()).includes('let q = g(4, 3);'), await cardText());
    check('nothing is left mid-drag', (await ev(`__lit.codeDrag`)) === null);
    lap('swap done');

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
