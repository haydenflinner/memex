// dsa-live-list: typing above `/// Part 2` keeps that doc comment's baked
// canvas, and the `l` picture stays put inside the code card on every
// frame. Before the fix each keystroke above line 19 destroyed the Part 2
// widget (its `eq` compared positions), so for a frame it was an unbaked
// "…" placeholder as wide as the whole editor; the popover layout counted
// that as code and pushed `l` out of the card, then back: a two-frame jump.
//
//   ../../tools/build-lock node e2e/dsa_live_list_nojump_try.js
//
// r[verify app.code.prose-stable]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,1000'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

/// The code card's `.cm-line` whose text starts with `prefix`.
const LINE = (prefix) => `[...document.querySelectorAll('.card .cm-content > .cm-line')].find((e) => e.textContent.startsWith(${JSON.stringify(prefix)}))`;

try {
    await d.boot(BASE);
    await d.waitFor(`(window.__lit.pages ?? []).some((p) => p.name.endsWith('dsa-live-list'))`, { timeout: 90000, label: 'dsa lessons seeded' });
    const page = await ev(`__lit.pages.find((p) => p.name.endsWith('dsa-live-list')).name`);
    await d.openPage(page, { listed: true, timeout: 120000 });
    await d.waitFor(`(__lit.vizPinned ?? []).some((p) => p.name === 'l')`, { timeout: 60000, label: 'the l picture' });
    // Mount the code card's editor and put the caret at the end of line 15
    // (`push_front(l, 3);`), the way editor_assist_try.js focuses a card;
    // the typing below is real key presses.
    const card = await ev(`__lit.cards.find((c) => c.kind === 'code' && c.text.includes('struct RNode'))?.id`);
    check('the page has its code card', !!card, String(card));
    await ev(`__lit.mountAllCardViews()`);
    await d.waitFor(`!!__lit.cmView('${card}')`, { timeout: 30000, label: 'code editor mounted' });
    await ev(`(() => { const v = __lit.cmView('${card}'); v.dispatch({ selection: { anchor: v.state.doc.line(15).to } }); v.focus(); return 1; })()`);
    await d.waitFor(`__lit.cmView('${card}').hasFocus`, { timeout: 10000, label: 'the code editor has focus' });
    const part2 = `(() => { const l = ${LINE('struct RNode')}; let e = l?.previousElementSibling; while (e && !e.classList.contains('cm-baked')) e = e.previousElementSibling; return e; })()`;
    await d.waitFor(`!!${part2}?.querySelector('canvas')`, { timeout: 60000, label: 'the /// Part 2 doc comment baked' });
    await ev(`(window.__p2 = ${part2}.querySelector('canvas'), 1)`);

    // Sample every frame while typing: is the Part 2 canvas still the same
    // node, and where is the `l` picture against the code card?
    await ev(`(() => {
        window.__frames = [];
        const cardOf = () => __lit.cards.find((c) => c.id === '${card}');
        const tick = () => {
            if (!window.__sampling) return;
            const c = cardOf();
            const l = (__lit.vizPinned ?? []).find((p) => p.name === 'l');
            window.__frames.push({ p2: window.__p2.isConnected, x: l?.x ?? null, y: l?.y ?? null, w: (l?.w ?? 0) + 10, left: c?.x ?? null, right: c ? c.x + c.w : null });
            requestAnimationFrame(tick);
        };
        window.__sampling = true;
        requestAnimationFrame(tick);
        return 1;
    })()`);
    await d.typeKeys(' // typed above part two');
    for (let i = 0; i < 4; i++) await d.key('Backspace');
    await d.frames(20);
    const frames = await ev(`(window.__sampling = false, window.__frames)`);
    // The typed `//` comment bakes to a canvas of its own, so read the
    // card's source, not the line's DOM text.
    const text = await ev(`__lit.cmView('${card}').state.doc.line(15).text`);
    check('the typing landed above `/// Part 2`', text === 'push_front(l, 3); // typed above part', JSON.stringify(text));
    check('frames were sampled while typing', frames.length > 20, String(frames.length));
    const dead = frames.filter((f) => !f.p2).length;
    check('the Part 2 baked canvas is never destroyed', dead === 0, `${dead}/${frames.length} frames without it`);
    const xs = frames.filter((f) => f.x != null).map((f) => f.x);
    const ys = frames.filter((f) => f.y != null).map((f) => f.y);
    const jumpX = xs.length ? Math.max(...xs) - Math.min(...xs) : -1;
    const jumpY = ys.length ? Math.max(...ys) - Math.min(...ys) : -1;
    check('the l picture does not move on any frame', jumpX >= 0 && jumpX <= 1 && jumpY <= 1, `x moved ${jumpX}, y moved ${jumpY}`);
    const outside = frames.filter((f) => f.x != null && f.right != null && (f.x < f.left || f.x + f.w > f.right + 1));
    check('the l picture stays inside the code card on every frame', outside.length === 0, JSON.stringify(outside.slice(0, 3)));
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'dsa-live-list no jump: ok' : 'dsa-live-list no jump: FAILED');
process.exit(ok ? 0 : 1);
