// Document desk flows, driven the way a person drives them.
//
// 1. A fresh boot lands on the Document desk; the format bar shows in
//    Edit and hides in Read.
// 2. Pages: the Drive picker makes a page from its search box, makes an
//    "untitled" page from New page, filters, clears and selects, and the
//    command menu deletes a page. A page made in the Document desk starts
//    with a prose card, so the first sentence typed is typeset.
// 3. Prose and live `#m.*` bindings: a Lina cell from the format bar sets
//    a value, the prose reads it, and an edit to the cell re-bakes it.
// 4. The format bar: Caption (10pt light) to Title (24pt) bake in size
//    order, alignment wraps the line in `#align(..)`, Bold, Italic,
//    Underline, Code, bullet and numbered lists, and Quote.
// 5. Print parity: browser print media keeps the sheet and hides the
//    chrome, body prose is the 14pt of an explicit `#text(size: 14pt)`,
//    and a size override keeps its size; ⌘P builds the print sheet from
//    the same bakes.
//
// Run: LIT_BASE=http://127.0.0.1:PORT/ node e2e/flows_desks_document.js
import { startApp, ev, sleep, reporter, realErrors, clickDesk, clickMode, shot } from './flows_lib.js';

const R = reporter('flows_desks_document');
const stamp = Date.now().toString(36);
const NAME = `flowsdoc-${stamp}`;

const app = await startApp({});
const d = app.d;

const cardsJson = () => ev(d, `JSON.stringify(__lit.cards.map((c) => ({ id: c.id, kind: c.kind, text: c.text })))`).then(JSON.parse);
const pageName = () => ev(d, `__lit.doc?.name?.() ?? ''`);
const rowNames = () => ev(d, `[...document.querySelectorAll('[data-testid=drive-picker] .dp-row .dp-name')].map((e) => e.textContent.trim())`);

async function openDrive() {
    await d.clickQuery(`document.querySelector('[aria-label$="pages and shelves"]')`);
    await d.waitFor(`!!document.querySelector('[data-testid=drive-picker]') && document.activeElement?.matches('.dp-search')`, { timeout: 8000, label: 'drive picker open with search focused' }).catch(async (e) => {
        // name the element that holds the focus instead
        const a = await ev(d, `(() => { const a = document.activeElement; return a ? a.tagName + '.' + [...a.classList].join('.') + ' in ' + (a.closest('[data-card-id]')?.dataset.cardId ?? a.parentElement?.className ?? '') : 'none'; })()`).catch(() => '?');
        throw new Error(`${e.message}; focus is on ${a}`);
    });
}

async function typeSearch(text) {
    await d.typeKeys(text, { cps: 40 });
    await d.waitFor(`document.querySelector('.dp-search')?.value === ${JSON.stringify(text)}`, { timeout: 3000, label: 'search text' });
    await d.frames(2);
}

async function clearSearch() {
    const n = await ev(d, `document.querySelector('.dp-search')?.value.length ?? 0`);
    for (let i = 0; i < n; i++) await d.key('Backspace');
    await d.waitFor(`document.querySelector('.dp-search')?.value === ''`, { timeout: 3000, label: 'search cleared' });
    await d.frames(2);
}

async function waitPage(name) {
    await d.waitFor(`__lit.doc?.name?.() === ${JSON.stringify(name)} && !document.querySelector('[data-testid=drive-picker]')`, { timeout: 30000, label: `page ${name}` });
    await sleep(400);
}

// Open a card's editor with a real click on its body; resolves when the
// card's CodeMirror has focus.
async function openCard(id) {
    const focused = () => ev(d, `document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(id)} && !!document.activeElement.closest('.cm-editor')`);
    if (await focused()) return;
    // A blank page wears a "start typing" hint over its first card.
    if (await ev(d, `!!document.querySelector('.blankhint')?.offsetParent`)) {
        await d.clickQuery(`document.querySelector('.blankhint')`);
        await d.waitFor(`document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(id)}`, { timeout: 4000, label: 'blank hint opens the first card' });
        await d.frames(2);
        return;
    }
    const sel = `document.querySelector('.card[data-card-id="${id}"] .cm-content') || document.querySelector('.card[data-card-id="${id}"]')`;
    await d.clickQuery(sel);
    try {
        await d.waitFor(`document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(id)}`, { timeout: 3000 });
    } catch {
        const r = await ev(d, `(() => { const r = (${sel}).getBoundingClientRect(); return [r.left + 20, r.top + Math.min(12, r.height / 2)]; })()`);
        await d.click(r[0], r[1], { clickCount: 2 });
        await d.waitFor(`document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(id)}`, { timeout: 4000, label: `editor of ${id} focused` });
    }
    await d.frames(2);
}

