// Name navigation in code cards:
//   1. single-click a name → its menu pops (uses, definition, rename…)
//   2. the menu's "go to definition" lands on the binding site
//   3. double-click a use → word-selects it (the editor rule, no nav)
//   4. ⌘-click a use → jumps to the definition; ⌘-click the def →
//      walks the uses, one per click
//   5. ⌘-click still does the jump (the keyboard route stays)
//   6. a plain click on a non-name (number, whitespace) pops nothing
//   7. the click that dismisses the menu still does its normal job
import { Driver, elapse, settled } from './drive.js';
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
/// editor — `__lit.wordXY` walks the doc and resolves fresh rects.
const wordPos = (id, word, nth = 0) => ev(`__lit.wordXY(${JSON.stringify(id)}, ${JSON.stringify(word)}, ${nth})`);

/// Center of the focused selection, where a jump left the caret.
const selPos = () =>
    ev(`(() => {
        const s = document.getSelection();
        if (!s || !s.rangeCount) return null;
        const b = s.getRangeAt(0).getBoundingClientRect();
        return [b.left + b.width / 2, b.top + b.height / 2];
    })()`);

const click = async (x, y, opts = {}) => {
    await d.mouse('mousePressed', x, y, opts);
    await d.mouse('mouseReleased', x, y, opts);
};

const dblclick = async (x, y) => {
    await d.mouse('mousePressed', x, y, { clickCount: 1 });
    await d.mouse('mouseReleased', x, y, { clickCount: 1 });
    await d.mouse('mousePressed', x, y, { clickCount: 2 });
    await d.mouse('mouseReleased', x, y, { clickCount: 2 });
};

const cmdClick = async (x, y) => {
    await d.mouse('mousePressed', x, y, { modifiers: 4 });
    await d.mouse('mouseReleased', x, y, { modifiers: 4 });
};
// symbolmenu.ts opens the menu 280ms after a single click (it waits out
// the double-click window) — a "no menu" check has to outlast that.
const pastMenuDelay = () => elapse(400, 'the symbol menu opens 280ms after a click — wait past it before asserting none');
// poll the status line until it contains `frag`; resolve the last value
const statusHas = (frag) => d.settle(`__lit.status`, (s) => (s ?? '').includes(frag), { timeout: 5000 });

const landed = () =>
    ev(`(() => {
        const s = document.getSelection();
        if (!s || !s.anchorNode) return null;
        const el = s.anchorNode.nodeType === 1 ? s.anchorNode : s.anchorNode.parentElement;
        const card = el?.closest?.('[data-card-id]');
        return card ? { cardId: card.dataset.cardId, sel: String(s).trim() } : null;
    })()`);

const menuOpen = () => ev(`!!document.querySelector('.symmenu')`);
const menuText = () => ev(`document.querySelector('.symmenu')?.textContent ?? ''`);
const status = () => ev(`__lit.status`);

try {
    await d.boot(BASE);
    await d.openPage('zz-symnav');

    const code = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const id = __lit.doc.addCard(300, 300, 620, 'code',
            'let speed = 3\\nlet a = speed * 2\\nlet b = speed + speed\\nspeed;');
        __lit.mode = 'edit';
        __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${code}')`, { timeout: 10000, label: 'code editor mounted' });

    // -- 6 first: a click on a non-name pops nothing -------------------
    let p = await wordPos(code, '3');
    check('found the literal', !!p);
    await click(p[0], p[1]);
    await pastMenuDelay();
    check('click on a number pops no menu', !(await menuOpen()));

    // -- 1: single-click a use → the menu -------------------------------
    p = await wordPos(code, 'speed', 1); // first use (`let a = …`)
    check('found a `speed` use', !!p);
    await click(p[0], p[1]);
    await d.waitFor(`!!document.querySelector('.symmenu')`, { timeout: 6000, label: 'symbol menu' });
    check('single-click opens the menu', await menuOpen());
    const mt = await menuText();
    check('menu names the symbol', mt.includes('speed'), mt.slice(0, 80));
    check('menu lists uses', /\b\d+\s*uses?\b/.test(mt) || (await ev(`document.querySelectorAll('.symmenu .symuse').length`)) >= 3, mt.slice(0, 80));
    check('menu offers go-to-definition', mt.includes('go to definition'), mt.slice(0, 80));

    // -- 2: the menu's definition button lands on the binding ----------
    await ev(`(() => {
        const b = [...document.querySelectorAll('.symmenu button')].find((b) => b.textContent.includes('go to definition'));
        b?.click();
    })()`);
    let at = await settled(landed, (at) => at?.cardId === code && at.sel === 'speed');
    check('"go to definition" lands on `let speed`', at?.cardId === code && at.sel === 'speed', JSON.stringify(at));
    check('menu closed after acting', !(await menuOpen()));

    // -- 3: double-click a use → the word, not the definition ----------
    // r[verify app.word-select]
    p = await wordPos(code, 'speed', 1);
    await dblclick(p[0], p[1]);
    at = await settled(landed, (a) => a?.sel === 'speed');
    check('dblclick a use selects the word in place', at?.cardId === code && at.sel === 'speed', JSON.stringify(at));
    check('dblclick stays put (no def jump)', !(await status()).includes('defined here'), await status());
    await pastMenuDelay();
    check('no menu after a double-click', !(await menuOpen()));

    // -- 4: ⌘-click a use → the definition, ⌘-click the def → uses -----
    p = await wordPos(code, 'speed', 1);
    await cmdClick(p[0], p[1]);
    check('⌘-click a use → definition', (await statusHas('defined here')).includes('defined here'), await status());
    at = await settled(landed, (a) => a?.sel === 'speed');
    check('selection on the def', at?.sel === 'speed', JSON.stringify(at));

    for (const want of ['use 1 of 4', 'use 2 of 4', 'use 3 of 4', 'use 4 of 4']) {
        p = await selPos();
        check('found the revealed site', !!p);
        await cmdClick(p[0], p[1]);
        const s = await statusHas(want);
        check(`walk reaches ${want}`, s.includes(want), s);
        at = await settled(landed, (a) => a?.sel === 'speed');
        check('walk landed on a `speed`', at?.sel === 'speed', JSON.stringify(at));
    }
    // one more wraps around to the first use
    p = await selPos();
    await cmdClick(p[0], p[1]);
    check('walk wraps to use 1', (await statusHas('use 1 of')).includes('use 1 of'), await status());

    // -- 5: a second use also ⌘-clicks to the def ----------------------
    p = await wordPos(code, 'speed', 2);
    await cmdClick(p[0], p[1]);
    check('⌘-click still jumps to the def', (await statusHas('defined here')).includes('defined here'), await status());

    // -- 7: dismissing the menu doesn't eat the click -------------------
    // a jump (the ⌘-click above) suppresses the menu for 500ms
    // (App.svelte symSuppressUntil), wait that window out first
    await elapse(550, 'a go-to-def jump suppresses the symbol menu for 500ms');
    p = await wordPos(code, 'speed', 1);
    await click(p[0], p[1]);
    await d.waitFor(`!!document.querySelector('.symmenu')`, { timeout: 6000, label: 'menu reopen' });
    p = await wordPos(code, 'speed', 4); // last use, far from the menu spot
    await click(p[0], p[1]);
    await d.holds(`!!document.querySelector('.symmenu')`, { timeout: 3000 });
    // the dismissing click lands on another name → a fresh menu for it
    // (the click went through, it wasn't swallowed by a scrim)
    check('click-through: the click still reached the editor', await menuOpen());
    p = await selPos();
    at = await landed();
    check('caret moved with the click', at?.cardId === code, JSON.stringify(at));
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
