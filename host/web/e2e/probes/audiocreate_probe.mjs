// Probe: with an audio card on the page, dblclick empty container space
// in edit mode, is a card created? If not, what did cardAtClient hit?
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1500);
    await ev(`__lit.openPage('factory')`);
    await d.waitFor(`__lit.doc.name() === 'factory'`, { timeout: 15000 });
    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 4`, { timeout: 30000 });
    await sleep(1000);

    // Make an audio card on the page the way a user does it: edit mode
    // + kind dropdown on an existing card.
    const codeId = await ev(`__lit.cards.find((c) => c.kind === 'code').id`);
    await ev(`__lit.mode = 'edit'`);
    await sleep(300);
    await ev(`(() => {
        const s = document.querySelector('[data-card-id="${codeId}"] .cardbar select.kindsel');
        s.value = 'audio';
        s.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await sleep(400);
    console.log('audio card:', codeId, 'kind now:',
        await ev(`__lit.cards.find((c) => c.id === '${codeId}').kind`));

    // The audio card's DOM rect vs every other card's, is it oversized?
    const rects = await ev(`(() => [...document.querySelectorAll('.card')].map((el) => {
        const r = el.getBoundingClientRect();
        return { id: el.dataset.cardId.slice(0, 8), w: Math.round(r.width), h: Math.round(r.height),
                 top: Math.round(r.top), left: Math.round(r.left) };
    }))()`);
    console.log('card rects:', JSON.stringify(rects));

    // Find a container-interior point outside every non-container card rect.
    const spot = await ev(`(() => {
        const ctEl = document.querySelector('.card.container');
        if (!ctEl) return null;
        const r = ctEl.getBoundingClientRect();
        const kids = [...document.querySelectorAll('.card:not(.container)')]
            .map((el) => el.getBoundingClientRect());
        const free = (x, y) =>
            x >= r.left && x <= r.right && y >= r.top && y <= r.bottom &&
            !kids.some((k) => x >= k.left && x <= k.right && y >= k.top && y <= k.bottom);
        const xs = [r.left + 8, r.right - 8];
        const ys = [r.top + 8, r.bottom - 8];
        for (const k of kids) { xs.push(k.right + 4); ys.push(k.bottom + 4); }
        for (const y of ys) for (const x of xs) if (free(x, y)) return { x, y };
        return null;
    })()`);
    console.log('empty spot:', JSON.stringify(spot));

    if (spot) {
        console.log('cardAtClient at spot →', await ev(`__lit.at(${spot.x}, ${spot.y})`),
            '(container id:', await ev(`document.querySelector('.card.container').dataset.cardId`), ')');
        console.log('elementFromPoint →', await ev(
            `document.elementFromPoint(${spot.x}, ${spot.y})?.className`));

        // Real mouse dblclick at the spot.
        await ev(`__lit.tool = 'draw'`);
        const n0 = await ev(`__lit.cards.length`);
        await d.click(spot.x, spot.y);
        await sleep(60);
        await d.mouse('mousePressed', spot.x, spot.y, { clickCount: 2 });
        await d.mouse('mouseReleased', spot.x, spot.y, { clickCount: 2 });
        await sleep(500);
        console.log('real dblclick → cards', n0, '→', await ev('__lit.cards.length'));

        // Synthetic dblclick on canvas, same coords.
        await ev(`(() => {
            const cv = document.querySelector('.canvas-wrap canvas');
            cv.dispatchEvent(new MouseEvent('dblclick',
                { clientX: ${spot.x}, clientY: ${spot.y}, bubbles: true }));
        })()`);
        await sleep(400);
        console.log('synthetic dblclick → cards now', await ev('__lit.cards.length'));
    }
    for (const err of d.consoleErrors) console.log('console.error:', err);
} finally {
    await d.close();
    await closeVite();
}