async function leaveCard() {
    await d.key('Escape');
    await d.frames(2);
    if (await ev(d, `!!document.activeElement?.closest('.cm-editor')`)) {
        await d.key('Escape');
        await d.frames(2);
    }
}

const cardText = (id) => ev(d, `__lit.cards.find((c) => c.id === ${JSON.stringify(id)})?.text ?? null`);
const bakeOf = (id) => ev(d, `(() => { const b = __lit.proseBmp[${JSON.stringify(id)}]; return b ? { h: b.h, w: b.w, key: String(b.key ?? ''), sr: b.sr ?? '', svg: !!b.svg } : null; })()`);

// Full Chrome keeps a native popup open until Enter. Headless shell can
// commit on the type-ahead key and immediately focus the card.
async function pickStyle(value, key) {
    await d.clickQuery(`document.querySelector('[data-testid=doc-style-select]')`);
    await d.waitFor(`document.activeElement?.matches('[data-testid=doc-style-select]')`, { timeout: 3000, label: 'style select focused' });
    if (await ev(d, `document.activeElement?.matches('select:open')`)) {
        await d.key('Home');
        for (let i = 0; i < ['caption', 'small', 'body', 'subhead', 'title'].indexOf(value); i++) await d.key('ArrowDown');
        await d.key('Enter');
    } else {
        await d.key(key);
    }
    await d.waitFor(`document.querySelector('[data-testid=doc-style-select]')?.value === ${JSON.stringify(value)} && !!document.activeElement?.closest('.card .cm-editor')`, { timeout: 3000, label: `style ${value} returned focus to the editor` });
    await d.key('ArrowLeft');
    await d.frames(2);
}

async function pressBar(label) {
    await d.clickQuery(`document.querySelector('.doc-fmtbar [aria-label=${JSON.stringify(label)}], [aria-label="Document formatting and insert"] [aria-label=${JSON.stringify(label)}]')`);
    await d.frames(2);
}

// Caret to the end of the card's last line, then select `n` characters
// leftwards with Shift+ArrowLeft.
async function selectTail(n) {
    await d.key('End', { modifiers: 4 /* meta */ });
    await d.key('End');
    for (let i = 0; i < n; i++) await d.key('ArrowLeft', { modifiers: 8 /* shift */ });
    await d.frames(1);
}

async function replaceCard(id, text) {
    await ev(d, `(() => { const c = __lit.cards.find((k) => k.id === ${JSON.stringify(id)}); __lit.doc.spliceCard(c.id, 0, c.text.length, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); })()`);
    await d.waitFor(`__lit.cards.find((k) => k.id === ${JSON.stringify(id)})?.text === ${JSON.stringify(text)}`, { timeout: 3000 });
}

