// Rotating and mirroring the view: view state, never the page. The card
// layer, the screen-to-page map and the pen all follow it (ink lands
// under the pen in a rotated, mirrored view), a two-finger twist rotates
// it and snaps near quarter turns, the reset puts it upright, and the
// sharp zoom view still draws when the view is rotated.
// r[verify ink.view.turn] r[verify ink.view.snap]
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
// a plane point in viewport CSS px
const at = (x, y) => json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]]`);
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1000, height: 800, deviceScaleFactor: 2, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    const heads0 = await json(`
        await __lit.openPage("ink-view-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        const doc = __lit.doc;
        for (const s of doc.strokes()) doc.page.deleteStrokes(JSON.stringify([s.id]));
        __lit.activeLayer = doc.layers().find((l) => l.id === "canvas")?.id ?? doc.layers()[0].id;
        doc.addCard(400, 300, 300, "markdown", "# turned");
        doc.dirty(); __lit.syncCards();
        __lit.tool = "cursor";
        __lit.setView(0, 0, 0.6);
        await new Promise(r => setTimeout(r, 800));
        return doc.page.headsKey();`);
    // rotate 30° and mirror: the forward and back maps agree, and the card
    // layer draws a page point where p2s says it is
    const v = await json(`
        __lit.inkLook.setViewTurn(Math.PI / 6, true);
        await new Promise(r => setTimeout(r, 200));
        const p = __lit.p2s(400, 300);
        const back = __lit.s2p(p[0], p[1]);
        const card = document.querySelector(".cards [data-card-id], .cards .card");
        const m = new DOMMatrix(getComputedStyle(document.querySelector(".cards")).transform);
        const q = m.transformPoint(new DOMPoint(400, 300));
        return { p, back, q: [q.x, q.y], rot: __lit.inkLook.viewRot, mir: __lit.inkLook.viewMirror, heads: __lit.doc.page.headsKey() };`);
    check('screen and page maps round-trip in a rotated, mirrored view', near(v.back[0], 400, 0.5) && near(v.back[1], 300, 0.5), JSON.stringify(v));
    check('the card layer agrees with the map', near(v.q[0], v.p[0]) && near(v.q[1], v.p[1]), JSON.stringify(v));
    check('rotating and mirroring is not a page edit', v.heads === heads0, `${v.heads} vs ${heads0}`);
    // the pen: a stroke drawn on screen lands under the pen in the page
    await json(`__lit.tool = "draw"; return 1`);
    const a = await at(600, 500);
    const b = await at(700, 520);
    await d.mouse('mousePressed', a[0], a[1]);
    for (let i = 1; i <= 6; i++) {
        await d.mouse('mouseMoved', a[0] + ((b[0] - a[0]) * i) / 6, a[1] + ((b[1] - a[1]) * i) / 6);
        await d.frames(1);
    }
    await d.mouse('mouseReleased', b[0], b[1]);
    await new Promise((r) => setTimeout(r, 400));
    const s = await json(`const st = __lit.doc.strokes().at(-1); return st && [st.points[0].slice(0, 2), st.points.at(-1).slice(0, 2)]`);
    check('ink lands under the pen', !!s && near(s[0][0], 600, 3) && near(s[0][1], 500, 3) && near(s[1][0], 700, 3) && near(s[1][1], 520, 3), JSON.stringify(s));
    // snapping
    const sn = await json(`const f = __lit.inkLook.snapTurn; const deg = (x) => Math.round(f(x * Math.PI / 180) * 1800 / Math.PI) / 10; return [deg(86), deg(80), deg(-93), deg(181)]`);
    check('near a quarter turn snaps, further off does not', sn[0] === 90 && sn[1] === 80 && sn[2] === -90 && Math.abs(sn[3]) === 180, JSON.stringify(sn));
    // a two-finger twist: synthetic touch pointers on the canvas
    const tw = await json(`
        __lit.inkLook.setViewTurn(0, false); __lit.tool = "cursor";
        await new Promise(r => setTimeout(r, 200));
        const cv = document.querySelector(".canvas-wrap canvas"), R = cv.getBoundingClientRect();
        const cx = R.left + R.width / 2, cy = R.top + R.height / 2;
        const send = (type, id, x, y) => cv.dispatchEvent(new PointerEvent(type, { pointerId: id, pointerType: "touch", isPrimary: id === 11, clientX: x, clientY: y, bubbles: true, cancelable: true, buttons: type === "pointerup" ? 0 : 1 }));
        const pos = (deg) => { const t = deg * Math.PI / 180; return [[cx - 120 * Math.cos(t), cy - 120 * Math.sin(t)], [cx + 120 * Math.cos(t), cy + 120 * Math.sin(t)]]; };
        let [p1, p2] = pos(0);
        send("pointerdown", 11, ...p1); send("pointerdown", 12, ...p2);
        for (let deg = 4; deg <= 40; deg += 4) { [p1, p2] = pos(deg); send("pointermove", 11, ...p1); send("pointermove", 12, ...p2); await new Promise(r => requestAnimationFrame(r)); }
        const free = __lit.inkLook.viewRot * 180 / Math.PI;
        for (let deg = 44; deg <= 87; deg += 4) { [p1, p2] = pos(deg); send("pointermove", 11, ...p1); send("pointermove", 12, ...p2); await new Promise(r => requestAnimationFrame(r)); }
        [p1, p2] = pos(87); send("pointermove", 11, ...p1); send("pointermove", 12, ...p2);
        const snapped = __lit.inkLook.viewRot * 180 / Math.PI;
        send("pointerup", 11, ...p1); send("pointerup", 12, ...p2);
        return { free, snapped };`);
    check('a twist rotates the view with the fingers', near(tw.free, -40, 2), JSON.stringify(tw));
    check('near a quarter turn it snaps', near(tw.snapped, -90, 0.01), JSON.stringify(tw));
    // the sharp zoom view draws in a rotated view
    await json(`__lit.setView(0, 0, 3); __lit.centerOn(650, 510); __lit.inkLook.setViewTurn(Math.PI / 5, false); return 1`);
    const shown = await d.poll(`[...document.querySelectorAll(".inkdetail canvas")].filter(c => c.style.display === "block").length`, (n) => n === 1, { timeout: 15000 });
    check('the sharp zoom view draws rotated', shown.ok);
    // the reset
    const reset = await json(`
        await new Promise(r => setTimeout(r, 200));
        const b = document.querySelector('[data-view="reset"]');
        b?.click();
        await new Promise(r => setTimeout(r, 200));
        return { had: !!b, rot: __lit.inkLook.viewRot, mir: __lit.inkLook.viewMirror };`);
    check('the reset puts the view upright', reset.had && reset.rot === 0 && reset.mir === false, JSON.stringify(reset));
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'ink view: all passed' : 'ink view: FAILED');
process.exit(ok ? 0 : 1);
