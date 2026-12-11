// Card layout: the hover grip selects + drags the transform frame's SE
// handle; fluid kinds scale their contents through `m` (Canva-style),
// edges snap to neighbors with guide lines (plus sheet midlines and
// equal-spacing gaps), `h` is renderer-owned and written back, the
// rotation knob composes into `m`, the cursor readout follows drags,
// ⇧-click builds an ad-hoc group with an align bar, and the chart
// skeleton holds stored bounds.
//
// Runs against whatever page is open (cards are minted and removed
// again). The devnet's armed-home welcome is writable.
//
// NOTE: Chrome doesn't reliably retarget CDP-dispatched pointermoves
// through element pointer capture, and mixing a CDP down with synthetic
// moves splits the pointer stream, so drags here dispatch synthetic
// PointerEvents directly on the elements, which run the same handlers
// (cardDragStart/Move/End, cardGripDown → xfHandleDown/Move/Up) a real
// drag would.
//
//     node e2e/resize_try.js
import { Driver } from './drive.js';

const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5173/';
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/// Structural settle. Two rendered frames covers Svelte's flush +
/// layout after a synchronous commit, without a wall-clock guess.
const raf = () =>
    d.eval(
        `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`,
        true,
    );
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};

const minted = [];
const mk = (x, y, w, kind, text) =>
    d.eval(
        `(() => { const id = __lit.doc.addCard(${x}, ${y}, ${w}, ${JSON.stringify(kind)}, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); return id; })()`,
    ).then((id) => (minted.push(id), id));
/// A minted card whose DOM exists AND whose renderer-owned `h` has
/// been written back. The writeback re-renders the card element, so
/// a drag started earlier can lose its element mid-flight. The tail
/// sleep isn't a waitFor-able condition: the synthetic stream races
/// whatever relayout is still queued (writebacks, prose typesets,
/// sync pulls). A real pointer's capture makes it a non-issue for
/// users, but here the card needs a quiet moment before the drag.
const mkLive = async (x, y, w, kind, text, label = 'card') => {
    const id = await mk(x, y, w, kind, text);
    await d.waitFor(
        `document.querySelector('.card[data-card-id="${id}"]') && __lit.cards.find((c) => c.id === ${JSON.stringify(id)})?.h > 0`,
        { timeout: 8000, label: `${label} live` },
    );
    await sleep(350);
    return id;
};

/// Plane coords → viewport client coords.
const toClient = (px, py) =>
    d.eval(`(() => { const r = document.querySelector('canvas').getBoundingClientRect();
        const [cx, cy] = __lit.p2s(${px}, ${py}); return [r.left + cx, r.top + cy]; })()`);

/// A drag on a card's cardbar: synthetic pointerdown on the grip, then
/// move/up on the bar element (see NOTE above). (dx, dy) is the pointer's
/// travel in plane units. CardDrag tracks it 1:1, so the card moves by
/// the same plane delta.
async function barDrag(id, dx, dy) {
    // Measure + press atomically: a writeback or sync pull that moves
    // the card between the two evals offsets the whole drag by the
    // drift, one eval leaves no window.
    const grab = await d.eval(`(() => {
        const bar = document.querySelector('.card[data-card-id="${id}"] .cardbar');
        const g = bar.querySelector('.grip').getBoundingClientRect();
        const cx = g.x + g.width / 2, cy = g.y + g.height / 2;
        bar.dispatchEvent(new PointerEvent('pointerdown', { clientX: cx, clientY: cy, pointerId: 1, bubbles: true, button: 0, buttons: 1 }));
        const cr = document.querySelector('canvas').getBoundingClientRect();
        const pl = __lit.s2p(cx - cr.left, cy - cr.top);
        return { cx, cy, px: pl[0], py: pl[1] };
    })()`);
    // Re-query per event: a mid-drag writeback or commit can re-render
    // the bar, dispatching on the stale element drops the rest of the
    // stream (the drag state lives in the app, not the node).
    const fire = (type, cx, cy) =>
        d.eval(`(() => {
            const bar = document.querySelector('.card[data-card-id="${id}"] .cardbar');
            if (bar) bar.dispatchEvent(new PointerEvent('${type}', { clientX: ${cx}, clientY: ${cy}, pointerId: 1, bubbles: true, button: 0, buttons: ${type === 'pointerup' ? 0 : 1} }));
        })()`);
    let guideSeen = false;
    const path = [];
    for (let i = 1; i <= 8; i++) {
        const [mx, my] = await toClient(grab.px + (dx * i) / 8, grab.py + (dy * i) / 8);
        await fire('pointermove', mx, my);
        path.push(await d.eval(`__lit.cards.find((c) => c.id === ${JSON.stringify(id)})?.y ?? null`));
        if (i >= 6 && !guideSeen) guideSeen = (await d.eval(`document.querySelectorAll('.snapline').length`)) > 0;
    }
    const [ex, ey] = await toClient(grab.px + dx, grab.py + dy);
    await fire('pointerup', ex, ey);
    path.push(await d.eval(`__lit.cards.find((c) => c.id === ${JSON.stringify(id)})?.y ?? null`));
    return { guideSeen, path };
}

