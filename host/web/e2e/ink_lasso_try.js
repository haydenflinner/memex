// The stroke lasso: a loop drawn with the select tool picks the strokes of
// the active layer inside it, and dragging the box moves them, a corner
// scales them, and recolour, duplicate and delete each edit the page as
// one undoable step.
// r[verify ink.lasso]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const near = (a, b, e = 1.5) => Math.abs(a - b) <= e;
const at = (x, y) => json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]]`);
// drag the mouse through page points
async function drag(pts) {
    const s = await Promise.all(pts.map(([x, y]) => at(x, y)));
    await d.mouse('mousePressed', s[0][0], s[0][1]);
    for (let i = 1; i < s.length; i++) {
        const [x0, y0] = s[i - 1],
            [x1, y1] = s[i];
        for (let k = 1; k <= 4; k++) await d.mouse('mouseMoved', x0 + ((x1 - x0) * k) / 4, y0 + ((y1 - y0) * k) / 4);
        await d.frames(1);
    }
    await d.mouse('mouseReleased', s.at(-1)[0], s.at(-1)[1]);
    await new Promise((r) => setTimeout(r, 600));
}
const STROKES = `__lit.doc.strokes().map((s) => ({ id: s.id, x: s.points[0][0], y: s.points[0][1], size: s.size, color: s.color }))`;
try {
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`
        await __lit.openPage("ink-lasso-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        const doc = __lit.doc;
        for (const s of doc.strokes()) doc.page.deleteStrokes(JSON.stringify([s.id]));
        const layer = doc.layers().find((l) => l.id === "canvas")?.id ?? doc.layers()[0].id;
        __lit.activeLayer = layer;
        // three short strokes, and the loop will hold the first two
        for (const [x, y] of [[300, 300], [400, 320], [900, 900]]) {
            const id = doc.page.beginStroke(layer, 0.1, 0.1, 0.1, 1, 0.05, "Ink Pen", false);
            for (let i = 0; i <= 6; i++) doc.page.pushPoint(id, x + i * 8, y + i * 3, 0.6, i * 16);
            doc.page.endStroke(id);
        }
        doc.dirty(); __lit.syncCards(); __lit.pokeRemote();
        __lit.setView(0, 0, 0.5); __lit.centerOn(500, 500);
        await new Promise(r => setTimeout(r, 1200));
        __lit.tool = "select";
        return 1;`);
    const before = await json(`return ${STROKES}`);
    await drag([[250, 250], [500, 250], [500, 400], [250, 400], [250, 260]]);
    const sel = await json(`return __lit.inkLook.strokeSel`);
    check('the loop picks the strokes inside it', sel?.ids.length === 2 && sel.ids.includes(before[0].id) && sel.ids.includes(before[1].id), JSON.stringify(sel));
    // drag inside the box: a move by (100, 50)
    const cx = (sel.box[0] + sel.box[2]) / 2,
        cy = (sel.box[1] + sel.box[3]) / 2;
    await drag([[cx, cy], [cx + 50, cy + 25], [cx + 100, cy + 50]]);
    const moved = await json(`return ${STROKES}`);
    check('dragging the box moves the picked strokes', near(moved[0].x, before[0].x + 100, 3) && near(moved[0].y, before[0].y + 50, 3) && near(moved[2].x, before[2].x, 0.01), JSON.stringify(moved));
    await d.key('z');
    await new Promise((r) => setTimeout(r, 800));
    const undone = await json(`return ${STROKES}`);
    check('the move undoes as one step', near(undone[0].x, before[0].x, 0.01) && near(undone[0].y, before[0].y, 0.01), JSON.stringify(undone));
    // a corner: scale ×2 about the box centre
    const sel2 = await json(`return __lit.inkLook.strokeSel`);
    const [x0, y0, x1, y1] = sel2.box;
    const mx = (x0 + x1) / 2,
        my = (y0 + y1) / 2;
    await drag([[x1, y1], [x1 + (x1 - mx) * 0.5, y1 + (y1 - my) * 0.5], [x1 + (x1 - mx), y1 + (y1 - my)]]);
    const scaled = await json(`return ${STROKES}`);
    check('a corner scales them, brush size too', near(scaled[0].size, before[0].size * 2, 0.01) && near(scaled[0].x, mx + (before[0].x - mx) * 2, 4), JSON.stringify({ scaled: scaled[0], before: before[0], mx }));
    const ed = await json(`
        const L = __lit.inkLook;
        __lit.inkColor = [1, 0, 0, 1];
        await L.selEdit("recolor");
        const red = __lit.doc.strokes().filter((s) => L.strokeSel.ids.includes(s.id)).every((s) => s.color[0] === 1 && s.color[1] === 0);
        const n0 = __lit.doc.strokes().length;
        await L.selEdit("duplicate");
        const n1 = __lit.doc.strokes().length;
        const dupSel = L.strokeSel.ids.length;
        await L.selEdit("delete");
        const n2 = __lit.doc.strokes().length;
        return { red, n0, n1, n2, dupSel, after: L.strokeSel };`);
    check('recolour gives the picked strokes the pen colour', ed.red, JSON.stringify(ed));
    check('duplicate copies them and picks the copies', ed.n1 === ed.n0 + 2 && ed.dupSel === 2, JSON.stringify(ed));
    check('delete removes the picked strokes', ed.n2 === ed.n0 && ed.after === null, JSON.stringify(ed));
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'ink lasso: all passed' : 'ink lasso: FAILED');
process.exit(ok ? 0 : 1);
