// Zero lost keystrokes. Rapid edits to code and prose cards, card
// adds, deletes and moves, a drawing stroke and a layer, each followed
// at once (no settle, no wait for the 400 ms save debounce) by a
// reload, a tab close, or a renderer crash. After each, the page must
// come back with every keystroke, every card, the title, and a Loro
// doc that loads.
//
// Then two tabs in one Chrome profile (shared IndexedDB and
// localStorage): tab 1 renames one page while tab 2 types into another,
// and both tabs type into the same page; neither tab may clobber the
// other's page list, title or edits, before or after a reload.
//
//     node e2e/durability_reload_crash_recovery.js
//
// r[verify app.pages.title-durable]
// r[verify store.save.commit-now]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checker, openTab, closeTab, reload, rebooted, appErrors, sleep } from './durability_kit.js';

const { base, close: closeVite } = await serve();
const profile = mkdtempSync(join(tmpdir(), 'durability-reload-'));
const { check, done } = checker('durability_reload_crash_recovery');
const root = await Driver.launch({ headless: true, profile, args: ['--window-size=1400,900'] });
let d = root;
const js = JSON.stringify;
const tabs = [];

/// A fresh page `slug` in edit mode with no cards.
const freshPage = async (tab, slug) => {
    await tab.eval(`__lit.openPage(${js(slug)})`, true);
    await tab.waitFor(`__lit.doc?.name() === ${js(slug)}`, { timeout: 30000, label: `page ${slug}` });
    await tab.eval(`(() => { __lit.mode = 'edit'; for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);
    await tab.waitForIdle();
};

/// Add a card through the doc (the API the app's own tools call).
const addCard = (tab, x, y, kind, text) =>
    tab.eval(`(() => { const id = __lit.doc.addCard(${x}, ${y}, 420, ${js(kind)}, ${js(text)}); __lit.doc.dirty(); __lit.syncCards(); return id; })()`);

/// Focus card `id`'s editor with the caret at the end, then type `text`
/// with real key input, `chunk` characters per insert (fast typing).
const typeInto = async (tab, id, text, { chunk = 3 } = {}) => {
    // a prose card mounts its editor when pressed; a code card has one
    if (!(await tab.eval(`!!__lit.cmView(${js(id)})`))) {
        await tab.clickQuery(`document.querySelector('.card[data-card-id=${js(id)}]')`);
    }
    await tab.waitFor(`!!__lit.cmView(${js(id)})`, { timeout: 15000, label: `editor of ${id}` });
    // the editor may still place its own caret as it mounts: settle
    // the caret at the end, and hold it there for a few frames
    const atEnd = `(() => { const v = __lit.cmView(${js(id)}); if (!v) return false; if (!v.hasFocus) v.focus(); if (v.state.selection.main.head !== v.state.doc.length) { v.dispatch({ selection: { anchor: v.state.doc.length } }); return false; } return true; })()`;
    await tab.waitFor(atEnd, { timeout: 10000, label: `caret at the end of ${id}` });
    await tab.frames(3);
    await tab.waitFor(atEnd, { timeout: 10000, label: `caret still at the end of ${id}` });
    for (let i = 0; i < text.length; i += chunk) await tab.send('Input.insertText', { text: text.slice(i, i + chunk) });
};

const cardText = (tab, id) => tab.eval(`__lit.doc.cards().find((c) => c.id === ${js(id)})?.text ?? null`);
const cardIds = (tab) => tab.eval(`__lit.doc.cards().map((c) => c.id).sort()`);

/// Reload with nothing settled: the reload is sent right after the edit.
const hardReload = async (tab) => {
    await tab.eval('window.__preReload = 1');
    await tab.send('Page.reload', {});
    await rebooted(tab);
};

/// The doc loads from storage and re-exports cleanly (not corrupted).
const docSound = (tab) =>
    tab.eval(`(() => { try { const b = __lit.doc.page.save(); return b.byteLength > 0 && Array.isArray(__lit.doc.cards()); } catch (e) { return 'corrupt: ' + e.message; } })()`);

try {
    await d.boot(`${base}?nomint`);

    // ── 1. a code card, typed fast, reloaded at once ───────────────
    await freshPage(d, 'rc-code');
    const code = await addCard(d, 80, 80, 'code', '');
    const CODE = 'fn total(xs: [int]) -> int {\n    xs.sum()\n}\ncheck total([1, 2, 3]) == 6\n';
    await typeInto(d, code, CODE);
    await hardReload(d);
    await d.openPage('rc-code');
    check('code: every keystroke survives a reload sent right after typing', (await cardText(d, code)) === CODE, js(await cardText(d, code)));
    check('code: the doc loads sound', (await docSound(d)) === true, String(await docSound(d)));

    // ── 2. a prose card, typed fast, reloaded at once ──────────────
    await freshPage(d, 'rc-prose');
    const prose = await addCard(d, 80, 80, 'prose', '= Notes\n');
    const PROSE = 'Buy milk, eggs and *bread*.\nCall the plumber before 5.\n';
    await typeInto(d, prose, PROSE, { chunk: 1 });
    // what the editor shows the instant before the reload is the truth
    const shownProse = await d.eval(`__lit.cmView(${js(prose)})?.state.doc.toString()`);
    check('prose: the editor shows every keystroke', shownProse.startsWith('= Notes\n' + PROSE.trimEnd()), js(shownProse));
    await hardReload(d);
    await d.openPage('rc-prose');
    check('prose: every keystroke survives a reload sent right after typing', (await cardText(d, prose)) === shownProse, `${js(await cardText(d, prose))} vs shown ${js(shownProse)}`);

    // ── 3. card adds, a delete and a move, reloaded at once ────────
    await freshPage(d, 'rc-cards');
    const ids = [];
    for (let i = 0; i < 6; i++) ids.push(await addCard(d, 80 + (i % 3) * 460, 80 + Math.floor(i / 3) * 300, i % 2 ? 'prose' : 'code', `// card ${i}\n`));
    await d.eval(`(() => { __lit.doc.deleteCard(${js(ids[1])}); __lit.doc.deleteCard(${js(ids[4])}); __lit.doc.setCardRect(${js(ids[5])}, 1400, 900, 420, 200); __lit.doc.dirty(); __lit.syncCards(); })()`);
    const want = [ids[0], ids[2], ids[3], ids[5]].sort();
    await hardReload(d);
    await d.openPage('rc-cards');
    check('cards: adds and deletes survive a reload sent at once', js(await cardIds(d)) === js(want), `${js(await cardIds(d))} want ${js(want)}`);
    const moved = await d.eval(`(() => { const c = __lit.doc.cards().find((c) => c.id === ${js(ids[5])}); return c ? [c.x, c.y] : null; })()`);
    check('cards: the move survives', js(moved) === js([1400, 900]), js(moved));
    const texts = await d.eval(`__lit.doc.cards().map((c) => c.text).sort()`);
    check('cards: no duplicate or missing card text', js(texts) === js(['// card 0\n', '// card 2\n', '// card 3\n', '// card 5\n']), js(texts));

    // ── 4. a drawing stroke and a named layer, reloaded at once ────
    await freshPage(d, 'rc-ink');
    await d.eval(`__lit.doc.addLayer('rc-layer', 'Sketch layer'); __lit.doc.dirty()`);
    await d.eval(`(() => { __lit.tool = 'draw'; __lit.pen?.reset?.(); })()`);
    const at = await d.eval(`(() => { const r = document.querySelector('.canvas-wrap canvas').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    const strokes0 = await d.eval(`__lit.doc.strokes().length`);
    await d.stroke(Array.from({ length: 10 }, (_, i) => [at[0] - 80 + i * 16, at[1] + Math.sin(i) * 12]));
    await d.waitFor(`__lit.doc.strokes().length > ${strokes0}`, { timeout: 10000, label: 'stroke landed in the doc' });
    const strokes1 = await d.eval(`__lit.doc.strokes().length`);
    await hardReload(d);
    await d.openPage('rc-ink');
    const ink = await d.eval(`({ strokes: __lit.doc.strokes().length, layers: __lit.doc.layers().map((l) => l.id) })`);
    check('ink: the stroke survives a reload sent at once', ink.strokes === strokes1, js(ink));
    check('ink: the new layer survives', ink.layers.includes('rc-layer'), js(ink));

    // ── 5. type, close the tab at once, open a new tab ─────────────
    await freshPage(d, 'rc-close');
    const cl = await addCard(d, 80, 80, 'code', '');
    const CLOSE = 'let answer = 42\n';
    await typeInto(d, cl, CLOSE, { chunk: 2 });
    const t2 = await openTab(d);
    await closeTab(d);
    d = t2;
    tabs.push(t2);
    await d.boot(`${base}?nomint`);
    await d.openPage('rc-close');
    check('close: every keystroke survives a tab closed right after typing', (await cardText(d, cl)) === CLOSE, js(await cardText(d, cl)));

    // ── 6. renderer crash: what was saved stays, the doc loads ─────
    await freshPage(d, 'rc-crash');
    const cr = await addCard(d, 80, 80, 'code', '');
    await typeInto(d, cr, 'let saved = 1\n');
    await d.waitForIdle();
    await d.eval(`__lit.doc.flush()`);
    await d.waitForIdle();
    await d.send('Page.crash').catch(() => {});
    await sleep(500);
    const t3 = await openTab(d);
    tabs.push(t3);
    await closeTab(d).catch(() => {});
    d = t3;
    await d.boot(`${base}?nomint`);
    await d.openPage('rc-crash');
    check('crash: a saved edit survives a renderer crash', (await cardText(d, cr)) === 'let saved = 1\n', js(await cardText(d, cr)));
    check('crash: the doc loads sound after a crash', (await docSound(d)) === true, String(await docSound(d)));
    const pages = await d.eval(`__lit.pages.map((p) => p.name ?? p)`);
    for (const slug of ['rc-code', 'rc-prose', 'rc-cards', 'rc-ink', 'rc-close', 'rc-crash'])
        check(`crash: the page list still has ${slug}`, pages.includes(slug), js(pages));

    // ── 7. two tabs, one profile: rename here, type there ──────────
    await freshPage(d, 'mt-one');
    await freshPage(d, 'mt-two');
    const B = await openTab(d);
    tabs.push(B);
    await B.boot(`${base}?nomint`);
    await B.openPage('mt-two');
    await d.openPage('mt-one');
    const two = await addCard(B, 80, 80, 'code', '');
    // tab 1 renames mt-one through the header field while tab 2 types
    await d.waitForEl('.db-title', { visible: true });
    await d.clickEl('.db-title');
    await d.key('End');
    for (let i = 0; i < 10; i++) await d.key('Backspace');
    await Promise.all([d.typeKeys('Alpha Doc', { cps: 60 }), typeInto(B, two, 'tab two was here', { chunk: 1 })]);
    await d.key('Enter');
    await Promise.all([d.waitForIdle(), B.waitForIdle()]);
    await sleep(600); // the shelf's carry write and the tab bus settle
    await Promise.all([reload(d), reload(B)]);
    for (const [name, tab] of [['tab 1', d], ['tab 2', B]]) {
        await tab.openPage('mt-one');
        const t = await tab.eval(`({ meta: __lit.doc.page.metaGet('title') ?? '', field: document.querySelector('.db-title')?.value })`);
        check(`multi-tab: ${name} sees mt-one titled "Alpha Doc"`, t.meta === 'Alpha Doc' && t.field === 'Alpha Doc', js(t));
        await tab.openPage('mt-two');
        const txt = await cardText(tab, two);
        check(`multi-tab: ${name} has tab 2's typing on mt-two`, txt === 'tab two was here', js(txt));
        const list = await tab.eval(`__lit.pages.map((p) => p.name ?? p)`);
        check(`multi-tab: ${name}'s page list keeps every page`, ['rc-code', 'rc-close', 'mt-one', 'mt-two'].every((s) => list.includes(s)), js(list));
    }

    // ── 8. two tabs, one page, both typing ─────────────────────────
    await freshPage(d, 'mt-same');
    const left = await addCard(d, 80, 80, 'code', '');
    const right = await addCard(d, 560, 80, 'code', '');
    await d.waitForIdle();
    await B.openPage('mt-same');
    const ids2 = [await d.eval('__lit.doc.id'), await B.eval('__lit.doc.id')];
    check('same page: tab 2 opens the page tab 1 made (one doc, not a second page of that name)', ids2[0] === ids2[1], js(ids2));
    await B.waitFor(`__lit.doc.cards().length === 2`, { timeout: 15000, label: 'tab 2 sees both cards' });
    await Promise.all([typeInto(d, left, 'left side', { chunk: 1 }), typeInto(B, right, 'right side', { chunk: 1 })]);
    const conv = `(() => { const t = (id) => __lit.doc.cards().find((c) => c.id === id)?.text; return t(${js(left)}) === 'left side' && t(${js(right)}) === 'right side'; })()`;
    await d.waitFor(conv, { timeout: 15000, label: 'tab 1 has both edits' }).catch(() => {});
    await B.waitFor(conv, { timeout: 15000, label: 'tab 2 has both edits' }).catch(() => {});
    check('same page: tab 1 merged both tabs\' typing live', await d.eval(conv), js(await d.eval(`__lit.doc.cards().map((c) => c.text)`)));
    check('same page: tab 2 merged both tabs\' typing live', await B.eval(conv), js(await B.eval(`__lit.doc.cards().map((c) => c.text)`)));
    await Promise.all([hardReload(d), hardReload(B)]);
    await d.openPage('mt-same');
    await B.openPage('mt-same');
    check('same page: both edits survive reloading both tabs (tab 1)', await d.eval(conv), js(await d.eval(`__lit.doc.cards().map((c) => c.text)`)));
    check('same page: both edits survive reloading both tabs (tab 2)', await B.eval(conv), js(await B.eval(`__lit.doc.cards().map((c) => c.text)`)));
    check('same page: still exactly two cards', (await d.eval(`__lit.doc.cards().length`)) === 2, String(await d.eval(`__lit.doc.cards().length`)));

    for (const [name, tab] of [['tab 1', d], ['tab 2', B]]) {
        const errs = appErrors(tab);
        check(`${name}: no app errors in the console`, errs.length === 0, errs.slice(0, 4).join(' | '));
    }
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    for (const t of tabs) await t.close().catch(() => {});
    await root.close().catch(() => {});
    rmSync(profile, { recursive: true, force: true });
    closeVite();
}
done();