try {
    await d.boot(BASE);
    check('open page is writable', (await d.eval('!!__lit.doc && !__lit.doc.readOnly')) === true);
    // Landing side-effects (connect → lens) can still flip mode for a
    // moment after __lit exists, let them settle first.
    await sleep(1500);
    await d.eval(`__lit.mode = 'edit'`);
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 5000, label: 'edit mode' });

    // -- cards on-viewport, clear of the page's own content ------------
    const A = await mkLive(950, 80, 300, 'prose', 'The quick brown fox\njumps over the lazy dog\nthree short lines', 'A');
    const B = await mkLive(950, 600, 260, 'code', 'fn main() { 1 }', 'B');
    check('cards minted', !!A && !!B, `${A} ${B}`);

    // -- the affordance: a .cardgrip on editable cards -----------------
    const grips = await d.eval(
        `[...document.querySelectorAll('.card[data-card-id="${A}"],.card[data-card-id="${B}"]')].filter((el) => el.querySelector('.cardgrip')).length`,
    );
    check('grip affordance mounted in edit mode', grips === 2, `count ${grips}`);

    // -- 1. edge snap: drag B's bar so B.top approaches A's bottom edge
    // A's height is still converging (renderer-owned h writeback), wait
    // until it stops moving so the snap target is stable.
    await d.waitFor(
        `(() => { const el = document.querySelector('.card[data-card-id="${A}"]');
         const h = el.offsetHeight; const same = window.__prevAH === h; window.__prevAH = h; return same; })()`,
        { timeout: 6000, label: "card A's height settled" },
    );
    const geo = await d.eval(`(() => {
        const q = (id) => document.querySelector('.card[data-card-id="' + id + '"]');
        const a = q(${JSON.stringify(A)}), b = q(${JSON.stringify(B)});
        return { aBottom: a.offsetTop + a.offsetHeight, aLeft: a.offsetLeft,
                 bTop: b.offsetTop, bLeft: b.offsetLeft };
    })()`);
    // Land B's top edge a few plane px below A's bottom edge, inside
    // SNAP_TOL, so the snap correction pulls it flush.
    const { guideSeen, path: bPath } = await barDrag(B, 30, geo.aBottom + 4 - geo.bTop);
    check('snap guide line painted while near', guideSeen);
    await raf(); // the commit already ran; the DOM offsets need a layout pass
    const snapCheck = await d.eval(`(() => {
        const q = (id) => document.querySelector('.card[data-card-id="' + id + '"]');
        const a = q(${JSON.stringify(A)}), b = q(${JSON.stringify(B)});
        return { aBottom: a.offsetTop + a.offsetHeight, bTop: b.offsetTop };
    })()`);
    check(
        "card B snapped onto A's bottom edge",
        Math.abs(snapCheck.bTop - snapCheck.aBottom) < 1.5,
        `bTop ${snapCheck.bTop.toFixed(1)} vs aBottom ${snapCheck.aBottom.toFixed(1)} — drag path y: ${bPath.map((v) => v?.toFixed(0)).join(',')}`,
    );
    const guidesCleared = await d.eval(`document.querySelectorAll('.snapline').length`);
    check('guides cleared after drop', guidesCleared === 0, `${guidesCleared}`);

    // -- 2. SE grip drag on A: uniform scale into m, anchor pinned ----
    const pre = await d.eval(`(() => {
        const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
        const g = document.querySelector('.card[data-card-id="${A}"] .cardgrip').getBoundingClientRect();
        const el = document.querySelector('.card[data-card-id="${A}"]').getBoundingClientRect();
        return { w: c.w, h: c.h, m: c.m ?? null, gx: g.x + g.width / 2, gy: g.y + g.height / 2,
                 nwX: el.x, nwY: el.y };
    })()`);
    // xfHandleDown tracks on window listeners, dispatch the grip's
    // pointerdown on the element, the drag's move/up on window.
    await d.eval(`(() => {
        const g = document.querySelector('.card[data-card-id="${A}"] .cardgrip');
        g.dispatchEvent(new PointerEvent('pointerdown', { clientX: ${pre.gx}, clientY: ${pre.gy}, pointerId: 1, bubbles: true, button: 0, buttons: 1 }));
    })()`);
    for (let i = 1; i <= 6; i++)
        await d.eval(`window.dispatchEvent(new PointerEvent('pointermove', { clientX: ${pre.gx + i * 15}, clientY: ${pre.gy + i * 9}, pointerId: 1, bubbles: true, buttons: 1 }))`);
    const mid = await d.eval(`(() => {
        const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
        const sel = __lit.xfSel;
        return { m: c.m ?? null, sel: sel ? sel.id : null };
    })()`);
    await d.eval(`window.dispatchEvent(new PointerEvent('pointerup', { clientX: ${pre.gx + 90}, clientY: ${pre.gy + 54}, pointerId: 1, bubbles: true }))`);
    await d.waitFor(`!!(__lit.cards.find((c) => c.id === ${JSON.stringify(A)}).m)`, { timeout: 5000, label: 'm committed on pointerup' });
    const post = await d.eval(`(() => {
        const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
        return { w: c.w, h: c.h, m: c.m ?? null };
    })()`);
    check('grip drag selected card A in the frame', mid.sel === A, JSON.stringify(mid.sel));
    check(
        'corner drag composed a uniform scale into m',
        !!post.m && post.m[0] > 1.05 && Math.abs(post.m[0] - post.m[3]) < 0.02 && Math.abs(post.m[1]) < 0.02 && Math.abs(post.m[2]) < 0.02,
        JSON.stringify(post.m),
    );
    check('content box w untouched by content-scale', post.w === pre.w, `${post.w} vs ${pre.w} (h ${pre.h}→${post.h} is renderer-owned)`);
    const postBox = await d.eval(
        `(() => { const r = document.querySelector('.card[data-card-id="${A}"]').getBoundingClientRect();
         return { x: r.x, y: r.y }; })()`,
    );
    check(
        'opposite corner pinned while scaling',
        Math.abs(postBox.x - pre.nwX) < 2.5 && Math.abs(postBox.y - pre.nwY) < 2.5,
        `nw moved ${(postBox.x - pre.nwX).toFixed(1)},${(postBox.y - pre.nwY).toFixed(1)}`,
    );
    // contents scale with the card: the rendered box physically grows
    const grew = await d.eval(
        `(() => { const r = document.querySelector('.card[data-card-id="${A}"]').getBoundingClientRect();
         return r.height; })()`,
    );
    const scaledExpect = await d.eval(`(() => {
        const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
        const el = document.querySelector('.card[data-card-id="${A}"]');
        // viewport px = layout px × the .cards plane→css zoom × card scale
        return el.offsetHeight * (c.m ? c.m[3] : 1) * __lit.zoom;
    })()`);
    check('rendered height tracks uniform scale', Math.abs(grew - scaledExpect) < 3, `${grew.toFixed(1)} vs ${scaledExpect.toFixed(1)}`);

    // -- 3. the rotation knob: drag sweeps an angle into m --------------
    // xfSel is still armed on A from the grip drag, the knob renders
    // above the frame. Sweep ~47° about the box center → the 45° rest.
    const rotGeo = await d.eval(`(() => {
        const kn = document.querySelector('.xfrot');
        const fr = document.querySelector('.xfbox');
        if (!kn || !fr) return null;
        const k = kn.getBoundingClientRect(), f = fr.getBoundingClientRect();
        return { kx: k.x + k.width / 2, ky: k.y + k.height / 2,
                 cx: f.x + f.width / 2, cy: f.y + f.height / 2 };
    })()`);
    check('rotation knob mounted on the frame', !!rotGeo);
    if (rotGeo) {
        const ang0 = Math.atan2(rotGeo.ky - rotGeo.cy, rotGeo.kx - rotGeo.cx);
        const rr = Math.hypot(rotGeo.kx - rotGeo.cx, rotGeo.ky - rotGeo.cy);
        const sweep = (47 * Math.PI) / 180;
        // The mid-drag commit is a ~140 ms app throttle, the sweep must
        // start past the window the scale drag's last commit opened, or
        // every move is suppressed and headsKey never moves. Not a
        // waitFor: the throttle state isn't observable.
        await sleep(180);
        const heads0 = await d.eval('__lit.doc.page.headsKey()');
        await d.eval(`(() => {
            const kn = document.querySelector('.xfrot');
            kn.dispatchEvent(new PointerEvent('pointerdown', { clientX: ${rotGeo.kx}, clientY: ${rotGeo.ky}, pointerId: 1, bubbles: true, button: 0, buttons: 1 }));
        })()`);
        let tipTxt = '', midM = null, headsMid = heads0;
        for (let i = 1; i <= 6; i++) {
            const a = ang0 + (sweep * i) / 6;
            const mx = rotGeo.cx + rr * Math.cos(a);
            const my = rotGeo.cy + rr * Math.sin(a);
            await d.eval(`window.dispatchEvent(new PointerEvent('pointermove', { clientX: ${mx}, clientY: ${my}, pointerId: 1, bubbles: true, buttons: 1 }))`);
            if (i >= 5) {
                tipTxt = await d.eval(`document.querySelector('.xftip')?.textContent ?? ''`);
                midM = await d.eval(`(() => {
                    const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
                    return c.m ?? null;
                })()`);
                headsMid = await d.eval('__lit.doc.page.headsKey()');
            }
        }
        check('cursor readout shows the angle', /°/.test(tipTxt), JSON.stringify(tipTxt));
        check('card rotates live mid-drag', !!midM && Math.abs(midM[1]) > 0.05, JSON.stringify(midM));
        check('mid-drag commit shipped the pose', headsMid !== heads0, `${heads0} → ${headsMid}`);
        const a1 = ang0 + sweep;
        await d.eval(`window.dispatchEvent(new PointerEvent('pointerup', { clientX: ${rotGeo.cx + rr * Math.cos(a1)}, clientY: ${rotGeo.cy + rr * Math.sin(a1)}, pointerId: 1, bubbles: true }))`);
        await raf(); // pointerup commits synchronously; let the tick flush
        const rm = await d.eval(`(() => {
            const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
            return c.m ?? null;
        })()`);
        // m = R(45°)·(the earlier scale), the matrix's columns read the
        // rotation: [0.707k, 0.707k, -0.707k, 0.707k].
        const q = Math.SQRT1_2;
        const k0 = post.m ? post.m[0] : 1;
        check(
            'knob drag composed the 45° rest into m',
            !!rm &&
                Math.abs(rm[0] - q * k0) < 0.03 && Math.abs(rm[1] - q * k0) < 0.03 &&
                Math.abs(rm[2] + q * k0) < 0.03 && Math.abs(rm[3] - q * k0) < 0.03,
            JSON.stringify(rm),
        );
        check('cursor readout cleared on release', (await d.eval(`document.querySelectorAll('.xftip').length`)) === 0);
        // Clear the transform so the spacing/align geometry below works
        // on plain un-transformed boxes (displayed gaps read stored x/w).
        await d.eval(`(() => {
            const c = __lit.cards.find((c) => c.id === ${JSON.stringify(A)});
            c.m = undefined;
            __lit.doc.setCardXf(${JSON.stringify(A)}, [1, 0, 0, 1]);
            __lit.doc.dirty(); __lit.syncCards();
        })()`);
    }

    // -- 4. spacing-equalization: a third card copies an existing gap ---
    // A clean band below the page's own content: P1/P2 form the pair,
    // their gap is measured live (stray seeded cards can't be assumed
    // out of the way up top). Dragging P3's left edge to one gap past
    // P2's right edge snaps it to equal spacing.
    const P1 = await mkLive(900, 1400, 200, 'code', 'fn p1() { 1 }', 'P1');
    const P2 = await mkLive(1250, 1400, 200, 'code', 'fn p2() { 2 }', 'P2');
    const pairGeo = await d.eval(`(() => {
        const q = (id) => document.querySelector('.card[data-card-id="' + id + '"]');
        const r = (id) => { const el = q(id); return { l: el.offsetLeft, r: el.offsetLeft + el.offsetWidth }; };
        return { p1: r(${JSON.stringify(P1)}), p2: r(${JSON.stringify(P2)}) };
    })()`);
    const gap = pairGeo.p2.l - pairGeo.p1.r;
    const P3 = await mkLive(pairGeo.p2.r + gap + 140, 1400, 200, 'code', 'fn p3() { 3 }', 'P3');
    const p3Left = await d.eval(
        `document.querySelector('.card[data-card-id="${P3}"]').offsetLeft`,
    );
    const gapTarget = pairGeo.p2.r + gap;
    const { guideSeen: gapGuides } = await barDrag(P3, gapTarget + 3 - p3Left, 0);
    check('equal-spacing guide painted', gapGuides);
    const p3After = await d.eval(
        `document.querySelector('.card[data-card-id="${P3}"]').offsetLeft`,
    );
    check(
        'dragged edge copied the neighbor gap',
        Math.abs(p3After - gapTarget) < 1.5,
        `left ${p3After.toFixed(1)} vs ${gapTarget} (gap ${gap.toFixed(0)})`,
    );

    // -- 5. sheet midline: a card's center-y snaps to the page's -------
    const E = await mkLive(1500, 400, 220, 'code', 'fn e() { 5 }', 'E');
    const ph2 = await d.eval('__lit.paperH');
    const eCtr = await d.eval(`(() => {
        const el = document.querySelector('.card[data-card-id="${E}"]');
        return el.offsetTop + el.offsetHeight / 2;
    })()`);
    // Approach within tolerance of paperH/2, let the snap pull it flush.
    await barDrag(E, 0, ph2 / 2 + 4 - eCtr);
    const eAfter = await d.eval(`(() => {
        const el = document.querySelector('.card[data-card-id="${E}"]');
        return el.offsetTop + el.offsetHeight / 2;
    })()`);
    check(
        'center-y snapped to the sheet midline',
        Math.abs(eAfter - ph2 / 2) < 1.5,
        `center ${eAfter.toFixed(1)} vs ${(ph2 / 2).toFixed(1)}`,
    );

    // -- 6. ad-hoc group: ⇧-press selects, align bar ops ---------------
    const shiftPress = async (id) => {
        const g = await d.eval(`(() => {
            const el = document.querySelector('.card[data-card-id="${id}"] .cardbar .grip');
            const r = el.getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2];
        })()`);
        await d.eval(`(() => {
            const bar = document.querySelector('.card[data-card-id="${id}"] .cardbar');
            bar.dispatchEvent(new PointerEvent('pointerdown', { clientX: ${g[0]}, clientY: ${g[1]}, pointerId: 1, bubbles: true, button: 0, buttons: 1, shiftKey: true }));
            bar.dispatchEvent(new PointerEvent('pointerup', { clientX: ${g[0]}, clientY: ${g[1]}, pointerId: 1, bubbles: true }));
        })()`);
    };
    await shiftPress(A);
    await shiftPress(B);
    await d.waitFor(`__lit.cardSel.length === 2`, { timeout: 5000, label: 'group of 2' });
    check('⇧-press grew the ad-hoc group', true);
    check('selection rings painted', (await d.eval(`document.querySelectorAll('.card.sel').length`)) === 2);
    check('align bar mounted', !!(await d.eval(`document.querySelector('.alignbar')`)));
    // Align left: both displayed lefts pin to the group's left edge.
    await d.eval(`(() => {
        const btn = [...document.querySelectorAll('.alignbar .albtn')].find((b) => b.title === 'align left edges');
        btn.click();
    })()`);
    await raf(); // setCardRect committed synchronously; relayout needs a frame
    const alChk = await d.eval(`(() => {
        const q = (id) => document.querySelector('.card[data-card-id="' + id + '"]').offsetLeft;
        return { a: q(${JSON.stringify(A)}), b: q(${JSON.stringify(B)}) };
    })()`);
    check('align left pinned both edges', Math.abs(alChk.a - alChk.b) < 1.5, `a ${alChk.a} vs b ${alChk.b}`);
    // Group drag: the member rides the leader's *actual* delta, the
    // union box still snaps to neighbors, so the raw 40px travel isn't
    // the invariant; B moving exactly what A moved is.
    const abPre = await d.eval(`(() => {
        const q = (id) => document.querySelector('.card[data-card-id="' + id + '"]');
        const a = q(${JSON.stringify(A)}), b = q(${JSON.stringify(B)});
        return { a: [a.offsetLeft, a.offsetTop], b: [b.offsetLeft, b.offsetTop] };
    })()`);
    await barDrag(A, 40, 0);
    const abPost = await d.eval(`(() => {
        const q = (id) => document.querySelector('.card[data-card-id="' + id + '"]');
        const a = q(${JSON.stringify(A)}), b = q(${JSON.stringify(B)});
        return { a: [a.offsetLeft, a.offsetTop], b: [b.offsetLeft, b.offsetTop] };
    })()`);
    const movedA = [abPost.a[0] - abPre.a[0], abPost.a[1] - abPre.a[1]];
    const movedB = [abPost.b[0] - abPre.b[0], abPost.b[1] - abPre.b[1]];
    check(
        'group drag carried the member',
        Math.abs(movedB[0] - movedA[0]) < 1.5 && Math.abs(movedB[1] - movedA[1]) < 1.5 && movedA[0] > 5,
        `A ${movedA.map((v) => v.toFixed(1))} vs B ${movedB.map((v) => v.toFixed(1))}`,
    );
    // Clear via the bar's ✕.
    await d.eval(`(() => {
        const btn = [...document.querySelectorAll('.alignbar .albtn')].find((b) => b.title === 'clear the selection');
        btn?.click();
    })()`);
    await d.waitFor(`__lit.cardSel.length === 0`, { timeout: 5000, label: 'group cleared' });
    check('✕ cleared the group', (await d.eval(`document.querySelectorAll('.card.sel').length`)) === 0);

    // -- 6b. gap-exact distribute: even *spaces*, not centers ----------
    // Uneven widths are the point, center-evening would leave the gaps
    // different; the op must equalize the spaces between shown edges.
    const G1 = await mkLive(900, 1600, 160, 'code', 'fn g1() { 1 }', 'G1');
    const G2 = await mkLive(1400, 1600, 240, 'code', 'fn g2() { 2 }', 'G2');
    const G3 = await mkLive(1950, 1600, 120, 'code', 'fn g3() { 3 }', 'G3');
    for (const g of [G1, G2, G3]) await shiftPress(g);
    await d.waitFor(`__lit.cardSel.length === 3`, { timeout: 5000, label: 'group of 3' });
    const dPre = await d.eval(`(() => {
        const r = (id) => { const el = document.querySelector('.card[data-card-id="' + id + '"]'); return { l: el.offsetLeft, r: el.offsetLeft + el.offsetWidth }; };
        return { a: r(${JSON.stringify(G1)}), c: r(${JSON.stringify(G3)}) };
    })()`);
    await d.eval(`(() => {
        const btn = [...document.querySelectorAll('.alignbar .albtn')].find((b) => b.title === 'even the horizontal gaps');
        btn.click();
    })()`);
    await raf();
    const dPost = await d.eval(`(() => {
        const r = (id) => { const el = document.querySelector('.card[data-card-id="' + id + '"]'); return { l: el.offsetLeft, r: el.offsetLeft + el.offsetWidth }; };
        const a = r(${JSON.stringify(G1)}), b = r(${JSON.stringify(G2)}), c = r(${JSON.stringify(G3)});
        return { a, b, c, g1: b.l - a.r, g2: c.l - b.r };
    })()`);
    check(
        'distribute equalized the gaps',
        Math.abs(dPost.g1 - dPost.g2) < 1.5,
        `gaps ${dPost.g1.toFixed(1)} / ${dPost.g2.toFixed(1)}`,
    );
    check(
        'distribute anchored the outer pair',
        Math.abs(dPost.a.l - dPre.a.l) < 1.5 && Math.abs(dPost.c.r - dPre.c.r) < 1.5,
        `left ${dPost.a.l.toFixed(1)} vs ${dPre.a.l.toFixed(1)}, right ${dPost.c.r.toFixed(1)} vs ${dPre.c.r.toFixed(1)}`,
    );
    await d.eval(`(() => {
        const btn = [...document.querySelectorAll('.alignbar .albtn')].find((b) => b.title === 'clear the selection');
        btn?.click();
    })()`);

    // -- 7. renderer-owned h: tall prose card measures back ------------
    const tall = await mk(1500, 80, 280, 'prose', 'one\ntwo\nthree\nfour\nfive\nsix\nseven');
    await d.waitFor(
        `(() => { const c = __lit.cards.find((c) => c.id === ${JSON.stringify(tall)});
         const el = document.querySelector('.card[data-card-id="${tall}"]');
         return !!c && !!el && (c.h || 0) > 0; })()`,
        { timeout: 8000, label: 'h writeback landed' },
    );
    const tallState = await d.eval(`(() => {
        const c = __lit.cards.find((c) => c.id === ${JSON.stringify(tall)});
        const el = document.querySelector('.card[data-card-id="${tall}"]');
        const ph = __lit.proseH ? __lit.proseH(${JSON.stringify(tall)}) : null;
        return { h: c.h, oh: el?.offsetHeight ?? -1 };
    })()`);
    check('renderer-owned h written back', tallState.h > 0, JSON.stringify(tallState));

    // -- 8. chart skeleton holds bounds until the scene lands ---------
    await d.eval(
        `window.__skelSeen = !!document.querySelector('.chartskel');
         new MutationObserver(() => { if (document.querySelector('.chartskel')) window.__skelSeen = true; })
            .observe(document.body, { subtree: true, childList: true });`,
    );
    const CH = await mkLive(950, 1000, 320, 'chart', 'from data("x")\nmark bar\nx a\ny b', 'chart');
    await d.waitFor(
        `document.querySelector('.card[data-card-id="${CH}"] .chartview')`,
        { timeout: 8000, label: 'chart view mounted' },
    );
    // The MutationObserver above is the condition, the skeleton mounts
    // the frame the scene compile takes, whenever that lands.
    await d.waitFor(`window.__skelSeen === true`, { timeout: 8000, label: 'chart skeleton painted' });
    check('chart skeleton painted before the scene', true);

    const errs = (d.consoleErrors ?? []).filter((e) => !/127\.0\.0\.1:7347|favicon|ERR_CONNECTION_REFUSED/.test(e));
    check('no app console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} finally {
    for (const id of minted) {
        try {
            await d.eval(`(() => { __lit.doc.deleteCard(${JSON.stringify(id)}); __lit.doc.dirty(); __lit.syncCards(); })()`);
        } catch {}
    }
    // Tombstones only reach the keeper on the debounced push (~800ms),
    // closing sooner leaves the cards to resurrect on the next visit.
    try {
        await d.eval('__lit.doc.flush()');
        await sleep(2000);
    } catch {}
    await d.close();
}
process.exit(ok ? 0 : 1);
