// positionless_flow.js — 500 `md` cards with no stored position, the way
// bots wrote market cards before the thin flowed its inserts, render as a
// readable column with no two cards overlapping. Self-contained: its own
// vite and Chrome.
//
//   node e2e/positionless_flow.js
//   PILEUP_SHOT=<prefix> node e2e/positionless_flow.js   # + screenshots
//
// A card with no `x`/`y` decodes to (0, 0), so 500 of them are one pile.
// An own page settles that pile through the root flow and saves it. A
// stale copy (serve in flight, or behind the keeper: `page.flow.stale`)
// may not write layout, and before `page.flow.view` it skipped the flow
// too: georgie's desk copy of the market showed 552 cards on one spot.
//
// 1. Stale copy: the 500 cards show apart on screen (shown rects and the
//    DOM boxes), and the doc still holds every card at (0, 0).
// 2. The copy turns writable: the doc settles with 0 overlaps.
// 3. A page with real positions: no card moves, stale or writable.
//
// r[verify page.flow.view] · r[verify page.flow.root]
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const SHOT = process.env.PILEUP_SHOT;
const N = 500;
const { base: BASE, close: closeVite } = await serve();
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};

const d = await Driver.launch({ args: ['--window-size=1440,900'] });
const shot = async (name) => {
    if (!SHOT) return;
    const png = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOT}${name}.png`, Buffer.from(png.data, 'base64'));
    console.log(`shot: ${SHOT}${name}.png`);
};

// shared helpers, evaluated in the page
const HELPERS = `
    const doc = __lit.doc;
    const wait = (ms) => new Promise((res) => setTimeout(res, ms));
    const pairs = (v) => {
        let n = 0;
        for (let i = 0; i < v.length; i++)
            for (let j = i + 1; j < v.length; j++) {
                const a = v[i], b = v[j];
                if (a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h) n++;
            }
        return n;
    };
    // the rects the screen shows: each card element's plane box
    const domRects = () => [...document.querySelectorAll('[data-card-id]')].map((el) => ({
        id: el.dataset.cardId, x: parseFloat(el.style.left), y: parseFloat(el.style.top),
        w: el.offsetWidth, h: el.offsetHeight,
    }));
    // wait until the shown rects hold still for 2 s
    const settle = async () => {
        let last = '', still = 0;
        for (let i = 0; i < 120 && still < 8; i++) {
            await wait(250);
            const sig = JSON.stringify(domRects().map((r) => [r.id, r.y, r.h]));
            still = sig === last ? still + 1 : 0;
            last = sig;
        }
    };
`;

try {
    await d.boot(BASE);
    await d.openPage('zz-pileup');
    // 1. a stale copy shows the pile apart and writes nothing
    const a = await d.eval(
        `(async () => { ${HELPERS}
        __lit.flowHoldStale(true);
        for (const c of doc.cards()) doc.deleteCard(c.id);
        for (const t of doc.texts()) doc.removeText(t.id);
        for (let i = 0; i < ${N}; i++)
            doc.addCard(0, 0, 520, 'md', '## note ' + i + '\\n\\nChecked welcome page again. No reply yet, but drew sunbursts. ' + 'more words '.repeat(i % 9));
        doc.dirty();
        __lit.syncCards();
        await settle();
        const dom = domRects();
        const shown = __lit.cards.map((c) => ({ id: c.id, x: c.x, y: c.y, w: c.w, h: dom.find((r) => r.id === c.id)?.h ?? c.h }));
        const stored = doc.cards();
        return {
            n: stored.length, dom: dom.length, domOverlaps: pairs(dom), shownOverlaps: pairs(shown),
            storedAtOrigin: stored.filter((c) => c.x === 0 && c.y === 0).length,
            top: Math.min(...dom.map((r) => r.y)), bottom: Math.max(...dom.map((r) => r.y + r.h)),
        };
    })()`,
        true,
        180000,
    );
    ok(`${N} position-less md cards are on the page`, a.n === N && a.dom === N, `${a.n} in the doc, ${a.dom} in the DOM`);
    ok('a stale copy shows them with no two overlapping', a.domOverlaps === 0 && a.shownOverlaps === 0, `${a.domOverlaps} DOM, ${a.shownOverlaps} shown`);
    ok('a stale copy writes no layout: the doc still holds the pile', a.storedAtOrigin === N, `${a.storedAtOrigin} of ${N} at (0, 0)`);
    console.log(`  column: y ${a.top} .. ${a.bottom}`);
    // plane (0, 0), where every position-less card decodes, sits near the top
    await d.eval(`(async () => { const p = __lit.pan; __lit.setView(p[0], p[1], 0.6); __lit.centerOn(560, 560); await new Promise((r) => setTimeout(r, 800)); })()`, true);
    await shot('-stale');

    // 2. the copy turns writable: the settled layout is saved
    const b = await d.eval(
        `(async () => { ${HELPERS}
        __lit.flowHoldStale(false);
        await settle();
        const stored = doc.cards();
        const dom = new Map(domRects().map((r) => [r.id, r]));
        return {
            storedOverlaps: pairs(stored.map((c) => ({ ...c, h: dom.get(c.id)?.h ?? c.h }))),
            storedAtOrigin: stored.filter((c) => c.y === 0).length,
            domOverlaps: pairs([...dom.values()]),
        };
    })()`,
        true,
        180000,
    );
    ok('a writable copy saves the settled column', b.storedOverlaps === 0 && b.storedAtOrigin <= 1, `${b.storedOverlaps} overlaps in the doc, ${b.storedAtOrigin} still at y 0`);
    ok('and still shows no overlap', b.domOverlaps === 0, String(b.domOverlaps));
    // plane (0, 0), where every position-less card decodes, sits near the top
    await d.eval(`(async () => { const p = __lit.pan; __lit.setView(p[0], p[1], 0.6); __lit.centerOn(560, 560); await new Promise((r) => setTimeout(r, 800)); })()`, true);
    await shot('-writable');

    // 3. a laid-out page keeps its positions, stale or writable
    const c = await d.eval(
        `(async () => { ${HELPERS}
        for (const c of doc.cards()) doc.deleteCard(c.id);
        // two columns, clear of each other, with uneven gaps
        for (let i = 0; i < 30; i++) doc.addCard(i % 2 ? 640 : 48, 60 + Math.floor(i / 2) * 260 + (i % 3) * 7, 520, 'md', '## kept ' + i + '\\n\\nshort.');
        doc.dirty();
        __lit.syncCards();
        await settle();
        const before = JSON.stringify(doc.cards().map((c) => [c.id, c.x, c.y]).sort());
        __lit.flowHoldStale(true);
        await settle();
        const shownStale = JSON.stringify(__lit.cards.map((c) => [c.id, c.x, c.y]).sort());
        __lit.flowHoldStale(false);
        await settle();
        const after = JSON.stringify(doc.cards().map((c) => [c.id, c.x, c.y]).sort());
        return { same: before === after, staleSame: before === shownStale };
    })()`,
        true,
        120000,
    );
    ok('a page with real positions does not move on a stale copy', c.staleSame);
    ok('nor on a writable one', c.same);
    console.log(`status: ${await d.eval('__lit.status')}`);
} catch (e) {
    ok('positionless flow e2e ran', false, String(e?.message ?? e));
} finally {
    await d.close?.();
    await closeVite();
}
process.exit(failed ? 1 : 0);
