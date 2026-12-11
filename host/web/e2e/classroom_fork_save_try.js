// Edits right after a fork reach the page, and the bar never says
// "Saved" for text the page does not hold (classroom dogfood 2026-12-10,
// Jordan's P0).
//
// Jordan forked a shared template, renamed the copy in the top bar, and
// typed a whole function into the code card. The editor showed it, the
// bar said "Saved", the checks never ran, and a reload threw it all away.
// The cause: the card list is keyed by card id, a fork keeps every card
// id, so the template's editor views stayed mounted on the fork, still
// tied to the template's Doc, and `onCardUpdate` dropped every change.
//
// The script does Jordan's steps with real input: fork, rename the title
// in the bar, type keys, insert text the way an IME or dictation does
// (`Input.insertText`), then reloads and reads the stored page.
//
// r[verify app.save.fork-editors] r[verify app.save.honest-label] r[verify app.fork.name]
//
//     node e2e/classroom_fork_save_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const js = JSON.stringify;
const STUB = 'let answer = "" // TODO';

const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const codeCard = () => ev(`__lit.doc.cards().find((c) => c.kind === 'code')?.id ?? null`);
const stored = () => ev(`__lit.doc.cards().find((c) => c.kind === 'code')?.text ?? null`);
const label = () => ev(`document.querySelector('.db-status-text')?.textContent.trim() ?? null`);
// Put the caret at the end of the code card, the way
// durability_reload_crash_recovery.js does: press the card if its editor
// is not mounted, then hold the caret at the end for a few frames.
const caretToEnd = async (id) => {
    if (!(await ev(`!!__lit.cmView(${js(id)})`))) {
        await d.clickQuery(`document.querySelector('.card[data-card-id=${js(id)}]')`);
    }
    await d.waitFor(`!!__lit.cmView(${js(id)})`, { timeout: 15000, label: `editor of ${id}` });
    const atEnd = `(() => { const v = __lit.cmView(${js(id)}); if (!v) return false; if (!v.hasFocus) v.focus(); if (v.state.selection.main.head !== v.state.doc.length) { v.dispatch({ selection: { anchor: v.state.doc.length } }); return false; } return true; })()`;
    await d.waitFor(atEnd, { timeout: 10000, label: `caret at the end of ${id}` });
    await d.frames(3);
    await d.waitFor(atEnd, { timeout: 10000, label: `caret still at the end of ${id}` });
};

try {
    await d.boot(BASE);
    await d.openPage('classroom-fork-save');
    await ev(`(() => { const id = __lit.doc.addCard(48, 140, 640, 'code', ${js(STUB)});
        for (const c of __lit.doc.cards()) if (c.id !== id && !c.text.trim()) __lit.doc.deleteCard(c.id);
        __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards(); })()`);
    const tplId = await ev('__lit.doc.id');
    const cardId = await codeCard();
    await caretToEnd(cardId);
    check('the template card mounts an editor', !!cardId);
    await ev(`(() => {
        window.__tplCardEl = document.querySelector('.card[data-card-id=${js(cardId)}]');
        window.__tplCmView = __lit.cmView(${js(cardId)});
    })()`);

    // ── fork, the way ⌘K → fork does ──
    await ev('__lit.branch()');
    await d.waitFor(`__lit.doc.id !== ${js(tplId)}`, { timeout: 15000, label: 'the fork opens' });
    const forkId = await ev('__lit.doc.id');
    check('the fork keeps the card id', (await codeCard()) === cardId, await codeCard());
    await d.waitFor(`!!document.querySelector('.card[data-card-id=${js(cardId)}]')`, { timeout: 10000, label: 'fork card mounts' });
    const freshMount = await ev(`(() => {
        const el = document.querySelector('.card[data-card-id=${js(cardId)}]');
        const v = __lit.cmView(${js(cardId)});
        return el !== window.__tplCardEl && (!v || v !== window.__tplCmView);
    })()`);
    check('fork mounts a fresh card DOM element & editor view (by-construction pageId:cardId key)', freshMount);
    const forkName = await ev('__lit.doc.name()');
    check('a fork is not named upstream-…', !/^upstream-/.test(forkName), forkName);

    // ── rename the copy in the top bar ──
    await d.clickEl('.db-title');
    const typed = await ev(`document.querySelector('.db-title').value.length`);
    await d.key('End');
    for (let i = 0; i < typed; i++) await d.key('Backspace');
    await d.typeKeys('jordan hw1');
    await d.key('Enter');
    await d.waitFor(`document.querySelector('.db-title')?.value === 'jordan hw1'`, { timeout: 5000, label: 'title shows' });
    // r[verify app.fork.rename-slug]
    await d.waitFor(`__lit.doc.name() === 'jordan-hw1'`, { timeout: 5000, label: 'the page name follows the title' }).catch(() => {});
    check('renaming a fork renames its page (and its address)', (await ev('__lit.doc.name()')) === 'jordan-hw1', await ev('__lit.doc.name()'));

    // ── type with keys, then insert like an IME ──
    await caretToEnd(cardId);
    await d.typeKeys(' x');
    await d.send('Input.insertText', { text: '\nlet typed_by_ime = 42' });
    await d.waitFor(`(__lit.doc.cards().find((c) => c.kind === 'code')?.text ?? '').includes('typed_by_ime = 42')`, {
        timeout: 5000,
        label: 'inserted text reaches the doc',
    }).catch(() => {});
    const after = await stored();
    check('key presses after a fork reach the stored page', /TODO x/.test(after ?? ''), js(after));
    check('Input.insertText after a fork reaches the stored page', /typed_by_ime = 42/.test(after ?? ''), js(after));
    check('the edit lands on the fork, not the template', (await ev('__lit.doc.id')) === forkId);

    // ── the bar is honest ──
    await d.waitFor(`document.querySelector('.db-status-text')?.textContent.trim() === 'Saved'`, {
        timeout: 8000,
        label: 'the bar settles on Saved',
    }).catch(() => {});
    check('the bar says Saved once the page holds the edit', (await label()) === 'Saved', await label());
    const mismatch = await ev(`(() => {
        const v = document.querySelector('.card[data-card-id=${js(cardId)}] .cm-content')?.innerText ?? '';
        return v.includes('typed_by_ime = 42') !== (__lit.doc.cards().find((c) => c.kind === 'code')?.text ?? '').includes('typed_by_ime = 42');
    })()`);
    check('the editor and the stored page agree', !mismatch);
    await d.waitForIdle();

    // ── reload: the page keeps it ──
    await d.navigate(`${BASE}#/${encodeURIComponent(await ev('__lit.doc.name()'))}`);
    await d.waitForApp();
    await d.waitFor(`__lit.doc?.id === ${js(forkId)}`, { timeout: 20000, label: 'the fork reopens' });
    const reloaded = await stored();
    check('after a reload the fork still holds the typed and inserted text', /TODO x/.test(reloaded ?? '') && /typed_by_ime = 42/.test(reloaded ?? ''), js(reloaded));
    check('after a reload the title is kept', (await ev(`document.querySelector('.db-title')?.value ?? ''`)) === 'jordan hw1');
} catch (e) {
    console.log(`  FAIL ${e instanceof Error ? e.stack : e}`);
    fails++;
} finally {
    await d.close();
    await closeVite();
}
console.log(fails ? `classroom_fork_save_try: ${fails} failed` : 'classroom_fork_save_try: all ok');
process.exit(fails ? 1 : 0);
