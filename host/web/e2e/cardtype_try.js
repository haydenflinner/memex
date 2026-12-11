// Card-type dropdown + audio occlusion regression:
//   1. The kind control in the edit-mode cardbar is a <select>
//      dropdown (it used to be a cycle button).
//   2. Switching a card to 'audio' mounts an `inset:0` .audioframe
//      that used to paint over the cardbar. Chrome grayed out and
//      unclickable. elementFromPoint must now hit the bar controls.
//   3. Changing away from audio and deleting the card still work.
//   4. dblclick on empty space inside a container in edit mode opens
//      the double-click menu; its first row (code) plants
//      a new card in the flow (how you add a card to a book page).
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
// A wide window: factory is an A4 `¶paged` memo, and a window under
// about 0.7x the sheet width reads it as a column (app.phone.flow.narrow),
// which hides the container this script edits.
const d = await Driver.launch({ args: ['--window-size=1400,1000'] });
const ev = (e) => d.eval(e, true);
// Center point + topmost element at it, for any element query.
const hitTest = (expr) =>
    ev(`(() => {
        const el = (${expr});
        if (!el) return null;
        const r = el.getBoundingClientRect();
        // tall cards overhang the (small) headless viewport, aim at the
        // middle of the part that is actually on screen
        const top = Math.max(r.top, 0), bottom = Math.min(r.bottom, innerHeight);
        const left = Math.max(r.left, 0), right = Math.min(r.right, innerWidth);
        const cx = (left + right) / 2, cy = (top + bottom) / 2;
        const at = document.elementFromPoint(cx, cy);
        return {
            center: [cx, cy],
            hit: at ? at.className || at.tagName : 'nothing',
            hitIsEl: at === el,
        };
    })()`);
// The factory page's ¶paged flow restacks for a while after mount. Wait
// until a rect holds still across two frame pairs.
const stableRect = async (expr, timeout = 8000) => {
    const rect = () => ev(`(() => { const r = (${expr})?.getBoundingClientRect(); return r ? [r.left, r.top, r.width, r.height].map(Math.round).join() : null; })()`);
    const t0 = Date.now();
    let last = await rect();
    while (Date.now() - t0 < timeout) {
        await d.frames(2);
        const now = await rect();
        if (now && now === last) return now;
        last = now;
    }
    return last;
};

