/**
 * ux_try.js. Small UX fixes walk:
 *   1. photo tool sits in the tools slot beside the audio/sample tool
 *   2. `g` on a page without `use game` does nothing but explain itself
 *   3. [[page]] in a code comment is a link: looks like one, draw-mode
 *      click navigates, edit-mode cmd-click navigates, plain click doesn't
 *   4. use "page-name";. Cmd-click navigates (multi-word names too)
 *   5. ⇶ deep-fold widget sits left of every fold placeholder and opens
 *      the whole subtree on a plain click (no right-click needed)
 *   6. page names with spaces: switcher create + [[multi word]] link
 * run: `node host/web/e2e/ux_try.js`
 */
import { Driver, eventually, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const docName = () => ev(`__lit.doc.name()`);
const pageIs = async (name) => {
    await d.waitForPage(name, { timeout: 15000 });
    return true;
};

try {
    await d.boot(BASE);

    // fresh zz- pages so the run is repeatable
    await ev(`__lit.openPage('zz-ux')`);
    await pageIs('zz-ux');

    // ── 1. photo beside audio ──────────────────────────────────────────
    const slot = await ev(`(() => {
        const bs = [...document.querySelectorAll('button')];
        const photo = bs.find((b) => (b.title || '').startsWith('photo'));
        const audio = bs.find((b) => (b.title || '').startsWith('sample card'));
        if (!photo || !audio) return { photo: !!photo, audio: !!audio };
        return { same: photo.closest('.rslot') === audio.closest('.rslot'),
                 inTools: !!audio.closest('.rtools'),
                 pslot: photo.closest('.rslot')?.className };
    })()`);
    check('photo button exists beside the audio tool', slot.same === true, JSON.stringify(slot));

    // ── 2. g without a game is a no-op ─────────────────────────────────
    await ev(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'g' }))`);
    const g = await settled(async () => await ev(`({ status: __lit.status, on: __lit.game.on(), page: __lit.doc.name() })`), (g) => /no game/i.test(g.status));
    check('g explains the missing game', /no game/i.test(g.status), g.status);
    check('g started nothing and stayed put', g.on === false && g.page === 'zz-ux', JSON.stringify(g));

    // a linked page's game must not hijack `g` either, the original bug
    await ev(`(async () => { await __lit.openPage('zz-ux-target'); await __lit.openPage('zz my page'); await __lit.openPage('zz-ux'); })()`);
    await pageIs('zz-ux');
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(200, 200, 600, 'code',
            '// see [[zz-ux-target]] and [[zz my page]] for the rest\\n# indent-style [[zz-ux-target]] note\\nuse "zz-ux-target";\\nuse "zz my page";\\nlet x = 1\\n');
        __lit.syncCards();
    })()`);
    // the pagelink decorations: two [[…]] in the // comment, one in the
    // # comment, two use-names
    await d.holds(`document.querySelectorAll('.cm-pagelink').length >= 5`, { timeout: 8000 });

    // ── 3. [[page]] comment link ───────────────────────────────────────
    const links = await ev(`[...document.querySelectorAll('.cm-pagelink')].map((e) => e.dataset.dest)`);
    check('comment [[zz-ux-target]] marked as pagelink', links?.includes('zz-ux-target'), JSON.stringify(links));
    check('comment [[zz my page]] marked as pagelink', links?.includes('zz my page'), JSON.stringify(links));
    // `#` is the indent syntax's comment spelling, the mark covers both
    check('a #-comment link is marked too',
        (links?.filter((x) => x === 'zz-ux-target').length ?? 0) >= 3, // // + # + use
        JSON.stringify(links));

    const linkInfo = await ev(`(() => {
        const el = [...document.querySelectorAll('.cm-pagelink')].find((e) => e.dataset.dest === 'zz-ux-target' && e.textContent.includes('[['));
        if (!el) return null;
        const cs = getComputedStyle(el);
        const r = el.getBoundingClientRect();
        return { cursor: cs.cursor, deco: cs.textDecorationLine || cs.textDecoration,
                 x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    check('comment link looks clickable (pointer + underline)',
        !!linkInfo && linkInfo.cursor === 'pointer' && /underline/.test(linkInfo.deco), JSON.stringify(linkInfo));

    // draw mode: a plain click navigates
    await d.click(linkInfo.x, linkInfo.y);
    await pageIs('zz-ux-target').then(() => check('draw-mode click on [[zz-ux-target]] navigated', true))
        .catch(() => check('draw-mode click on [[zz-ux-target]] navigated', false, docName()));
    await ev(`__lit.openPage('zz-ux')`);
    await pageIs('zz-ux');
    await d.holds(`document.querySelectorAll('.cm-pagelink').length >= 5`, { timeout: 8000 });

    // multi-word link in the same comment
    const multi = await ev(`(() => {
        const el = [...document.querySelectorAll('.cm-pagelink')].find((e) => e.dataset.dest === 'zz my page');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    await d.click(multi.x, multi.y);
    await pageIs('zz my page').then(() => check('draw-mode click on [[multi word]] navigated', true))
        .catch(() => check('draw-mode click on [[multi word]] navigated', false));
    await ev(`__lit.openPage('zz-ux')`);
    await pageIs('zz-ux');
    await d.holds(`document.querySelectorAll('.cm-pagelink').length >= 5`, { timeout: 8000 });

    // ── 4. use "name", cmd-click in edit mode ─────────────────────────
    check('use "zz-ux-target" name is a pagelink',
        await ev(`!![...document.querySelectorAll('.cm-pagelink')].find(
            (e) => e.dataset.dest === 'zz-ux-target' && !e.textContent.includes('[['))`));
    await ev(`__lit.mode = 'edit'`);
    await d.frames(2); // the .cards.editing border reflows text a pixel
    // re-query in edit mode, the .cards.editing border shifts text a pixel
    const usePt = await ev(`(() => {
        const el = [...document.querySelectorAll('.cm-pagelink')].find(
            (e) => e.dataset.dest === 'zz-ux-target' && !e.textContent.includes('[['));
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    // a plain press in edit mode lands a caret, not a navigation
    await d.click(usePt.x, usePt.y);
    await d.frames(2); // negative check, a navigation would have started by now
    check('edit-mode plain click on a use-name stays put', (await docName()) === 'zz-ux', await docName());
    // cmd-click navigates
    await d.click(usePt.x, usePt.y, { modifiers: 4 });
    await pageIs('zz-ux-target').then(() => check('edit-mode cmd-click on use-name navigated', true))
        .catch(() => check('edit-mode cmd-click on use-name navigated', false));
    await ev(`__lit.openPage('zz-ux')`);
    await pageIs('zz-ux');
    await d.holds(`document.querySelectorAll('.cm-pagelink').length >= 5`, { timeout: 8000 });

    // cmd-click a [[multi word]] comment link in edit mode too
    const cPt = await ev(`(() => {
        const el = [...document.querySelectorAll('.cm-pagelink')].find((e) => e.dataset.dest === 'zz my page');
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    await d.click(cPt.x, cPt.y, { modifiers: 4 });
    await pageIs('zz my page').then(() => check('edit-mode cmd-click on [[multi word]] navigated', true))
        .catch(() => check('edit-mode cmd-click on [[multi word]] navigated', false));
    await ev(`__lit.openPage('zz-ux')`);
    await pageIs('zz-ux');
    await ev(`__lit.mode = 'draw'`);

    // ── 5. ⇶ deep-fold beside every placeholder ────────────────────────
    await ev(`(() => {
        __lit.doc.addCard(200, 900, 600, 'code',
            'fn outer() {\\n    if true {\\n        let y = 2\\n    }\\n}\\n');
        __lit.syncCards();
        __lit.centerOn(500, 1000); // bring the new card into view for the click
    })()`);
    await d.waitFor(`document.querySelectorAll('.cm-foldPlaceholder').length > 0`, { timeout: 8000, label: 'folds' });
    const folds = await ev(`({
        ph: document.querySelectorAll('.cm-foldPlaceholder').length,
        deep: document.querySelectorAll('.cm-deepfold').length,
        leftOf: (() => {
            const ph = document.querySelector('.cm-foldPlaceholder');
            const dp = document.querySelector('.cm-deepfold');
            if (!ph || !dp) return null;
            const pr = ph.getBoundingClientRect(), dr = dp.getBoundingClientRect();
            return dr.right <= pr.left + 2 && Math.abs(dr.top - pr.top) < pr.height;
        })(),
    })`);
    check('⇶ trigger rendered next to the placeholder', folds.deep >= 1, JSON.stringify(folds));
    check('⇶ sits left of the … placeholder', folds.leftOf === true, JSON.stringify(folds));
    const dpRect = await ev(`(() => {
        const r = document.querySelector('.cm-deepfold').getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    await d.click(dpRect.x, dpRect.y);
    const after = await settled(async () => await ev(`document.querySelectorAll('.cm-foldPlaceholder').length`), (after) => after === 0);
    check('⇶ opened the whole subtree', after === 0, `still ${after} folded`);

    // ── 6. switcher creates a spaced page; =rename works too ───────────
    // Terms also content-search page sources, 'page' would hit seeded
    // bodies and Enter would open the top row, so create a term nobody's
    // source contains. (That's switcher UX, not a names bug.)
    await ev(`__lit.openMenu()`);
    await d.waitFor(`!!document.querySelector('.pgq')`, { timeout: 5000, label: 'page menu' });
    await ev(`(() => {
        const el = document.querySelector('.pgq');
        el.value = 'zz quux spaced';
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    })()`);
    await pageIs('zz quux spaced').then(() => check('switcher created "zz quux spaced"', true))
        .catch(async () => check('switcher created "zz quux spaced"', false, await docName()));

    await ev(`__lit.openMenu()`);
    await d.waitFor(`!!document.querySelector('.pgq')`, { timeout: 5000, label: 'page menu 2' });
    await ev(`(() => {
        const el = document.querySelector('.pgq');
        el.value = '=zz renamed page';
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    })()`);
    await pageIs('zz renamed page').then(() => check('rename to a spaced name worked', true))
        .catch(async () => check('rename to a spaced name worked', false, await docName()));

    // ── 2b. g on a `use game` page reaches the real start path ─────────
    // (kept last: a successful start owns keys until Esc)
    await ev(`__lit.openPage('zz-ux-game')`);
    await pageIs('zz-ux-game');
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(200, 200, 600, 'code', 'use game;\\n');
        __lit.syncCards();
    })()`);
    await d.waitFor(`__lit.cards.some((c) => c.text.startsWith('use game;'))`, { label: 'use-game card synced' });
    await ev(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'g' }))`);
    await d.frames(2); // negative check, let the keydown's status land
    const g2 = await ev(`({ status: __lit.status, on: __lit.game.on() })`);
    check('g on a use-game page is not the no-op branch', !/no game/.test(g2.status), g2.status);
    await ev(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`); // stop if it started
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
