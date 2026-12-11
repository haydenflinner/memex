// ⌘-click / double-click a name inside a chart spec editor jumps to
// where the series is defined:
//   1. `y kwh` on `from data("bills")` → the `kwh` field in bills' header
//   2. `color cost` where `derive cost = …` makes it → the derive lhs
//   3. ⌘-click the derived name itself → walks its uses in the spec
//   4. `data("bills")` → the data card's name line
//   5. `from savings_df()`'s fn and a column of it → the fn in a code card
//   6. double-click does the same jump as ⌘-click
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

/// Client coords of the `nth` whole-word `word` inside card `id`'s
/// spec editor, resolved against the document, not the DOM: `_seg`
/// inside an identifier typesets as a subscript (`savings_df` renders
/// with the `_` hidden and `df` dropped), so TreeWalker text can't see
/// the full word. `__lit.wordXY` maps doc offsets straight to the
/// screen — [x, y, from, to]; callers read [0]/[1].
const wordPos = (id, word, nth = 0) => ev(`__lit.wordXY(${JSON.stringify(id)}, ${JSON.stringify(word)}, ${nth})`);

/// ⌘-click at client coords.
/// Every jump writes a status line. Wait for it to change (a jump to
/// the same status twice in a row would wait out the 3s and read on).
const cmdClick = async (x, y) => {
    const before = await ev('__lit.status');
    await d.mouse('mousePressed', x, y, { modifiers: 4 });
    await d.mouse('mouseReleased', x, y, { modifiers: 4 });
    await d.holds(`__lit.status !== ${JSON.stringify(before)}`, { timeout: 3000 });
};

/// Pan `id`'s card to canvas center. Read its DOM rect (not `card.x`,
/// which lags while a container reflow restacks) → s2p → centerOn.
/// The ¶paged flow can keep restacking for a second after the plant, so
/// re-center until the card's middle is actually on-viewport.
const centerCard = async (id) => {
    let last = null;
    for (let i = 0; i < 40; i++) {
        const r = await ev(`(() => { const b = __lit.cardRect(${JSON.stringify(id)}); if (!b) return null;
            const cx = b.x + b.w / 2, cy = b.y + b.h / 2;
            return { cx, cy, on: cx >= 0 && cy >= 0 && cx < innerWidth && cy < innerHeight }; })()`);
        if (!r) return;
        // centered once, then on-viewport and unchanged across painted
        // frames, the pan and any ¶paged restack have settled
        if (i > 0 && r.on && last && Math.abs(r.cx - last.cx) < 0.5 && Math.abs(r.cy - last.cy) < 0.5) return;
        last = r;
        if (i === 0 || !r.on) {
            const moved = await ev(`(() => { __lit.centerCard(${JSON.stringify(id)}); const b = __lit.cardRect(${JSON.stringify(id)});
                return Math.hypot(b.x + b.w / 2 - innerWidth / 2, b.y + b.h / 2 - innerHeight / 2) > 2; })()`);
            // a real pan moves the box, wait for the DOM to show it
            if (moved)
                await d.holds(`(() => { const b = __lit.cardRect(${JSON.stringify(id)});
                    return Math.abs(b.x + b.w / 2 - ${r.cx}) > 1 || Math.abs(b.y + b.h / 2 - ${r.cy}) > 1; })()`, { timeout: 1000 });
            last = null;
        }
        await d.frames(2);
    }
};

/// Where did the jump land: {cardId, sel} (the focused editor's card +
/// selected text (read from the doc) typeset text hides `_` inside
/// subscripted names, so the DOM selection string can't be trusted).
/// null when no card editor holds the selection.
const landed = () =>
    ev(`(() => {
        const s = document.getSelection();
        if (!s || !s.anchorNode) return null;
        const el = s.anchorNode.nodeType === 1 ? s.anchorNode : s.anchorNode.parentElement;
        const card = el?.closest?.('[data-card-id]');
        if (!card) return null;
        const v = __lit.cmView(card.dataset.cardId);
        const m = v?.state.selection.main;
        const sel = m && !m.empty ? v.state.sliceDoc(m.from, m.to) : String(s);
        return { cardId: card.dataset.cardId, sel: sel.trim() };
    })()`);