try {
    // ---------------------------------------------------------------
    R.section('fresh boot');
    R.ok('a fresh boot lands on the Document desk', (await ev(d, `__lit.deskUi.get()`)) === 'document', await ev(d, `__lit.deskUi.get()`));
    R.ok('a page is open', !!(await pageName()), await pageName());
    await clickMode(d, 'read');
    R.ok('Read hides the format bar', !(await ev(d, `!!document.querySelector('[aria-label="Document formatting and insert"]')?.offsetParent`)));
    await clickMode(d, 'edit');
    await d.waitFor(`!!document.querySelector('[aria-label="Document formatting and insert"]')?.offsetParent`, { timeout: 8000, label: 'format bar mounted' });
    R.ok('Edit shows the format bar', true);
    const groups = await ev(d, `[...document.querySelectorAll('[aria-label="Document formatting and insert"] [role=group]')].map((g) => g.getAttribute('aria-label'))`);
    for (const g of ['History', 'Text style and size', 'Inline formatting', 'Lists and quotes', 'Alignment', 'Links', 'Insert blocks'])
        R.ok(`format bar has the ${g} group`, groups.includes(g), groups);

    // ---------------------------------------------------------------
    R.section('pages');
    await openDrive();
    const totalRows = (await rowNames()).length;
    R.ok('the Drive picker lists pages', totalRows > 0, totalRows);
    await typeSearch(NAME);
    R.ok('an unknown name lists no pages', (await rowNames()).length === 0 && (await ev(d, `!!document.querySelector('.dp-empty')`)), await rowNames());
    R.ok('an unknown name offers Create', (await ev(d, `document.querySelector('.dp-create-q')?.textContent.trim()`)) === `Create "${NAME}"`);
    await d.clickQuery(`document.querySelector('.dp-create-q')`);
    await waitPage(NAME);
    R.ok('Create opens the new page', (await pageName()) === NAME);
    let cards = await cardsJson();
    R.ok('a page made in the Document desk starts with a prose card', cards.length === 1 && cards[0].kind === 'prose', cards);
    const first = cards[0].id;

    // A writer clicks the empty page and writes.
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${first}"]')`, { timeout: 5000, label: 'first card shown' });
    await openCard(first);
    await d.typeKeys('Dear Sam, thanks for the map', { cps: 40 });
    await d.type('.');
    await d.waitFor(`__lit.cards.find((c) => c.id === ${JSON.stringify(first)})?.text === 'Dear Sam, thanks for the map.'`, { timeout: 4000, label: 'typed text in the card' });
    R.ok('typing m, b, w or l in prose fires no hotkey', (await ev(d, `__lit.deskUi.get() === 'document' && !document.querySelector('.graphview, .pagegraph')`)));
    R.ok('a sentence in the first card shows no Lina error', !(await ev(d, `!!document.querySelector('.card[data-card-id="${first}"] .cm-errline')`)));
    await leaveCard();
    await d.waitFor(`(__lit.proseBmp[${JSON.stringify(first)}]?.sr ?? '').includes('Dear Sam')`, { timeout: 20000, label: 'sentence typeset' });
    R.ok('the sentence is typeset as prose', true);
    R.ok('the screen-reader twin holds only the card text', (await bakeOf(first)).sr.trim() === 'Dear Sam, thanks for the map.', (await bakeOf(first)).sr.slice(0, 120));

    // New page → untitled
    await openDrive();
    await d.clickQuery(`document.querySelector('.dp-new-btn')`);
    await d.waitFor(`/^untitled(-\\d+)?$/.test(__lit.doc?.name?.() ?? '') && !document.querySelector('[data-testid=drive-picker]')`, { timeout: 30000, label: 'untitled page' });
    const untitled = await pageName();
    R.ok('New page opens an untitled page', /^untitled(-\d+)?$/.test(untitled), untitled);
    cards = await cardsJson();
    R.ok('the untitled page starts with a prose card', cards.length === 1 && cards[0].kind === 'prose', cards);

    // Filter, clear, select.
    await openDrive();
    const allRows = (await rowNames()).length;
    await typeSearch(NAME);
    let rows = await rowNames();
    R.ok('search filters to the named page', rows.length >= 1 && rows.length < allRows && rows.every((r) => r.toLowerCase().includes(NAME)), { rows, allRows });
    await clearSearch();
    R.ok('clearing the search lists every page again', (await rowNames()).length === allRows, { now: (await rowNames()).length, allRows });
    await typeSearch(NAME);
    await d.clickQuery(`[...document.querySelectorAll('[data-testid=drive-picker] .dp-row')].find((a) => a.querySelector('.dp-name')?.textContent.trim() === ${JSON.stringify(NAME)})`);
    await waitPage(NAME);
    R.ok('selecting a row switches to that page', (await pageName()) === NAME);

    // Keyboard selection: search, Enter opens the highlighted row.
    await openDrive();
    await typeSearch(untitled);
    await d.key('Enter');
    await waitPage(untitled);
    R.ok('Enter in the search opens the highlighted page', (await pageName()) === untitled);

    // Delete the untitled page from the command menu.
    await d.clickQuery(`document.querySelector('.df-cmd')`);
    await d.waitFor(`document.activeElement?.matches('.cmdq')`, { timeout: 4000, label: 'command menu open' });
    await d.typeKeys('delete this page', { cps: 40 });
    await d.waitFor(`[...document.querySelectorAll('.cmdrow.sel')].some((r) => /delete this page/.test(r.textContent))`, { timeout: 3000, label: 'delete row selected' });
    await d.key('Enter');
    await d.waitFor(`(__lit.doc?.name?.() ?? '') !== ${JSON.stringify(untitled)}`, { timeout: 20000, label: 'page left after delete' });
    await openDrive();
    await typeSearch(untitled);
    rows = await rowNames();
    R.ok('a deleted page leaves the page list', !rows.includes(untitled), rows);
    await clearSearch();
    await typeSearch(NAME);
    await d.key('Enter');
    await waitPage(NAME);

    // ---------------------------------------------------------------
    R.section('prose and #m bindings');
    const before = new Set((await cardsJson()).map((c) => c.id));
    await pressBar('Insert Formula');
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'code' && !${JSON.stringify([...before])}.includes(c.id))`, { timeout: 5000, label: 'Lina cell inserted' });
    const cell = (await cardsJson()).find((c) => c.kind === 'code' && !before.has(c.id)).id;
    await d.waitFor(`document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(cell)}`, { timeout: 4000, label: 'Lina cell focused' });
    R.ok('Insert Formula focuses the new Lina cell', true);
    await d.typeKeys('let rent = 1200', { cps: 40 });
    await leaveCard();
    await d.waitFor(`__lit.liveEnv?.rent === 1200`, { timeout: 20000, label: 'rent in the live env' });
    R.ok('the cell runs and its value reaches the live env', true);
    await openCard(first);
    await d.key('End', { modifiers: 4 });
    await d.key('End');
    await d.typeKeys(' Rent is ', { cps: 40 });
    await d.type('#');
    await d.typeKeys('m', { cps: 40 });
    await d.type('.');
    await d.typeKeys('rent a month', { cps: 40 });
    await d.type('.');
    await leaveCard();
    await d.waitFor(`(__lit.proseBmp[${JSON.stringify(first)}]?.sr ?? '').includes('Rent is')`, { timeout: 20000, label: 'binding prose baked' });
    const bake1 = await bakeOf(first);
    R.ok('prose with #m.rent typesets', bake1 && bake1.svg && (await ev(d, `!!document.querySelector('.card[data-card-id="${first}"] .proseimg')`)), bake1);
    R.ok('typing # and m in prose fires no hotkey', (await ev(d, `__lit.deskUi.get()`)) === 'document');
    await openCard(cell);
    await d.key('End');
    for (let i = 0; i < 4; i++) await d.key('Backspace');
    await d.typeKeys('1350', { cps: 40 });
    await leaveCard();
    await d.waitFor(`__lit.liveEnv?.rent === 1350`, { timeout: 20000, label: 'rent edited' });
    await d.waitFor(`String(__lit.proseBmp[${JSON.stringify(first)}]?.key ?? '') !== ${JSON.stringify(bake1.key)}`, { timeout: 20000, label: 'prose re-baked' });
    R.ok('an edit to the cell re-bakes the bound prose', true);

    // ---------------------------------------------------------------
    R.section('format bar');
    // One single-line card per measurement keeps the bake height clean.
    const styleCard = await ev(d, `__lit.doc.addCard(60, 700, 560, 'prose', 'Style line')`);
    await ev(d, `(__lit.doc.dirty(), __lit.syncCards(), __lit.kick?.())`);
    await d.waitFor(`!!__lit.proseBmp[${JSON.stringify(styleCard)}]`, { timeout: 20000, label: 'style card baked' });
    const WANT = {
        caption: '#text(size: 10pt, weight: "light")[Style line]',
        small: '#text(size: 12pt)[Style line]',
        body: 'Style line',
        subhead: '#text(size: 18pt, weight: "semibold")[Style line]',
        title: '#text(size: 24pt, weight: "bold")[Style line]',
    };
    // Small then `s` again cycles on to Subhead.
    const TYPED = { caption: 'c', small: 's', subhead: 's', body: 'b', title: 't' };
    const heights = {};
    for (const preset of ['caption', 'small', 'subhead', 'body', 'title']) {
        await openCard(styleCard);
        const prevKey = (await bakeOf(styleCard))?.key ?? '';
        await pickStyle(preset, TYPED[preset]);
        const t = await cardText(styleCard);
        R.ok(`${preset} writes its Typst`, t === WANT[preset], t);
        await leaveCard();
        await d.waitFor(`String(__lit.proseBmp[${JSON.stringify(styleCard)}]?.key ?? '') !== ${JSON.stringify(prevKey)}`, { timeout: 20000, label: `${preset} baked` });
        await sleep(300);
        heights[preset] = (await bakeOf(styleCard))?.h ?? 0;
    }
    const order = ['caption', 'small', 'body', 'subhead', 'title'];
    R.ok('Caption < Small < Body < Subhead < Title in baked height', order.every((p, i) => i === 0 || heights[p] > heights[order[i - 1]]), heights);

    // Alignment
    await replaceCard(styleCard, 'Style line');
    for (const [label, want] of [
        ['Align center', '#align(center)[Style line]'],
        ['Align right', '#align(right)[Style line]'],
        ['Align left', 'Style line'],
    ]) {
        await openCard(styleCard);
        await pressBar(label);
        const t = await cardText(styleCard);
        R.ok(`${label} gives ${JSON.stringify(want)}`, t === want, t);
    }
    await leaveCard();

    // Emphasis on a selected word, and the block tools on the line.
    const MARKS = [
        ['Bold', 'Style *line*'],
        ['Italic', 'Style _line_'],
        ['Underline', 'Style #underline[line]'],
        ['Inline code', 'Style `line`'],
    ];
    for (const [label, want] of MARKS) {
        await replaceCard(styleCard, 'Style line');
        await openCard(styleCard);
        await selectTail(4);
        await pressBar(label);
        const t = await cardText(styleCard);
        R.ok(`${label} wraps the selected word`, t === want, t);
        await leaveCard();
    }
    for (const [label, test] of [
        ['Bullet list', (t) => /^- Style line$/.test(t)],
        ['Numbered list', (t) => /^\+ Style line$/.test(t)],
        ['Quote', (t) => t.includes('#quote(block: true)[') && t.includes('Style line')],
    ]) {
        await replaceCard(styleCard, 'Style line');
        await openCard(styleCard);
        await selectTail(10);
        await pressBar(label);
        const t = await cardText(styleCard);
        R.ok(`${label} formats the line`, test(t), t);
        await leaveCard();
    }
    await sleep(500);
    R.ok('format bar presses leave no CodeMirror crash', !d.uncaughtExceptions.some((e) => /HeightMap|RangeError/.test(e.desc)), d.uncaughtExceptions.map((e) => e.desc.slice(0, 120)));

    // ---------------------------------------------------------------
    R.section('print parity');
    const ids = await ev(
        d,
        `(() => {
            const body = __lit.doc.addCard(700, 60, 560, 'prose', 'Body words here.');
            const pt14 = __lit.doc.addCard(700, 200, 560, 'prose', '#text(size: 14pt)[Body words here.]');
            const big = __lit.doc.addCard(700, 340, 560, 'prose', '#text(size: 28pt)[Body words here.]');
            __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.();
            return { body, pt14, big };
        })()`,
    );
    await d.waitFor(`[${JSON.stringify(ids.body)}, ${JSON.stringify(ids.pt14)}, ${JSON.stringify(ids.big)}].every((id) => __lit.proseBmp[id]?.svg)`, { timeout: 30000, label: 'print cards baked' });
    // The glyph size inside a bake: Typst puts the first line's baseline
    // at y = inset + ascent, and ascent is a fixed fraction of the size.
    const baseline = (id) => ev(d, `(() => { const m = /matrix\\(1 0 0 -1 [\\d.]+ ([\\d.]+)\\)/.exec(__lit.proseBmp[${JSON.stringify(id)}].svg); return m ? +m[1] : null; })()`);
    const [bBody, b14, bBig] = [await baseline(ids.body), await baseline(ids.pt14), await baseline(ids.big)];
    R.ok('body prose bakes at 14pt (same glyphs as #text(size: 14pt))', bBody != null && Math.abs(bBody - b14) < 0.01, { bBody, b14 });
    const ratio = (bBig - 8) / (bBody - 8);
    R.ok('a 28pt override bakes at twice the body size', Math.abs(ratio - 2) < 0.05, ratio.toFixed(3));

    // Browser print media over the live sheet.
    await d.send('Emulation.setEmulatedMedia', { media: 'print', features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await sleep(600);
    const pm = await ev(
        d,
        `(() => {
            const shown = (sel) => { const e = document.querySelector(sel); return !!e && getComputedStyle(e).display !== 'none' && e.getClientRects().length > 0; };
            const h = (id) => document.querySelector('.card[data-card-id="' + id + '"] .proseimg svg')?.getBoundingClientRect().height ?? 0;
            const fs = (id) => getComputedStyle(document.querySelector('.card[data-card-id="' + id + '"] .proseimg svg') ?? document.body).fontSize;
            return { deskbar: shown('.deskbar'), fmtbar: shown('[aria-label="Document formatting and insert"]'), cards: shown('.cards'), body: h(${JSON.stringify(ids.body)}), pt14: h(${JSON.stringify(ids.pt14)}), big: h(${JSON.stringify(ids.big)}) };
        })()`,
    );
    R.ok('print media hides the desk bar and the format bar', !pm.deskbar && !pm.fmtbar, pm);
    R.ok('print media keeps the sheet', pm.cards, pm);
    R.ok('print media: body prints the same size as #text(size: 14pt)', pm.body > 0 && Math.abs(pm.body - pm.pt14) < 0.5, pm);
    R.ok('print media: the 28pt override keeps its size', pm.big / pm.body > 1.25, pm);
    const png = await d.send('Page.captureScreenshot', { format: 'png' });
    const inkPx = await ev(
        d,
        `(async () => {
            const img = new Image(); img.src = 'data:image/png;base64,${png.data}';
            await img.decode();
            const c = document.createElement('canvas'); c.width = img.width; c.height = img.height;
            const g = c.getContext('2d'); g.drawImage(img, 0, 0);
            const px = g.getImageData(0, 0, c.width, c.height).data;
            let dark = 0; for (let i = 0; i < px.length; i += 16) if (px[i] < 120 && px[i + 1] < 120 && px[i + 2] < 120) dark++;
            return dark;
        })()`,
    );
    R.ok('print media output is not blank', inkPx > 200, inkPx);
    await d.send('Emulation.setEmulatedMedia', { media: '', features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await sleep(300);

    // ⌘P builds the print sheet from the same bakes.
    await ev(d, `(() => { window.__printed = 0; window.print = () => { window.__printed++; }; })()`);
    await leaveCard();
    await d.key('p', { modifiers: 4 });
    await d.waitFor(`window.__printed > 0`, { timeout: 30000, label: '⌘P printed' });
    const sheet = await ev(
        d,
        `(() => {
            const ps = document.getElementById('print-sheet');
            if (!ps) return null;
            const vb = (id) => ps.querySelector('.card[data-card-id="' + id + '"] .proseimg svg')?.getAttribute('viewBox') ?? null;
            const live = (id) => __lit.proseBmp[id]?.svg.match(/viewBox="([^"]+)"/)?.[1] ?? null;
            let ink = 0;
            for (const c of ps.querySelectorAll('.psheet > canvas')) {
                const g = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
                for (let i = 0; i < g.length; i += 64) if (g[i + 3] > 0 && g[i] < 200) ink++;
            }
            return {
                sheets: ps.querySelectorAll('.psheet').length,
                same: [${JSON.stringify(ids.body)}, ${JSON.stringify(ids.big)}].every((id) => vb(id) && vb(id) === live(id)),
                chrome: !!ps.querySelector('.cardbar, .cardgrip, .deskbar'),
                ink,
            };
        })()`,
    );
    R.ok('⌘P builds at least one print sheet', sheet && sheet.sheets >= 1, sheet);
    R.ok('the print sheet carries the same prose bakes as the screen', sheet && sheet.same, sheet);
    R.ok('the print sheet carries no card chrome', sheet && !sheet.chrome, sheet);
    await d.send('Emulation.setEmulatedMedia', { media: 'print' });
    await sleep(400);
    const sheetShown = await ev(d, `(() => { const ps = document.getElementById('print-sheet'); return !!ps && getComputedStyle(ps).display !== 'none' && getComputedStyle(document.querySelector('.shell')).display === 'none'; })()`);
    R.ok('in print media only the print sheet shows', sheetShown);
    await d.send('Emulation.setEmulatedMedia', { media: '' });
    await ev(d, `window.dispatchEvent(new Event("afterprint"))`);
    await d.waitFor(`!document.getElementById('print-sheet')`, { timeout: 5000, label: 'print sheet removed after print' }).catch(() => {});
    R.ok('afterprint removes the print sheet', !(await ev(d, `!!document.getElementById('print-sheet')`)));

    // ---------------------------------------------------------------
    R.section('errors');
    const errs = realErrors(d.consoleErrors);
    R.ok('no console errors', errs.length === 0, errs.slice(0, 5));
    R.ok('no uncaught exceptions', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.map((e) => e.desc.slice(0, 160)));
} catch (e) {
    R.ok('suite ran to the end', false, String(e?.stack ?? e).slice(0, 600));
    R.info(`screenshot: ${await shot(d, 'flows_desks_document_fail').catch(() => '-')}`);
} finally {
    await app.close();
}
process.exit(R.finish());
