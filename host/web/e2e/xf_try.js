// Draw-mode transform tool (`w`): drag moves, ⇧-drag rotates, ⌥-drag
// shears. On cards and ink layers. Shear stores a full affine `m`
// (`[a,b,c,d]` CSS order) so it composes with rotation; `rot` mirrors
// the polar angle. Hit-tests inverse-map the transform, and the matrix
// survives save/reload.
//
//     node e2e/xf_try.js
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

// A CDP drag: press at (x0,y0), steps to (x1,y1), release. `mod` is the
// CDP modifier bitmask. Alt=1, shift=8.
async function drag(d, x0, y0, x1, y1, mod = 0) {
    await d.mouse('mousePressed', x0, y0, { modifiers: mod, button: 'left', clickCount: 1 });
    for (let i = 1; i <= 6; i++)
        await d.mouse('mouseMoved', x0 + ((x1 - x0) * i) / 6, y0 + ((y1 - y0) * i) / 6, { modifiers: mod, buttons: 1 });
    await d.mouse('mouseReleased', x1, y1, { modifiers: mod, button: 'left', clickCount: 1 });
    await d.frames(1); // the gesture's commit lands by the next frame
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

const { base: BASE, close: closeVite } = await serve();
const A = await Driver.launch();
let fails = 0;
try {
    await A.boot(BASE);
    await A.openPage('xf-e2e');
    // The move/draw tools live on the draw-mode canvas, a fresh page
    // boots in edit mode where cards own the presses. The engine must
    // be up before the first gesture: `moveToolUp` bails while it's
    // still booting.
    await A.eval(`__lit.mode = 'draw'`, true);
    await A.eval(`__lit.setView(0, 0, 1.5)`, true);
    await poll(A, `!!__lit.engine`, 120000);

    // Seed a plain code card and place it mid-screen.
    const cardId = await A.eval(
        `(() => { const id = __lit.doc.addCard(200, 200, 400, 'code', '1 + 1'); __lit.doc.dirty(); __lit.syncCards(); return id; })()`,
        true,
    );
    await poll(A, `__lit.cards.some(c => c.id === ${JSON.stringify(cardId)})`);

    // ── ⌥-drag skews a card about its centre ──
    // Card (200,200,400,h~26): centre (400,213). Centre it in view,
    // grab inside near the bottom and pull right.
    await A.eval(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); __lit.centerOn(c.x + c.w / 2, c.y + 20); })()`,
        true,
    );
    const gp = await A.eval(
        `(() => { const c = __lit.cards.find(c => c.id === ${JSON.stringify(cardId)}); const h = c.h || 26; return [c.x + c.w / 2, c.y + h - 4]; })()`,
        true,
    );
    const [gx, gy] = await vp(A, gp[0], gp[1]);
    await A.eval(`__lit.tool = 'move'`, true);
    await drag(A, gx, gy, gx + 60, gy, 1);
    const skewProbe = await A.eval(`({status: __lit.status, tool: __lit.tool, mode: __lit.mode, grab: [${gx}, ${gy}]})`, true);
    if (skewProbe.status !== 'skewed') console.log('    [drag probe]', JSON.stringify(skewProbe));
    const card0 = await A.eval(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { m: c.m && [...c.m], rot: c.rot }; })()`,
        true,
    );
    ok('⌥-drag stores an affine on the card', !!card0?.m && card0.m.length === 4, JSON.stringify(card0));
    ok('shear matrix has the off-diagonal term', !!card0?.m && Math.abs(card0.m[2]) > 0.2, JSON.stringify(card0?.m));
    ok('rot mirrors the matrix polar angle', !!card0?.m && Math.abs(card0.rot - (180 / Math.PI) * Math.atan2(card0.m[1] - card0.m[2], card0.m[0] + card0.m[3])) < 0.01, `rot=${card0?.rot}`);

    // The DOM overlay carries a valid six-arg CSS matrix.
    const cssXf = await A.eval(`document.querySelector('[data-card-id="${cardId}"]')?.style.transform`, true);
    ok('card overlay renders the matrix', typeof cssXf === 'string' && cssXf.startsWith('matrix(') && cssXf.split(',').length === 6, cssXf);

    // ── ⇧-drag rotates the skewed card, composition keeps the shear ──
    const cp = await A.eval(
        `(() => { const c = __lit.cards.find(c => c.id === ${JSON.stringify(cardId)}); const h = c.h || 26; return [c.x + c.w / 2, c.y + h / 2]; })()`,
        true,
    );
    const [cx0, cy0] = await vp(A, cp[0], cp[1]);
    const mBefore = card0.m;
    // Arc: grab right of the centre, swing down 80px.
    await drag(A, cx0 + 80, cy0, cx0 + 80, cy0 + 80, 8);
    const card1 = await A.eval(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { m: c.m && [...c.m], rot: c.rot }; })()`,
        true,
    );
    ok('⇧-rotate composes into the card matrix', !!card1?.m && JSON.stringify(card1.m) !== JSON.stringify(mBefore), JSON.stringify(card1));
    ok('rotation lands in the polar mirror', !!card1 && Math.abs(card1.rot) > 5, `rot=${card1?.rot}`);

    // ── the card frame tracks the pointer mid-drag, not just on release ──
    const [vx0, vy0] = await A.eval(
        `(() => { const c = __lit.cards.find(c => c.id === ${JSON.stringify(cardId)});
            const r = document.querySelector('canvas').getBoundingClientRect();
            const [x, y] = __lit.p2s(c.x + c.w / 2, c.y + (c.h || 26) / 2);
            return [x + r.x, y + r.y]; })()`,
        true,
    );
    await A.mouse('mousePressed', vx0, vy0, { button: 'left', clickCount: 1 });
    await A.mouse('mouseMoved', vx0 + 90, vy0 + 30, { buttons: 1 });
    const midCard = await A.settle(
        `(() => { const c = __lit.cards.find(c => c.id === ${JSON.stringify(cardId)});
            return { x: c.x, md: __lit.moveDrag }; })()`,
        (m) => !!m?.md?.card && m.md.mat[4] > 10,
        { timeout: 3000 },
    );
    ok('card follows the pointer mid-drag', !!midCard?.md?.card && midCard.md.mat[4] > 10, JSON.stringify(midCard));
    await A.mouse('mouseReleased', vx0 + 90, vy0 + 30, { button: 'left' });
    const cfin = await settled(async () => await A.eval(`__lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}).x`, true), (cfin) => Math.abs(cfin - (midCard?.x ?? NaN)) < 1);
    ok('release commits the live position', Math.abs(cfin - (midCard?.x ?? NaN)) < 1, `doc=${cfin} mid=${midCard?.x}`);

    // ── ink layer: draw, skew, hit-test ──
    // A vertical stroke so its points sit off the shear pivot row,
    // a shear about the bbox centre would leave a horizontal stroke's
    // own points unmoved, which can't discriminate hit-test misses.
    // Screen-first coords: fixed plane points can sit outside the
    // viewport after `centerOn`, and CDP drops those events.
    await A.eval(`__lit.activeLayer = 'code'`, true);
    await A.eval(`__lit.tool = 'draw'`, true);
    const [sx0, sy0] = await A.eval(
        `[Math.round(innerWidth / 2), Math.round(innerHeight * 0.72)]`,
        true,
    );
    await drag(A, sx0, sy0, sx0, sy0 + 80);
    const n0 = await settled(async () => await A.eval(`__lit.doc.strokes().length`, true), (n0) => n0 > 0);
    ok('stroke lands on the layer', n0 > 0, `strokes=${n0}`);

    // ── the layer previews mid-drag: its raster hides and the
    // strokes repaint under the live delta (no doc write yet) ──
    await A.eval(`__lit.tool = 'move'`, true);
    const lp = await A.eval(
        `(() => {
            const st = __lit.doc.strokes().find(s => s.layer === 'canvas');
            if (!st) return null;
            const xf = __lit.doc.layerXf('canvas');
            const [lx0, ly0] = st.points[0];
            const [x, y] = __lit.p2s(
                xf.m ? xf.m[0]*lx0 + xf.m[2]*ly0 + xf.offset[0] : lx0 + xf.offset[0],
                xf.m ? xf.m[1]*lx0 + xf.m[3]*ly0 + xf.offset[1] : ly0 + xf.offset[1],
            );
            const r = document.querySelector('canvas').getBoundingClientRect();
            return [x + r.x, y + r.y];
        })()`,
        true,
    );
    if (!lp) {
        ok('layer raster previews mid-drag', false, 'no stroke to grab');
    } else {
        const off0 = (await A.eval(`__lit.doc.layerXf('canvas').offset`, true)) ?? [0, 0];
        await A.mouse('mousePressed', lp[0], lp[1], { button: 'left', clickCount: 1 });
        await A.mouse('mouseMoved', lp[0] + 75, lp[1] + 20, { buttons: 1 });
        const midLayer = await A.settle(
            `JSON.stringify({ md: __lit.moveDrag, off: __lit.doc.layerXf('canvas').offset })`,
            (j) => { const m = JSON.parse(j ?? 'null'); return !!m?.md && m.md.hid !== null && m.md.mat[4] > 5; },
            { timeout: 3000 },
        );
        const ml = JSON.parse(midLayer ?? 'null');
        // The engine layer hides for the repaint, `hid` set means the
        // live preview path ran; the doc offset must NOT have moved yet.
        ok(
            'layer raster previews mid-drag',
            !!ml?.md && ml.md.card === false && ml.md.page > 0 && ml.md.hid !== null && ml.md.mat[4] > 5 &&
                Math.abs(ml.off[0] - off0[0]) < 1 && Math.abs(ml.off[1] - off0[1]) < 1,
            midLayer,
        );
        await A.mouse('mouseReleased', lp[0] + 75, lp[1] + 20, { button: 'left' });
        const off1 = await settled(async () => await A.eval(`__lit.doc.layerXf('canvas').offset`, true), (off1) => !!off1 && off1[0] - off0[0] > 10);
        ok('release commits the layer offset', !!off1 && off1[0] - off0[0] > 10, JSON.stringify({ off0, off1 }));
    }
    // Grab the stroke's top point (off the bbox-centre pivot) and pull
    // horizontally, k = dx / |grab − pivot|.
    const gp2 = await A.eval(
        `(() => {
            const st = __lit.doc.strokes().find(s => s.layer === 'canvas');
            if (!st) return null;
            const xf = __lit.doc.layerXf('canvas');
            const [lx0, ly0] = st.points[0];
            return [
                xf.m ? xf.m[0]*lx0 + xf.m[2]*ly0 + xf.offset[0] : lx0 + xf.offset[0],
                xf.m ? xf.m[1]*lx0 + xf.m[3]*ly0 + xf.offset[1] : ly0 + xf.offset[1],
            ];
        })()`,
        true,
    );
    const g = gp2 && (await vp(A, gp2[0], gp2[1]));
    if (!g) {
        ok('⌥-drag stores an affine on the layer', false, 'no stroke to grab');
        ok('shear carries a real off-diagonal term', false, 'no stroke to grab');
    } else {
    const [lx, ly] = g;
    await drag(A, lx, ly, lx + 60, ly, 1);
    const lxf = await A.eval(`__lit.doc.layerXf('canvas')`, true);
    ok('⌥-drag stores an affine on the layer', !!lxf?.m && lxf.m.length === 4, JSON.stringify(lxf));
    ok('shear carries a real off-diagonal term', !!lxf?.m && Math.abs(lxf.m[2]) > 0.2, JSON.stringify(lxf?.m));
    }

    // Hit-test: the sheared position picks the layer; a point 80 units
    // off the sheared stroke misses and falls back to the active layer.
    await A.eval(`__lit.activeLayer = 'caps'`, true);
    const pts0 = await A.eval(
        `(() => {
            const xf = __lit.doc.layerXf('canvas');
            const st = __lit.doc.strokes().find(s => s.layer === 'canvas');
            if (!st || !xf?.m) return null;
            const [lx0, ly0] = st.points[0];
            const px = xf.m[0]*lx0 + xf.m[2]*ly0 + xf.offset[0];
            const py = xf.m[1]*lx0 + xf.m[3]*ly0 + xf.offset[1];
            return [[px, py], [px - 80, py]];
        })()`,
        true,
    );
    const pts = pts0 && (await Promise.all([vp(A, pts0[0][0], pts0[0][1]), vp(A, pts0[1][0], pts0[1][1])]));
    if (!pts) {
        ok('press on sheared stroke picks its layer', false, 'no stroke/xf to probe');
        ok('press at the un-sheared spot misses', false, 'no stroke/xf to probe');
    } else {
    const [[hx, hy], [mx, my]] = pts;
    await A.mouse('mousePressed', hx, hy, { button: 'left', clickCount: 1 });
    const hitStatus = await A.eval(`__lit.status`, true);
    await A.mouse('mouseReleased', hx, hy, { button: 'left', clickCount: 1 });
    ok('press on sheared stroke picks its layer', hitStatus === 'moving canvas', hitStatus);
    await A.mouse('mousePressed', mx, my, { button: 'left', clickCount: 1 });
    const missStatus = await A.eval(`__lit.status`, true);
    await A.mouse('mouseReleased', mx, my, { button: 'left', clickCount: 1 });
    ok('press at the un-sheared spot misses', missStatus === 'moving caps', missStatus);
    }

    // ── persistence ──
    // `dirty()` debounces 400ms, `flush()` forces the doc write now.
    await A.eval(`(async () => { __lit.doc.flush(); await __lit.saveWs(); })()`, true);
    await A.waitForIdle(); // every issued save reached IndexedDB
    await A.eval(`location.reload()`, true);
    await A.waitFor(`!window.__lit`, { timeout: 10000, label: 'old page unloaded' }).catch(() => {});
    await A.waitForApp();
    await A.waitForPage('xf-e2e');
    const back = await A.eval(
        `(() => { const c = __lit.doc.cards().find(c => c.id === ${JSON.stringify(cardId)}); return { card: c.m, layer: __lit.doc.layerXf('canvas').m }; })()`,
        true,
    );
    ok('card matrix survives save/reload', !!back?.card && back.card.length === 4, JSON.stringify(back));
    ok('layer matrix survives save/reload', !!back?.layer && back.layer.length === 4, JSON.stringify(back));
} finally {
    await A.close().catch(() => {});
    closeVite();
}
fails = results.filter((l) => l.startsWith('FAIL')).length;
console.log(fails ? `\n${fails} failed` : '\nall green');
process.exit(fails ? 1 : 0);