try {
    await d.boot(BASE);
    await d.openPage('factory', { listed: true });

    // Plant: a `data` table, a fn, and two `chart` specs, one per from kind.
    const ids = await ev(`(() => {
        const data = __lit.doc.addCard(200, 200, 620, 'data', 'bills\\nmonth,kwh (kWh),fare\\njan,31,5.6\\nfeb,28,4.9');
        const code = __lit.doc.addCard(200, 700, 620, 'code', 'fn savings_df() -> DataFrame! {\\n    data("bills")!\\n}');
        const c1 = __lit.doc.addCard(200, 1200, 620, 'chart',
            'from data("bills")\\nderive cost = fare * 2\\nmark bar\\nx month\\ny kwh\\ncolor cost');
        const c2 = __lit.doc.addCard(200, 1900, 620, 'chart',
            'from savings_df()\\nmark bar\\nx measure\\ny saves_yr');
        __lit.mode = 'edit';
        __lit.syncCards();
        return { data, code, c1, c2 };
    })()`);
    await d.waitFor(`${JSON.stringify(Object.values(ids))}.every((id) => document.querySelector('.card[data-card-id="' + id + '"]'))`, { label: 'planted cards mounted' });

    /// The cardbar reveal slides a card's content a few px when a click
    /// first focuses it, a double-click pair measured pre-reveal lands
    /// a row up. Poll until the rect holds still.
    const settledCenter = async (sel) => {
        let last = null, p = null;
        for (let i = 0; i < 30; i++) {
            p = await ev(`__lit.rectXY(${JSON.stringify(sel)})`);
            if (!p) return null;
            if (last && Math.abs(p[0] - last[0]) < 0.5 && Math.abs(p[1] - last[1]) < 0.5) return p;
            last = p;
            await d.frames(1); // stable = unchanged across a painted frame
        }
        return p;
    };

    // Only one spec editor is open at a time, dblclick swaps it in.
    // No settling click first: a tap on a card can pin/reorder it (the
    // ¶paged flow restacks and carries the point offscreen), wait for
    // the view to be hit-testable, then fire the whole gesture at once.
    // Even so a release can pin the card mid-gesture and split the pair,
    // so retry until the editor actually mounts.
    const openSpec = async (id) => {
        const view = `[data-card-id="${id}"] .chartview`;
        const hitPt = () => ev(`(() => {
            const b = document.querySelector(${JSON.stringify(view)})?.getBoundingClientRect();
            if (!b) return null;
            const cx = b.left + b.width / 2, cy = b.top + b.height / 2;
            const el = document.elementFromPoint(cx, cy);
            return el?.closest('.chartview') ? [cx, cy] : null;
        })()`);
        const recenter = () => ev(`(() => {
            const b = document.querySelector(${JSON.stringify(view)})?.getBoundingClientRect();
            if (b) __lit.centerOn(...__lit.s2p(b.left + b.width / 2, b.top + b.height / 2));
        })()`);
        let opened = false;
        for (let attempt = 0; attempt < 4 && !opened; attempt++) {
            await centerCard(id);
            let p = null;
            for (let i = 0; i < 30 && !p; i++) {
                p = await hitPt();
                if (!p) {
                    await recenter();
                    await d.frames(2);
                }
            }
            if (!p) continue;
            await d.mouse('mousePressed', p[0], p[1], { clickCount: 1 });
            await d.mouse('mouseReleased', p[0], p[1], { clickCount: 1 });
            await d.mouse('mousePressed', p[0], p[1], { clickCount: 2 });
            await d.mouse('mouseReleased', p[0], p[1], { clickCount: 2 });
            opened = await d.holds(`!!document.querySelector('[data-card-id="${id}"] .cm-content')`, { timeout: 1600 });
        }
        if (!opened) throw new Error(`spec editor for ${id} never opened`);
        await d.waitFor(`!!__lit.cmView(${JSON.stringify(id)})`, { timeout: 5000, label: 'spec editor view' });
    };
    await openSpec(ids.c1);

    // 1, `y kwh` → the `kwh` field in bills' CSV header.
    await centerCard(ids.c1);
    let p = await wordPos(ids.c1, 'kwh');
    check('found `kwh` in the spec', !!p);
    await cmdClick(p[0], p[1]);
    let at = await settled(landed, (at) => at?.cardId === ids.data && at.sel.startsWith('kwh'));
    check('`kwh` jumps to the data card header', at?.cardId === ids.data && at.sel.startsWith('kwh'), JSON.stringify(at));
    check('status says so', (await ev('__lit.status')).includes('column of `bills`'), await ev('__lit.status'));

    // 2, `color cost` → the `derive cost` lhs, in the spec itself.
    // The kwh jump focused the data card; if that swapped the one open
    // spec editor away, open c1's again before measuring words in it.
    if (!(await ev(`!!document.querySelector('[data-card-id="${ids.c1}"] .cm-content')`))) await openSpec(ids.c1);
    await centerCard(ids.c1);
    // the focused data card's cardbar (kind chips) slides out over the
    // spec's top lines, pan the target word to mid-viewport, clear of it
    {
        const w = await wordPos(ids.c1, 'cost', 1);
        if (w) await ev(`__lit.centerOn(...__lit.s2p(${w[0]}, ${w[1]}))`);
        await d.waitFor(`(() => { const w = __lit.wordXY(${JSON.stringify(ids.c1)}, 'cost', 1); const h = w && __lit.hit(w[0], w[1]);
            return !!h && h.cardId === ${JSON.stringify(ids.c1)} && !h.cls.includes('cardbar'); })()`, { timeout: 5000, label: 'cost word hit-testable' }).catch(() => {});
    }
    p = await wordPos(ids.c1, 'cost', 1); // nth 1, first `cost` is the lhs
    const hitCost = await ev(`__lit.hit(${p[0]}, ${p[1]})`);
    await cmdClick(p[0], p[1]);
    at = await settled(landed, (at) => at?.cardId === ids.c1 && at.sel === 'cost');
    check('`cost` jumps to its derive', at?.cardId === ids.c1 && at.sel === 'cost', JSON.stringify({ at, status: await ev('__lit.status'), p, hitCost }));

    // 3. ⌘-click the `derive` lhs itself → walks the spec's uses.
    p = await wordPos(ids.c1, 'cost', 0);
    await cmdClick(p[0], p[1]);
    check('⌘-click on the def walks its uses', (await ev('__lit.status')).includes('use 1 of'), await ev('__lit.status'));

    // 4, `data("bills")` → the table's name line.
    await centerCard(ids.c1);
    p = await wordPos(ids.c1, 'bills');
    await cmdClick(p[0], p[1]);
    at = await settled(landed, (at) => at?.cardId === ids.data && at.sel === 'bills');
    check('`data("bills")` jumps to the data card', at?.cardId === ids.data && at.sel === 'bills', JSON.stringify(at));

    // 5, `from savings_df()`'s fn, and `y saves_yr` (a column of it) → the fn.
    await openSpec(ids.c2);
    await centerCard(ids.c2);
    p = await wordPos(ids.c2, 'savings_df');
    await cmdClick(p[0], p[1]);
    at = await settled(landed, (at) => at?.cardId === ids.code && at.sel === 'savings_df');
    check('`savings_df` jumps to its fn', at?.cardId === ids.code && at.sel === 'savings_df', JSON.stringify(at));
    await centerCard(ids.c2);
    p = await wordPos(ids.c2, 'saves_yr');
    await cmdClick(p[0], p[1]);
    at = await settled(landed, (at) => at?.cardId === ids.code && at.sel === 'savings_df');
    check('a column of a fn frame jumps to the fn', at?.cardId === ids.code && at.sel === 'savings_df', JSON.stringify(at));

    // 6, ⌘-click `month` does the same jump (double-click is the
    // editor's word-select now, nav stays on the modifier). The first
    // press into the spec reveals the card's edit chrome, which slides
    // the editor down, measure the word only after that settles,
    // else the stale point lands on the line above.
    await openSpec(ids.c1);
    await centerCard(ids.c1);
    p = await wordPos(ids.c1, 'month');
    await d.click(p[0], p[1]);
    await d.waitFor(
        `(() => {
            const t = document.querySelector('[data-card-id="${ids.c1}"] .cm-editor')?.getBoundingClientRect().top;
            const ok = window.__cmTop === t;
            window.__cmTop = t;
            return ok;
        })()`,
        { timeout: 5000, label: 'spec chrome settled' },
    );
    p = await wordPos(ids.c1, 'month');
    await cmdClick(p[0], p[1]);
    at = await settled(landed, (at) => at?.cardId === ids.data && at.sel === 'month');
    check('⌘-click `month` jumps to the data card', at?.cardId === ids.data && at.sel === 'month', JSON.stringify(at));

    // 7, clicking the `x` key word itself: spec syntax, not a series.
    await centerCard(ids.c1);
    p = await wordPos(ids.c1, 'x', 0);
    await cmdClick(p[0], p[1]);
    check('clicking `x` says it is spec syntax', (await ev('__lit.status')).includes('spec syntax'), await ev('__lit.status'));
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
