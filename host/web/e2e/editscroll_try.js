// Repro for the edit-entry viewport jump + dead scroll:
//   1. dblclick a code card deep in the `factory` paged memo → edit mode.
//      The prose↔editor swaps and the cardbar landing change heights,
//      `reflowContainers` restacks the flow, and the card used to slide
//      pages away. The camera now compensates so it stays put.
//   2. Wheel over a card in edit mode. The events land on `.cards`,
//      which had no wheel handler (the canvas sibling had it). It must
//      pan the plane like everywhere else.
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const cardRect = (id) =>
    ev(`(() => { const el = document.querySelector('[data-card-id="${id}"]');
        if (!el) return null; const r = el.getBoundingClientRect();
        return { left: r.left, top: r.top, w: r.width, h: r.height }; })()`);
// Relayout done = the card's rect holds still across a few frames (RO →
// reflow rAF → Svelte flush). Resolves the settled rect.
const stableRect = async (id, timeout = 8000) => {
    const key = (r) => (r ? [r.left, r.top, r.w, r.h].map(Math.round).join() : null);
    const t0 = Date.now();
    let last = await cardRect(id);
    while (Date.now() - t0 < timeout) {
        await d.frames(3);
        const now = await cardRect(id);
        if (now && key(now) === key(last)) return now;
        last = now;
    }
    return last;
};

try {
    await d.boot(BASE);
    await d.openPage('factory', { listed: true });
    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 4`, { timeout: 30000 });
    // the ¶paged flow restacks after mount, let it come to rest
    await stableRect(await ev(`__lit.cards.filter((c) => c.kind === 'code').sort((a, b) => b.y - a.y)[0].id`));

    // The deepest code card, everything above it can drift on the swap.
    const card = await ev(`(() => {
        const k = __lit.cards.filter((c) => c.kind === 'code').sort((a, b) => b.y - a.y)[0];
        return { id: k.id, x: k.x, y: k.y, w: k.w };
    })()`);
    check('found a deep code card', !!card, JSON.stringify(card));

    // Put it at viewport center, then dblclick into it.
    await ev(`__lit.centerOn(${card.x + card.w / 2}, ${card.y + 40})`);
    const before = await stableRect(card.id);
    check('card on screen before edit', !!before, JSON.stringify(before));
    const pre = await ev(`(() => ({
        cardY: __lit.cards.find((c) => c.id === '${card.id}')?.y,
        pan: __lit.pan, zoom: __lit.zoom,
    }))()`);
    console.log('   ', 'before:', JSON.stringify(pre));
    const cx = before.left + before.w / 2;
    const cy = before.top + 60; // inside the card, below its top edge

    await d.click(cx, cy);
    await d.mouse('mousePressed', cx, cy, { clickCount: 2 });
    await d.mouse('mouseReleased', cx, cy, { clickCount: 2 });

    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 5000, label: 'edit mode' });
    // RO → reflow rAF → Svelte flush: wait for the relayout to come to rest
    await stableRect(card.id);

    const state = await ev(`(() => ({
        cardY: __lit.cards.find((c) => c.id === '${card.id}')?.y,
        pan: __lit.pan, zoom: __lit.zoom, pin: __lit.pinCard,
    }))()`);
    console.log('   ', 'card.id:', card.id, JSON.stringify(state));
    const after = await cardRect(card.id);
    const drift = after ? Math.hypot(after.left - before.left, after.top - before.top) : Infinity;
    check('card stays put through the edit-entry relayout', drift < 40, `drift ${Math.round(drift)}px`);

    // Wheel over the card itself, must pan the plane, not die on it.
    const p0 = await cardRect(card.id);
    await d.send('Input.dispatchMouseEvent', {
        type: 'mouseWheel',
        x: p0.left + p0.w / 2,
        y: p0.top + 40,
        deltaX: 0,
        deltaY: 240,
    });
    const p1 = await settled(async () => await cardRect(card.id), (p1) => p1 && Math.abs(p1.top - p0.top) > 100);
    check(
        'wheel over a card pans the page in edit mode',
        p1 && Math.abs(p1.top - p0.top) > 100,
        p1 ? `moved ${Math.round(p1.top - p0.top)}px` : 'no rect',
    );

    // Leaving edit runs the same relayout in reverse, the card should
    // still be held in place (the pin tail covers the exit swap).
    const cy2 = await ev(`__lit.cards.find((c) => c.id === '${card.id}').y`);
    await ev(`__lit.centerOn(${card.x + card.w / 2}, ${cy2 + 40})`);
    const out0 = await stableRect(card.id);
    // Esc unwinds outermost-first: a focused editor takes the first press
    // (blur), the next one leaves edit mode
    if (await ev(`!!document.activeElement?.closest('.cm-editor')`)) {
        await d.key('Escape');
        await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { timeout: 5000, label: 'editor blurred' });
    }
    await d.key('Escape');
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 5000, label: 'draw mode' });
    const out1 = await stableRect(card.id);
    const exitDrift = out1 && out0 ? Math.hypot(out1.left - out0.left, out1.top - out0.top) : Infinity;
    check('card stays put through the edit-exit relayout', exitDrift < 40, `drift ${Math.round(exitDrift)}px`);
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
