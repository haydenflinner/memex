// Focused-card editing: typing into one card leaves every other card
// in reading view.
//   1. a click into a code card gives only that card its bar; both
//      prose cards keep their typeset bakes (no raw Typst shows)
//   2. a typed character lands in the code card
//   3. Esc: no bar anywhere, the page is back in draw mode
//   4. a click on a prose bake gives only that card its skin; a click
//      on the other prose card moves the skin there
//   5. page edit mode (Tab): a bar and a grip on every card, source
//      on none; a click into a card puts source on that card only;
//      Esc leaves the card first, then page edit mode
// Screenshots go to $LIT_SHOTS (default: the system temp dir).
import { writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const SHOTS = process.env.LIT_SHOTS || join(tmpdir(), 'focus-edit-shots');
mkdirSync(SHOTS, { recursive: true });

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1280,960'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const shot = async (name) => {
    await d.frames(3);
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    const path = join(SHOTS, `focus-edit-${name}.png`);
    writeFileSync(path, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${path}`);
};

/// What every card shows: its bar, whether it is in source view, and
/// for prose whether the bake or an editor is up.
const faces = () =>
    ev(`(() => {
        const out = {};
        for (const el of document.querySelectorAll('.cards .card[data-card-id]')) {
            out[el.dataset.cardId] = {
                bar: !!el.querySelector(':scope > .cardbar'),
                grip: !!el.querySelector(':scope > .cardgrip'),
                src: el.classList.contains('srcview'),
                editor: !!el.querySelector('.cm-editor'),
                bake: !!el.querySelector('.proseimg'),
                raw: !!el.querySelector('.proseraw'),
            };
        }
        return out;
    })()`);
const center = (sel) =>
    ev(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect();
        return r ? [r.left + r.width / 2, r.top + Math.min(r.height / 2, 14)] : null; })()`);
/// No visible element shows the prose source's markup.
const rawShown = () =>
    ev(`[...document.querySelectorAll('.cards .card.prose')].some((el) =>
        [...el.querySelectorAll('.cm-content, .proseraw')].some((n) => n.textContent.includes('#show raw')))`);

try {
    await d.boot(BASE);
    await d.openPage('zz-focus-edit');

    const [code, pa, pb] = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const code = __lit.doc.addCard(80, 200, 420, 'code', 'let speed = 3\\nspeed * 2');
        const pa = __lit.doc.addCard(80, 460, 340, 'prose',
            '#show raw: set text(size: 1.3em)\\nAlpha prose with \`code\` inside it.');
        const pb = __lit.doc.addCard(560, 460, 340, 'prose', '#show raw: set text(size: 1.3em)\\nBeta prose here.');
        __lit.doc.dirty(); __lit.syncCards();
        return [code, pa, pb];
    })()`);
    await d.waitFor(`!!__lit.cmView('${code}')`, { timeout: 10000, label: 'code editor' });
    await d.waitFor(`!!__lit.proseBmp['${pa}'] && !!__lit.proseBmp['${pb}']`, { timeout: 30000, label: 'prose bakes' });
    await ev(`__lit.centerOn(480, 420); __lit.mode = 'draw'; __lit.tool = 'cursor'; 'ok'`);
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'draw mode' });
    await shot('0-reading');

    // -- 1: a click into the code card ---------------------------------
    // r[verify app.edit.focused-card.source]
    // r[verify app.edit.focused-card.toolbar]
    // r[verify app.edit.focused-card.others-read]
    const w = await ev(`__lit.wordXY('${code}', 'speed', 1)`);
    check('found a word in the code card', !!w);
    await d.click(w[0], w[1]);
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 4000, label: 'click enters edit' });
    await d.frames(3);
    let f = await faces();
    check('the code card has its bar', f[code]?.bar, JSON.stringify(f[code]));
    check('the code card is in source view', f[code]?.src, JSON.stringify(f[code]));
    check('no prose card has a bar', !f[pa].bar && !f[pb].bar, JSON.stringify([f[pa], f[pb]]));
    check(
        'both prose cards keep their typeset bakes',
        f[pa].bake && f[pb].bake && !f[pa].editor && !f[pb].editor && !f[pa].raw && !f[pb].raw,
        JSON.stringify([f[pa], f[pb]]),
    );
    check('no raw Typst is visible', !(await rawShown()));

    // -- 2: typing lands ------------------------------------------------
    await d.type('z');
    const text = await ev(`__lit.cards.find((c) => c.id === '${code}').text`);
    check('the typed character lands in the code card', text.includes('z'), JSON.stringify(text));
    f = await faces();
    check('typing leaves the prose cards in reading view', f[pa].bake && f[pb].bake && !f[pa].bar && !f[pb].bar);
    await shot('1-code-focused');

    // -- 3: Esc ---------------------------------------------------------
    // r[verify app.edit.focused-card.leave]
    await d.key('Escape');
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'Esc leaves edit' });
    await d.frames(2);
    f = await faces();
    check('Esc: no bar anywhere', !Object.values(f).some((x) => x.bar), JSON.stringify(f));
    check('Esc: no card in source view', !Object.values(f).some((x) => x.src), JSON.stringify(f));

    // -- 4: a click on a prose bake --------------------------------------
    let at = await center(`.card[data-card-id="${pa}"] .proseimg`);
    check('found prose A on screen', !!at);
    await d.click(at[0], at[1]);
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${pa}"] .cm-editor')`, {
        timeout: 6000,
        label: 'prose A skin mounts',
    });
    await d.frames(3);
    f = await faces();
    check('prose A shows its skin and bar', f[pa].src && f[pa].editor && f[pa].bar, JSON.stringify(f[pa]));
    check('prose B keeps its bake', f[pb].bake && !f[pb].editor && !f[pb].bar, JSON.stringify(f[pb]));
    check('the code card has no bar', !f[code].bar && !f[code].src, JSON.stringify(f[code]));
    check('the caret is in prose A', await ev(`!!__lit.cmView('${pa}')?.hasFocus`));
    // the editor frame (background, border) is the focused card's alone
    const frame = await ev(`(() => {
        const cs = (id) => getComputedStyle(document.querySelector('.card[data-card-id="' + id + '"] .card-editor'));
        return { code: cs('${code}').borderTopWidth, prose: cs('${pa}').outlineStyle };
    })()`);
    check('the code card wears no editor frame', frame.code === '0px', JSON.stringify(frame));
    check('the focused prose card wears its frame', frame.prose !== 'none', JSON.stringify(frame));
    await shot('2-prose-focused');

    at = await center(`.card[data-card-id="${pb}"] .proseimg`);
    await d.click(at[0], at[1]);
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${pb}"] .cm-editor')`, {
        timeout: 6000,
        label: 'prose B skin mounts',
    });
    await d.frames(3);
    f = await faces();
    check('a click on prose B moves the skin there', f[pb].src && f[pb].editor && f[pb].bar, JSON.stringify(f[pb]));
    check('prose A goes back to its bake', f[pa].bake && !f[pa].editor && !f[pa].bar, JSON.stringify(f[pa]));
    await d.key('Escape');
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'Esc leaves prose edit' });

    // -- 5: page edit mode ----------------------------------------------
    // r[verify app.edit.focused-card.arrange]
    await ev(`document.activeElement?.blur(); 'ok'`);
    await d.key('Tab');
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 4000, label: 'Tab enters page edit' });
    await d.frames(3);
    f = await faces();
    check('page edit: a bar on every card', Object.values(f).every((x) => x.bar), JSON.stringify(f));
    check('page edit: a resize grip on every card', Object.values(f).every((x) => x.grip), JSON.stringify(f));
    check('page edit: no card in source view', !Object.values(f).some((x) => x.src), JSON.stringify(f));
    check('page edit: prose keeps its bakes', f[pa].bake && f[pb].bake && !f[pa].editor && !f[pb].editor);
    check('page edit: the Edit chip says Editing', await ev(`document.querySelector('.tb.editmode')?.classList.contains('active')`));

    at = await center(`.card[data-card-id="${pa}"] .proseimg`);
    await d.click(at[0], at[1]);
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${pa}"] .cm-editor')`, {
        timeout: 6000,
        label: 'prose A skin in page edit',
    });
    await d.frames(3);
    f = await faces();
    check('page edit: source on the clicked card only', f[pa].src && !f[pb].src && !f[code].src, JSON.stringify(f));
    check('page edit: bars stay on every card', Object.values(f).every((x) => x.bar), JSON.stringify(f));
    check('page edit: no raw Typst on the other prose card', f[pb].bake && !f[pb].editor);
    await shot('3-page-edit');

    await d.key('Escape');
    await d.frames(3);
    f = await faces();
    check('first Esc leaves the card, not page edit', (await ev(`__lit.mode`)) === 'edit' && !f[pa].src && f[pa].bake, JSON.stringify(f[pa]));
    check('bars stay after the first Esc', Object.values(f).every((x) => x.bar));
    await d.key('Escape');
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 4000, label: 'second Esc leaves page edit' });
    await d.frames(2);
    f = await faces();
    check('second Esc: no bar anywhere', !Object.values(f).some((x) => x.bar), JSON.stringify(f));
    await shot('4-reading-again');
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'focus_edit: ok' : 'focus_edit: FAIL');
process.exit(ok ? 0 : 1);
