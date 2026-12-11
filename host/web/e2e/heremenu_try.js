// The double-click menu: dblclick blank paper → a menu at the point
// listing what a page can hold. A row's key letter pins it (`s ⏎` is a
// sprite frame made exactly as the sprite tool makes one), typing
// filters, esc closes without planting anything.
//
//     node e2e/heremenu_try.js [shotDir]
import { writeFileSync } from 'node:fs';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const shots = process.argv[2] ?? '';
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const shot = async (name) => {
    if (!shots) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${shots}/${name}.png`, Buffer.from(s.data, 'base64'));
};

/// A blank screen point clear of every card, then a real double-click.
const blank = () => ev(`__lit.blankXY()`);
const dbl = async ([x, y]) => {
    await d.mouse('mousePressed', x, y, { clickCount: 1 });
    await d.mouse('mouseReleased', x, y, { clickCount: 1 });
    await d.mouse('mousePressed', x, y, { clickCount: 2 });
    await d.mouse('mouseReleased', x, y, { clickCount: 2 });
};
const menuOpen = () => d.waitFor(`!!document.querySelector('.heremenu .cmdq')`, { timeout: 5000, label: 'the dblclick menu' });

try {
    await d.boot(BASE);
    await d.openPage('zz-heremenu');
    // A double-click within 500ms of a page swap is a link-follow tail.
    await elapse(700, 'the app treats a dblclick within 500ms of a page swap as a link-follow tail');
    await ev(`(document.activeElement)?.blur?.(); __lit.mode = 'draw'; __lit.tool = 'cursor'; 'ok'`);
    const n0 = await ev(`__lit.cards.length`);

    // Opens at the click, code first, focus in the filter.
    let p = await blank();
    check('found blank paper', !!p);
    await dbl(p);
    await menuOpen();
    // Hangs from the click, or above it when there's no room below,
    // clamped onto the screen either way.
    const at = await ev(`(() => { const r = document.querySelector('.heremenu').getBoundingClientRect(); return [r.left, r.top, innerWidth, innerHeight]; })()`);
    const wantX = Math.min(p[0], at[2] - 348);
    const wantY = p[1] + 388 <= at[3] ? p[1] : Math.max(8, p[1] - 388);
    check('the menu opens at the click', Math.abs(at[0] - wantX) < 4 && Math.abs(at[1] - wantY) < 4, JSON.stringify({ at, p }));
    const rows = await ev(`[...document.querySelectorAll('.heremenu .cmdrow')].map((r) => r.dataset.kind)`);
    check('code is the first row', rows[0] === 'code', rows.join(','));
    check('sprite, level, audio, portal, ink are offered', ['sprite', 'level', 'audio', 'portal', 'ink'].every((k) => rows.includes(k)), rows.join(','));
    check('the filter has focus', await ev(`document.activeElement?.classList.contains('cmdq')`));
    check('nothing planted yet', (await ev(`__lit.cards.length`)) === n0);
    await shot('heremenu-open');

    // esc closes, plants nothing.
    await d.key('Escape');
    await d.waitFor(`!document.querySelector('.heremenu')`, { timeout: 3000, label: 'esc closes' });
    check('esc closes without planting', (await ev(`__lit.cards.length`)) === n0);

    // The `+` lead button is the discoverable path: press, pull the
    // ghost onto blank paper, release — the same menu opens at the
    // drop and a pick plants the card there.
    const nb = await ev(`(() => { const r = document.querySelector('.tb.newcard').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    const drop = await blank();
    await d.mouse('mousePressed', nb[0], nb[1]);
    await d.mouse('mouseMoved', (nb[0] + drop[0]) / 2, (nb[1] + drop[1]) / 2);
    await d.mouse('mouseMoved', drop[0], drop[1]);
    check('the drag shows a card ghost', await ev(`!!document.querySelector('.cardghost')`));
    await d.mouse('mouseReleased', drop[0], drop[1]);
    await d.waitFor(`!!document.querySelector('.heremenu .cmdq')`, { timeout: 5000, label: 'menu at the drop' });
    check('the ghost is gone at the drop', await ev(`!document.querySelector('.cardghost')`));
    const dropAt = await ev(`(() => { const r = document.querySelector('.heremenu').getBoundingClientRect(); return [r.left, r.top]; })()`);
    const dwX = Math.min(drop[0], (await ev(`innerWidth`)) - 348);
    check('the menu opens at the drop', Math.abs(dropAt[0] - dwX) < 4, JSON.stringify({ dropAt, drop }));
    await d.key('Enter'); // 'code' is the first row
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'code')`, { timeout: 5000, label: 'code card planted' });
    const dropCard = await ev(`(() => { const c = __lit.cards.at(-1); const el = document.querySelector('.card[data-card-id="' + c.id + '"]'); const r = el?.getBoundingClientRect(); return r ? { kind: c.kind, x: r.left, y: r.top } : null; })()`);
    check('⏎ plants a code card at the drop', dropCard && dropCard.kind === 'code' && Math.abs(dropCard.x - drop[0]) < 30 && Math.abs(dropCard.y - drop[1]) < 30, JSON.stringify({ dropCard, drop }));
    await d.key('Escape');
    await d.key('Escape');
    await ev(`(document.activeElement)?.blur?.(); __lit.mode = 'draw'; __lit.tool = 'cursor'; 'ok'`);

    // `s ⏎` → a sprite frame at the point, as the sprite tool makes it.
    // (Fresh blank — the drag-out card above may sit near the old spot.)
    p = await blank();
    await dbl(p);
    await menuOpen();
    await d.type('s');
    await d.key('Enter');
    await d.waitFor(`__lit.cards.length > ${n0}`, { timeout: 5000, label: 'sprite planted' });
    const sp = await ev(`(() => { const c = __lit.cards.at(-1); return { kind: c.kind, text: c.text, w: c.w, h: c.h }; })()`);
    check('s ⏎ plants a sprite frame', sp.kind === 'sprite' && sp.w >= 100 && sp.h >= 100, JSON.stringify(sp));
    check('and hands over the pen', (await ev(`__lit.tool`)) === 'draw', await ev(`__lit.tool`));
    check('the frame is drawn as a lens', await ev(`!!document.querySelector('.card[data-card-id="' + __lit.cards.at(-1).id + '"] .spriteframe.lens')`));
    // The new frame asks for its name; typing replaces the default.
    await d.waitFor(`document.activeElement?.classList.contains('spritename')`, { timeout: 3000, label: 'the name field has focus' });
    await d.type('coin');
    await d.key('Enter');
    await d.waitFor(`__lit.cards.at(-1).text.split('\\n')[0] === 'coin'`, { timeout: 3000, label: 'renamed to coin' });
    check('the name field names the sprite', true);
    await d.waitFor(`!!document.querySelector('.spritecapname')`, { timeout: 3000, label: 'the caption is back' });
    check('the caption shows the name', (await ev(`document.querySelector('.spritecapname').textContent`)).includes('coin'));
    const fr = await ev(`(() => { const el = document.querySelector('.card[data-card-id="' + __lit.cards.at(-1).id + '"]')?.getBoundingClientRect(); return el ? [el.left, el.top] : null; })()`);
    check('the frame sits at the click', fr && Math.abs(fr[0] - p[0]) < 30 && Math.abs(fr[1] - p[1]) < 30, JSON.stringify({ fr, p }));
    // Ink inside the frame, then a game stamps it. Center first: the
    // click point only promised 40px of blank, the frame can hang off
    // the viewport edge and offscreen stroke points hit nothing.
    await ev(`(() => { const c = __lit.cards.at(-1); __lit.centerOn(c.x + c.w / 2, c.y + c.h / 2); })()`);
    await d.frames(3);
    const box = await ev(`(() => { const r = document.querySelector('.card[data-card-id="' + __lit.cards.at(-1).id + '"]').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
    const pts = [];
    for (let i = 0; i <= 20; i++) pts.push([box[0] + box[2] * (0.2 + 0.6 * (i / 20)), box[1] + box[3] * (0.5 + 0.3 * Math.sin(i / 3))]);
    await d.stroke(pts);
    try {
        await d.waitFor(`__lit.doc.strokes().length > 0`, { timeout: 5000, label: 'ink landed' });
    } catch (e) {
        const diag = await ev(`(() => {
            const [x, y] = ${JSON.stringify(pts[10])};
            const el = document.elementFromPoint(x, y);
            return { mode: __lit.mode, tool: __lit.tool, drawing: __lit.drawing, showCode: __lit.showCode,
                hit: el ? el.className || el.tagName : 'none',
                card: el?.closest?.('.card')?.dataset.cardId ?? null,
                active: document.activeElement?.className ?? 'none' };
        })()`);
        console.log('  diag:', JSON.stringify(diag));
        throw e;
    }
    await shot('heremenu-sprite');
    const game = 'use game;\nlet t = 0.0;\nwhile !game::quitting() {\n    t = t + 1.0;\n    game::sprite("coin", 40.0px + (t mod 200.0) * 1.0px, 60.0px);\n    game::yield_frame();\n}\n';
    await ev(`__lit.doc.addCard(40, 40, 400, 'code', ${JSON.stringify(game)}); __lit.syncCards()`);
    await ev(`__lit.game.start()`);
    await d.waitFor(`__lit.game.frames() > 10`, { timeout: 30000, label: 'game running' });
    const prims = await ev(`(__lit.game.rep()?.prims ?? []).map((p) => p.kind)`);
    check('the game stamps the sprite', prims.includes('sprite'), prims.join(','));
    await shot('heremenu-game');
    await ev(`__lit.game.stop()`);

    // Typing filters: "lev" ⏎ → a level. (Under the pen a double-click
    // stays ink, back to the cursor first.)
    await ev(`(document.activeElement)?.blur?.(); __lit.mode = 'draw'; __lit.tool = 'cursor'; 'ok'`);
    const q = await blank();
    await dbl(q);
    await menuOpen();
    await d.type('lev');
    const shown = await ev(`[...document.querySelectorAll('.heremenu .cmdrow')].map((r) => r.dataset.kind)`);
    check('typing filters the rows', shown[0] === 'level', shown.join(','));
    await d.key('Enter');
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'level')`, { timeout: 5000, label: 'level planted' });
    check('lev ⏎ plants a level', true);
    await shot('heremenu-level');

    // A portal is a lens too, onto another page.
    await ev(`(document.activeElement)?.blur?.(); __lit.mode = 'draw'; __lit.tool = 'cursor'; 'ok'`);
    const r = await blank();
    await dbl(r);
    await menuOpen();
    await d.type('o');
    await d.key('Enter');
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'portal')`, { timeout: 5000, label: 'portal planted' });
    check('o ⏎ plants a portal drawn as a lens', await ev(`!!document.querySelector('.portalframe.lens')`));
    await shot('heremenu-portal');

    const fresh = async (key) => {
        await ev(`(document.activeElement)?.blur?.(); __lit.mode = 'draw'; __lit.tool = 'cursor'; 'ok'`);
        const at = await blank();
        await dbl(at);
        try {
            await menuOpen();
        } catch (e) {
            const diag = await ev(`(() => {
                const [x, y] = ${JSON.stringify(at ?? [0, 0])};
                const el = document.elementFromPoint(x, y);
                return { at: ${JSON.stringify(at)}, hit: el ? (el.className || el.tagName) : 'offscreen',
                    card: el?.closest?.('.card')?.dataset.cardId ?? null,
                    litAt: __lit.at(x, y), mode: __lit.mode, tool: __lit.tool, showCode: __lit.showCode };
            })()`);
            console.log('  diag:', JSON.stringify(diag));
            throw e;
        }
        await d.type(key);
        await d.key('Enter');
        return at;
    };

    // Paste here: a copied spreadsheet range lands as a table at the point.
    await ev(`Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
        read: async () => [], readText: async () => 'name\\tage\\nada\\t36\\nbo\\t41',
    }}); 'ok'`);
    const nData = await ev(`__lit.cards.filter((c) => c.kind === 'data').length`);
    await fresh('p');
    await d.waitFor(`__lit.cards.filter((c) => c.kind === 'data').length > ${nData}`, { timeout: 5000, label: 'pasted table' });
    check('p ⏎ pastes a copied table as a data card', (await ev(`__lit.cards.filter((c) => c.kind === 'data').at(-1).text`)).includes('ada'));

    // Link here: the menu lists pages; a typed new name links to a new page.
    await fresh('k');
    await d.waitFor(`document.querySelector('.heremenu .cmdq')?.placeholder.startsWith('link to a page')`, { timeout: 3000, label: 'page list' });
    check('k ⏎ turns the menu into a page list', (await ev(`document.querySelectorAll('.heremenu .cmdrow').length`)) > 0);
    await d.type('zz-linked');
    await d.key('Enter');
    await d.waitFor(`__lit.doc.texts().some((t) => t.content === '[[zz-linked]]')`, { timeout: 5000, label: 'link placed' });
    check('a typed name links to a new page', true);

    // Image here: the picker's file lands as an image card.
    const png = '/tmp/heremenu-dot.png';
    writeFileSync(png, Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFklEQVR4nGP8z8DwnwEJMDGgAQYGBgB5wgMBe8dWagAAAABJRU5ErkJggg==', 'base64'));
    const nImg = await ev(`__lit.cards.filter((c) => c.kind === 'image').length`);
    await fresh('i');
    const { root } = await d.send('DOM.getDocument', {});
    const { nodeId } = await d.send('DOM.querySelector', { nodeId: root.nodeId, selector: 'input.hereimage' });
    await d.send('DOM.setFileInputFiles', { nodeId, files: [png] });
    await d.waitFor(`__lit.cards.filter((c) => c.kind === 'image').length > ${nImg}`, { timeout: 5000, label: 'image placed' });
    check('i ⏎ places the chosen picture as an image card', true);

    await ev(`navigator.clipboard.readText = () => new Promise(resolve => { window.releaseClipboardFixture = resolve; }); 'ok'`);
    await fresh('p');
    await d.waitFor(`typeof window.releaseClipboardFixture === 'function'`, { timeout: 5000, label: 'clipboard read started' });
    await d.openPage('zz-here-paste-destination');
    const pasted = `__lit.doc.cards().some(c => c.text.includes('clipboard fixture text'))`;
    await ev(`window.releaseClipboardFixture('clipboard fixture text'); 'ok'`);
    await d.waitFor(`${pasted} || /page changed/.test(__lit.status)`, { timeout: 5000, label: 'clipboard read finished' });
    check('changing pages during Paste Here leaves the destination untouched', !(await ev(pasted)));
    await d.openPage('zz-heremenu');
    check('changing pages during Paste Here also leaves the original page untouched', !(await ev(pasted)));
} catch (e) {
    check('suite ran to the end', false, e?.stack ?? String(e));
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
console.log(ok ? 'all green' : 'FAILED');
process.exit(ok ? 0 : 1);
