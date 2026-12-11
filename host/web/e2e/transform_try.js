// Draw-lens transform tool (`x`): pick a layer or image card → an
// eight-handle frame. Handle drags scale the contents (corners keep
// the ratio, ⇧ frees it); the chip's ⬚ (or a double-click) switches
// to crop, where edges move the window and the contents stay put,
// ink is clipped stroke-by-stroke, rasters keep a `crop` window in
// the card. Inside drags pan the crop window. Each pointer gesture
// is its own undo step.
//
//     node e2e/transform_try.js
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const root = join(dirname(fileURLToPath(import.meta.url)), '../../..');

const results = [];
const ok = (name, cond, detail = '') => {
    const line = `${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
    results.push(line);
    console.log(line);
};
async function poll(d, expr, ms = 15000) {
    return (await d.poll(expr, Boolean, { timeout: ms })).value || null;
}

async function drag(d, x0, y0, x1, y1, mod = 0) {
    await d.mouse('mousePressed', x0, y0, { modifiers: mod, button: 'left', clickCount: 1 });
    for (let i = 1; i <= 6; i++)
        await d.mouse('mouseMoved', x0 + ((x1 - x0) * i) / 6, y0 + ((y1 - y0) * i) / 6, { modifiers: mod, buttons: 1 });
    await d.mouse('mouseReleased', x1, y1, { modifiers: mod, button: 'left', clickCount: 1 });
    await d.frames(1); // the gesture's commit + box re-layout land by the next frame
}
// A plain click (press + release in place).
async function click(d, x, y) {
    await d.mouse('mousePressed', x, y, { button: 'left', clickCount: 1 });
    await d.mouse('mouseReleased', x, y, { button: 'left', clickCount: 1 });
    await d.frames(1);
}
// `__lit.p2s` is canvas-local; CDP wants viewport coords. Add the
// canvas rect's offset (the toolbar eats the top ~49px).
async function vp(d, px, py) {
    return d.eval(
        `(() => { const [x, y] = __lit.p2s(${px}, ${py});
            const r = document.querySelector('canvas').getBoundingClientRect();
            return [x + r.x, y + r.y]; })()`,
        true,
    );
}
// A handle's viewport centre, handles are DOM so this stays honest
// about where the pointer actually lands.
async function handleAt(d, id) {
    return d.eval(
        `(() => { const h = [...document.querySelectorAll('.xfh')].find(el => el.dataset.h === '${id}');
            if (!h) return null; const r = h.getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2]; })()`,
        true,
    );
}
async function chipAt(d, idx) {
    return d.eval(
        `(() => { const b = document.querySelectorAll('.xfchip button')[${idx}];
            if (!b) return null; const r = b.getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2]; })()`,
        true,
    );
}
// The layer's strokes' bounding box in page coords (layer xf applied).
const inkBoxExpr = `(() => {
    const xf = __lit.doc.layerXf('canvas');
    const sts = __lit.doc.strokes().filter(s => s.layer === 'canvas');
    let x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9;
    for (const s of sts) for (const [x, y] of s.points) {
        const px = xf.m ? xf.m[0]*x + xf.m[2]*y + xf.offset[0] : x + xf.offset[0];
        const py = xf.m ? xf.m[1]*x + xf.m[3]*y + xf.offset[1] : y + xf.offset[1];
        x0 = Math.min(x0, px); y0 = Math.min(y0, py);
        x1 = Math.max(x1, px); y1 = Math.max(y1, py);
    }
    return sts.length ? { n: sts.length, x0, y0, x1, y1 } : null;
})()`;

const { base: BASE, close: closeVite } = await serve();
const A = await Driver.launch();
let fails = 0;
try {
    await A.navigate(BASE);
    await A.waitFor('window.__lit && __lit.doc', { timeout: 240000, label: 'boot' });
    await A.eval(`__lit.openPage('xf-tool-e2e')`, true);
    await poll(A, `__lit.doc.name() === 'xf-tool-e2e'`);
    await A.eval(`__lit.mode = 'draw'`, true);
    await A.eval(`__lit.setView(0, 0, 1.5)`, true);
    await poll(A, `!!__lit.engine`, 120000);

    // ── ink layer: plant a 400×200 rectangle of strokes ──
    await A.eval(
        `(() => {
            const rect = [];
            const seg = (x0, y0, x1, y1) => {
                const pts = [];
                for (let i = 0; i <= 10; i++) pts.push([x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0.5, i]);
                return pts;
            };
            for (const [x0, y0, x1, y1] of [[200,300,600,300],[600,300,600,500],[600,500,200,500],[200,500,200,300]])
                rect.push({ r: 0.1, g: 0.2, b: 0.9, a: 1, size: 6, brush: 'pen', erase: false, points: seg(x0, y0, x1, y1) });
            __lit.doc.page.addStrokes('canvas', JSON.stringify(rect));
        })()`,
        true,
    );
    await A.eval(`(async () => { await __lit.doc.replayLayer(__lit.engine, 'canvas'); })()`, true);
    const ink0 = await settled(async () => await A.eval(inkBoxExpr, true), (ink0) => ink0?.n === 4 && ink0.x1 - ink0.x0 > 300);
    ok('ink rect planted', ink0?.n === 4 && ink0.x1 - ink0.x0 > 300, JSON.stringify(ink0));

    // ── select: press on the top edge picks the canvas layer ──
    await A.eval(`__lit.centerOn(400, 400)`, true);
    await A.eval(`__lit.tool = 'transform'`, true);
    const [ix, iy] = await vp(A, 400, 300);
    await click(A, ix, iy);
    const sel = await A.eval(
        `({ status: __lit.status, box: !!document.querySelector('.xfbox'), handles: document.querySelectorAll('.xfh').length })`,
        true,
    );
    ok('press on ink selects its layer', sel.box && sel.handles === 8, JSON.stringify(sel));

    // ── SE corner scales the ink about the NW anchor ──
    const se = await handleAt(A, 'se');
    const [nw0x, nw0y] = await vp(A, ink0.x0, ink0.y0);
    const ex = se[0] - (se[0] - nw0x) * 0.25;
    const ey = se[1] - (se[1] - nw0y) * 0.25;
    await A.mouse('mousePressed', se[0], se[1], { button: 'left', clickCount: 1 });
    const armed = await A.eval(`__lit.xfDrag`, true);
    for (let i = 1; i <= 6; i++)
        await A.mouse('mouseMoved', se[0] + ((ex - se[0]) * i) / 6, se[1] + ((ey - se[1]) * i) / 6, { buttons: 1 });
    const mid = await A.eval(`({ drag: __lit.xfDrag, sel: __lit.xfSel && __lit.xfSel.box })`, true);
    await A.mouse('mouseReleased', ex, ey, { button: 'left', clickCount: 1 });
    const afterSe = await A.eval(`__lit.status`, true);
    const ink1 = await settled(() => A.eval(inkBoxExpr, true), (b) => b && Math.abs((b.x1 - b.x0) / (ink0.x1 - ink0.x0) - 0.75) < 0.06);
    if (!ink1 || Math.abs((ink1.x1 - ink1.x0) / (ink0.x1 - ink0.x0) - 0.75) >= 0.06)
        console.log('    [se probe]', JSON.stringify({ se, nw: [nw0x, nw0y], armed, mid, afterSe }));
    const k = (ink1.x1 - ink1.x0) / (ink0.x1 - ink0.x0);
    ok('SE drag scales ink ~0.75×', Math.abs(k - 0.75) < 0.06, `k=${k?.toFixed(3)}`);
    ok('NW anchor stays pinned', Math.abs(ink1.x0 - ink0.x0) < 2 && Math.abs(ink1.y0 - ink0.y0) < 2, JSON.stringify({ x0: ink1.x0, y0: ink1.y0 }));
    ok('ink still has all four strokes', ink1.n === 4, `n=${ink1.n}`);

    // ── crop mode: chip ⬚ → dashed frame + scrim ──
    const chip = await chipAt(A, 1); // [⤢, ⬚, ✕], cropable target
    const atChip = await A.eval(
        `(() => { const el = document.elementFromPoint(${chip[0]}, ${chip[1]}); return el ? el.tagName + '.' + el.className : null; })()`,
        true,
    );
    await click(A, chip[0], chip[1]);
    const cropUi = await A.eval(
        `({ crop: !!document.querySelector('.xfbox.crop'), scrim: document.querySelectorAll('.xfscrim').length, mode: __lit.xfSel?.mode, status: __lit.status })`,
        true,
    );
    if (!cropUi.crop) console.log('    [chip probe]', JSON.stringify({ chip, atChip, cropUi }));
    ok('chip switches to crop mode', cropUi.crop, JSON.stringify(cropUi));

    // ── E edge inward crops the right third, the scrim marks the
    // outgoing region while the drag runs ──
    const e = await handleAt(A, 'e');
    const w0 = ink1.x1 - ink1.x0;
    await A.mouse('mousePressed', e[0], e[1], { button: 'left', clickCount: 1 });
    for (let i = 1; i <= 6; i++)
        await A.mouse('mouseMoved', e[0] - ((e[0] - nw0x) * (1 / 3) * i) / 6, e[1], { buttons: 1 });
    const scrim = await A.eval(`document.querySelectorAll('.xfscrim').length`, true);
    ok('scrim marks the cropped-out region', scrim > 0, `scrim=${scrim}`);
    await A.mouse('mouseReleased', e[0] - (e[0] - nw0x) / 3, e[1], { button: 'left', clickCount: 1 });
    const ink2 = await settled(() => A.eval(inkBoxExpr, true), (b) => b && b.x1 < ink1.x1 - w0 * 0.2);
    const rightGone = ink2.x1 < ink1.x1 - w0 * 0.2;
    ok('E-edge crop cuts the right side', rightGone, JSON.stringify({ was: ink1.x1, now: ink2.x1 }));
    ok('crop clips mid-stroke, not just drops', ink2.x1 - ink2.x0 < w0 * 0.8, `w=${(ink2.x1 - ink2.x0).toFixed(0)}`);

    // ── undo: one step per drag ──
    await A.key('z');
    const inkU1 = await settled(async () => await A.eval(inkBoxExpr, true), (inkU1) => inkU1.n === 4 && Math.abs(inkU1.x1 - ink1.x1) < 2);
    ok('first undo restores the pre-crop ink', inkU1.n === 4 && Math.abs(inkU1.x1 - ink1.x1) < 2, JSON.stringify(inkU1));
    await A.key('z');
    const inkU2 = await settled(async () => await A.eval(inkBoxExpr, true), (inkU2) => inkU2.n === 4 && Math.abs(inkU2.x1 - ink0.x1) < 2);
    ok('second undo restores the pre-scale ink', inkU2.n === 4 && Math.abs(inkU2.x1 - ink0.x1) < 2, JSON.stringify(inkU2));
    await A.key('y'); // redo the scale back
    await settled(() => A.eval(inkBoxExpr, true), (b) => b && Math.abs(b.x1 - ink1.x1) < 2);
    await A.key('y'); // redo the crop back
    const inkR = await settled(async () => await A.eval(inkBoxExpr, true), (inkR) => inkR.x1 < ink1.x1);
    ok('redo replays both drags', inkR.x1 < ink1.x1, JSON.stringify(inkR));

    // ── image card: scale, crop, pan the window ──
    // Explicit h, addCard alone leaves h=0 (drop flow sizes to the
    // bitmap); the frame needs real dims for the box.
    const cardId = await A.eval(
        `(async () => {
            const cv = document.createElement('canvas'); cv.width = 300; cv.height = 200;
            const g = cv.getContext('2d');
            const gr = g.createLinearGradient(0, 0, 300, 0);
            gr.addColorStop(0, '#e33'); gr.addColorStop(0.5, '#3e3'); gr.addColorStop(1, '#33e');
            g.fillStyle = gr; g.fillRect(0, 0, 300, 200);
            const blob = await new Promise(r => cv.toBlob(r, 'image/png'));
            const token = __lit.doc.page.putBlob(new Uint8Array(await blob.arrayBuffer()));
            const id = __lit.doc.addCard(900, 300, 240, 'image', 'xfimg\\nimage image/png ' + token + '\\n');
            __lit.doc.setCardRect(id, 900, 300, 240, 160);
            __lit.doc.dirty(); __lit.syncCards();
            return id;
        })()`,
        true,
    );
    await poll(A, `__lit.cards.some(c => c.id === ${JSON.stringify(cardId)})`);
    await poll(A, `!!document.querySelector('[data-card-id="${cardId}"] .cardimg')`, 10000);
    await A.eval(`__lit.centerOn(900 + 120, 300 + 80)`, true);

    // Select the card by pressing its centre.
    const [ccx, ccy] = await vp(A, 900 + 120, 300 + 80);
    await click(A, ccx, ccy);
    const cardSel = await A.eval(
        `({ status: __lit.status, box: !!document.querySelector('.xfbox') })`,
        true,
    );
    ok('press selects the image card', cardSel.box && /xfimg/.test(cardSel.status), JSON.stringify(cardSel));

    // SE scale 1.25×, ratio preserved, crop stays null.
    const se2 = await handleAt(A, 'se');
    const nw2 = await handleAt(A, 'nw');
    await drag(A, se2[0], se2[1], se2[0] + (se2[0] - nw2[0]) * 0.25, se2[1] + (se2[1] - nw2[1]) * 0.25);
    const card1 = await A.eval(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { w: c.w, h: c.h, crop: c.crop && [...c.crop] }; })()`,
        true,
    );
    // Corner drags keep the ratio, the factor reads off the pointer's
    // projection, so assert direction + uniformity rather than 1.25.
    const kw = card1.w / 240;
    const kh = card1.h / 160;
    ok('card scales up ~1.25×', kw > 1.1 && Math.abs(kw - kh) < 0.02, JSON.stringify(card1));
    ok('scale leaves crop null', card1.crop === null, JSON.stringify(card1.crop));

    // Crop: chip ⬚, E edge in to ~70%.
    const chip2 = await chipAt(A, 1);
    await click(A, chip2[0], chip2[1]);
    const e2 = await handleAt(A, 'e');
    const nw3 = await handleAt(A, 'nw');
    await drag(A, e2[0], e2[1], nw3[0] + (e2[0] - nw3[0]) * 0.7, e2[1]);
    const card2 = await A.settle(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { w: c.w, crop: c.crop && [...c.crop] }; })()`,
        (c) => c.w < card1.w * 0.85 && !!c.crop,
    );
    ok('E-edge crop shrinks the frame', card2.w < card1.w * 0.85, `w=${card2.w}`);
    ok('crop window persists as fractions', !!card2.crop && card2.crop[2] < 0.85 && card2.crop[2] > 0.6, JSON.stringify(card2.crop));

    // Inside-drag pans the window through the source.
    const [px0, py0] = await vp(A, 900 + card2.w / 2, 300 + 80);
    await drag(A, px0, py0, px0 - 60, py0);
    const card3 = await A.eval(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { w: c.w, crop: c.crop && [...c.crop] }; })()`,
        true,
    );
    ok('inside-drag pans the crop window', !!card3.crop && card3.crop[0] > 0.05 && card3.crop[2] > card2.crop[2], JSON.stringify(card3.crop));
    ok('pan keeps the frame size', Math.abs(card3.w - card2.w) < 2, `w=${card3.w}`);

    // Undo: pan back, then crop back, separate steps.
    await A.key('z');
    const card4 = await A.settle(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return c.crop && [...c.crop]; })()`,
        (c) => !!c && Math.abs(c[0] - card2.crop[0]) < 0.02,
    );
    ok('undo restores the pre-pan window', !!card4 && Math.abs(card4[0] - card2.crop[0]) < 0.02, JSON.stringify(card4));
    await A.key('z');
    const card5 = await A.settle(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { w: c.w, crop: c.crop }; })()`,
        (c) => c.crop === null && Math.abs(c.w - card1.w) < 2,
    );
    ok('undo restores the pre-crop card', card5.crop === null && Math.abs(card5.w - card1.w) < 2, JSON.stringify(card5));
} finally {
    await A.close().catch(() => {});
    closeVite();
}
fails = results.filter((l) => l.startsWith('FAIL')).length;
console.log(fails ? `\n${fails} failed` : '\nall green');
process.exit(fails ? 1 : 0);