try {
    await d.boot(BASE);
    await d.openPage('factory', { listed: true });
    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 4`, { timeout: 30000 });
    await stableRect(`document.querySelector('.card.container') ?? document.querySelector('.card')`);

    const card = await ev(`(() => {
        const k = __lit.cards.filter((c) => c.kind === 'code').sort((a, b) => b.y - a.y)[0];
        return { id: k.id, x: k.x, y: k.y, w: k.w };
    })()`);
    check('found a code card', !!card, JSON.stringify(card));
    await ev(`__lit.centerOn(${card.x + card.w / 2}, ${card.y + 60})`);
    await stableRect(`document.querySelector('[data-card-id="${card.id}"]')`);

    // Dblclick into edit mode.
    const sel = `[data-card-id="${card.id}"]`;
    const hit = await hitTest(`document.querySelector('${sel}')`);
    await d.click(hit.center[0], hit.center[1]);
    await d.frames(2); // the first click's focus/relayout renders before the pair completes
    await d.mouse('mousePressed', hit.center[0], hit.center[1], { clickCount: 2 });
    await d.mouse('mouseReleased', hit.center[0], hit.center[1], { clickCount: 2 });
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 5000, label: 'edit mode' });
    await d.holds(`!!document.querySelector('${sel} .cardbar select.kindsel')`, { timeout: 5000 });
    await stableRect(`document.querySelector('${sel} .cardbar')`);

    // 1, the kind control is a dropdown with the full kind list.
    const kindInfo = await ev(`(() => {
        const s = document.querySelector('${sel} .cardbar select.kindsel');
        if (!s) return null;
        return { value: s.value, options: [...s.options].map((o) => o.value) };
    })()`);
    check('kind control is a <select>', !!kindInfo, 'no .kindsel in the cardbar');
    check(
        'dropdown lists the card kinds',
        kindInfo?.options?.join() ===
            'code,cpp,repl,shell,python,bot,chat,prose,markdown,data,sheet,chart,widget,container,sprite,audio,video,image,flip,portal,level,game,sim,world,fight',
        JSON.stringify(kindInfo?.options),
    );
    check('select shows the card kind', kindInfo?.value === 'code', JSON.stringify(kindInfo));

    // 2, switch to audio through the dropdown's change handler.
    await ev(`(() => {
        const s = document.querySelector('${sel} .cardbar select.kindsel');
        s.value = 'audio';
        s.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await d.waitFor(
        `__lit.cards.find((c) => c.id === '${card.id}')?.kind === 'audio'`,
        { timeout: 5000, label: 'kind → audio' },
    );
    await d.holds(`!!document.querySelector('${sel} .audioframe')`, { timeout: 5000 });
    await stableRect(`document.querySelector('${sel} .cardbar')`);

    // The frame covers the card, the bar must still win hit-testing.
    const selHit = await hitTest(`document.querySelector('${sel} .cardbar select.kindsel')`);
    check('kind dropdown clickable over the audioframe', selHit?.hitIsEl, JSON.stringify(selHit));
    const delHit = await hitTest(
        `[...document.querySelectorAll('${sel} .cardbar .barbtn')].find((b) => b.textContent === '✕')`,
    );
    check('delete button clickable over the audioframe', delHit?.hitIsEl, JSON.stringify(delHit));
    const gripHit = await hitTest(`document.querySelector('${sel} .cardbar .grip')`);
    check('drag grip clickable over the audioframe', gripHit?.hitIsEl, JSON.stringify(gripHit));

    // 3, change away from audio through the dropdown.
    await ev(`(() => {
        const s = document.querySelector('${sel} .cardbar select.kindsel');
        s.value = 'data';
        s.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await d.waitFor(
        `__lit.cards.find((c) => c.id === '${card.id}')?.kind === 'data'`,
        { timeout: 5000, label: 'kind → data' },
    );

    // Back to audio, then a real click on ✕ must delete the card.
    await ev(`(() => {
        const s = document.querySelector('${sel} .cardbar select.kindsel');
        s.value = 'audio';
        s.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await d.waitFor(
        `__lit.cards.find((c) => c.id === '${card.id}')?.kind === 'audio'`,
        { timeout: 5000, label: 'kind → audio again' },
    );
    await d.holds(`!!document.querySelector('${sel} .audioframe')`, { timeout: 5000 });
    await stableRect(`document.querySelector('${sel} .cardbar')`);

    // `+` on the audio card plants a code card right under it, the
    // page's packed kid DOM leaves no clickable empty space, so this
    // button is the real "add a card here" affordance.
    const plus = await hitTest(
        `[...document.querySelectorAll('${sel} .cardbar .barbtn')].find((b) => b.textContent === '+')`,
    );
    check('+ button clickable over the audioframe', plus?.hitIsEl, JSON.stringify(plus));
    const beforePlus = await ev(`__lit.cards.map((c) => c.id)`);
    await d.click(plus.center[0], plus.center[1]);
    await d.holds(`__lit.cards.length > ${beforePlus.length}`, { timeout: 5000 });
    const grown = await ev(`(() => {
        const prev = new Set(${JSON.stringify(beforePlus)});
        const ct = __lit.cards.find((c) => c.kind === 'container');
        return __lit.cards.filter((c) => !prev.has(c.id)).map((c) => ({
            kind: c.kind,
            inside: ct && c.x >= ct.x - 2 && c.x <= ct.x + ct.w && c.y >= ct.y - 2 && c.y <= ct.y + ct.h,
        }));
    })()`);
    check(
        '+ on an audio card plants a code card in the flow',
        grown.length === 1 && grown[0]?.kind === 'code' && grown[0]?.inside,
        JSON.stringify(grown),
    );

    const del = await hitTest(
        `[...document.querySelectorAll('${sel} .cardbar .barbtn')].find((b) => b.textContent === '✕')`,
    );
    await d.click(del.center[0], del.center[1]);
    const gone = await settled(async () => await ev(`!__lit.cards.some((c) => c.id === '${card.id}')`), (gone) => gone);
    check('✕ deletes an audio card', gone, 'card still present');

    // 4, dblclick empty space inside a container → the menu → a new
    // card in the flow.
    // (The cursor tool is the gate for new-card dblclicks.)
    await ev(`__lit.tool = 'cursor'`);
    await stableRect(`document.querySelector('.card.container')`); // the flow restacks after the delete
    const spot = await ev(`(() => {
        const ctEl = document.querySelector('.card.container');
        if (!ctEl) return null;
        const ct = __lit.cards.find((c) => c.id === ctEl.dataset.cardId);
        const r = ctEl.getBoundingClientRect();
        // Kid DOM rects can be taller than card.h, find a point inside
        // the container rect that no kid's DOM box covers.
        const kids = [...document.querySelectorAll('.card:not(.container)')]
            .map((el) => el.getBoundingClientRect());
        const free = (x, y) =>
            x >= r.left && x <= r.right && y >= r.top && y <= r.bottom &&
            !kids.some((k) => x >= k.left && x <= k.right && y >= k.top && y <= k.bottom);
        // Candidate points: the frame's own edges and just past every
        // kid's edges — the flow's slack lives in those seams.
        const xs = [r.left + 8, r.right - 8];
        const ys = [r.top + 8, r.bottom - 8];
        for (const k of kids) {
            xs.push(k.right + 4);
            ys.push(k.bottom + 4);
        }
        for (const y of ys)
            for (const x of xs)
                if (free(x, y)) return { ct: ct.id, px: x, py: y };
        return null;
    })()`);
    check('found an empty container spot', !!spot, 'no container');
    const ids0 = await ev(`__lit.cards.map((c) => c.id)`);
    if (spot) {
        // Kid cards' DOM can be taller than their state rect, a real
        // click there focuses the kid. Dispatch dblclick straight at the
        // canvas: this exercises cardAtClient → container → newCardAt.
        await ev(`(() => {
            const cv = document.querySelector('.canvas-wrap canvas');
            cv.dispatchEvent(new MouseEvent('dblclick',
                { clientX: ${spot.px}, clientY: ${spot.py}, bubbles: true }));
        })()`);
        // The double-click menu opens at the point; ⏎ takes its first row.
        await d.waitFor(`!!document.querySelector('.heremenu .cmdq')`, { timeout: 5000, label: 'the dblclick menu' });
        check('dblclick opens the menu with code first',
            (await ev(`document.querySelector('.heremenu .cmdrow')?.dataset.kind`)) === 'code');
        await d.key('Enter');
        await d.holds(`__lit.cards.length > ${ids0.length}`, { timeout: 5000 });
        const fresh = await ev(`(() => {
            const prev = new Set(${JSON.stringify(ids0)});
            return __lit.cards.filter((c) => !prev.has(c.id)).map((c) => c.kind);
        })()`);
        check('dblclick in container empty space plants a card', fresh.length === 1,
            `${fresh.length} new cards`);
        check('the planted card is a code card', fresh[0] === 'code', `kind ${fresh[0]}`);
    }
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
