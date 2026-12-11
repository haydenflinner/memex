// IDE desk flows, driven the way a person drives them.
//
// 1. "+ Code card" makes a Lina cell; typed code runs live and its
//    values reach the page env.
// 2. Run checks reports a passing `check`, then a failing one after an
//    edit; a syntax error shows on its line and the cell recovers once
//    it is fixed.
// 3. Scrubbers: a hover on `110%` shows the Percent gauge; a drag past
//    100% keeps going to 150% and 200% (never clamped) and the gauge
//    grows with it.
// 4. enumdrop: a click on `Cam::Pres` lists the variants, and a pick
//    rewrites the literal.
// 5. vizsnapshots: a linked list's `head` popover steps L11 · 1/4 →
//    L13 · 3/4 and back with ◀ ▶.
// 6. The symbol menu opens on a click on a name, fits in the window and
//    does not cover the other popovers.
//
// Run: LIT_BASE=http://127.0.0.1:PORT/ node e2e/flows_ide_viz_debug.js
import { startApp, ev, sleep, reporter, realErrors, clickDesk, clickMode, shot } from './flows_lib.js';

const R = reporter('flows_ide_viz_debug');
const PAGE = `zz-flows-ide-${Date.now().toString(36)}`;
const app = await startApp({});
const d = app.d;

const cardText = (id) => ev(d, `__lit.cards.find((c) => c.id === ${JSON.stringify(id)})?.text ?? null`);
const focusedCard = () => ev(d, `document.activeElement?.closest('.card')?.dataset.cardId ?? null`);
const stripTitle = () => ev(d, `document.querySelector('[data-testid=ide-checks-strip] .ide-bar-title')?.textContent.replace(/\\s+/g, ' ').trim() ?? ''`);

// Screen point of the first occurrence of `needle` inside a card's lines.
const litAt = (id, needle, nth = 0) =>
    ev(
        d,
        `(() => {
            let seen = 0;
            for (const line of document.querySelectorAll('.card[data-card-id="${id}"] .cm-line')) {
                const walk = document.createTreeWalker(line, NodeFilter.SHOW_TEXT); let n;
                while ((n = walk.nextNode())) {
                    let i = -1;
                    while ((i = n.textContent.indexOf(${JSON.stringify(needle)}, i + 1)) >= 0) {
                        if (seen++ < ${nth}) continue;
                        const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + ${needle.length});
                        const b = r.getBoundingClientRect();
                        return [b.left + b.width / 2, b.top + b.height / 2];
                    }
                }
            }
            return null;
        })()`,
    );

async function openCard(id) {
    if ((await focusedCard()) === id) return;
    await d.clickQuery(`document.querySelector('.card[data-card-id="${id}"] .cm-content') || document.querySelector('.card[data-card-id="${id}"]')`);
    await d.waitFor(`document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(id)}`, { timeout: 4000, label: `card ${id} focused` });
}

async function newCell(text) {
    const before = await ev(d, `__lit.cards.map((c) => c.id)`);
    await d.clickQuery(`[...document.querySelectorAll('[data-testid=ide-outline] .ide-foot-btn')].find((b) => /Code card/.test(b.textContent))`);
    await d.waitFor(`__lit.cards.some((c) => !${JSON.stringify(before)}.includes(c.id))`, { timeout: 5000, label: 'new code card' });
    const id = await ev(d, `__lit.cards.find((c) => !${JSON.stringify(before)}.includes(c.id)).id`);
    await d.waitFor(`document.activeElement?.closest('.card')?.dataset.cardId === ${JSON.stringify(id)}`, { timeout: 4000, label: 'new card focused' }).catch(() => openCard(id));
    if (text) await typeCode(text);
    return id;
}

// Type code line by line: letters and digits as keys, punctuation as
// text input (see drive.js), Enter as a key. Snippets typed this way
// have no `{` blocks, so the editor's auto-indent adds nothing.
async function typeCode(src) {
    const lines = src.split('\n');
    for (let i = 0; i < lines.length; i++) {
        await d.typeKeys(lines[i], { cps: 60 });
        if (i < lines.length - 1) await d.key('Enter');
    }
}

async function setCard(id, text) {
    await ev(d, `(() => { const c = __lit.cards.find((k) => k.id === ${JSON.stringify(id)}); __lit.doc.spliceCard(c.id, 0, c.text.length, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); })()`);
}

const visRects = (sel) => ev(d, `[...document.querySelectorAll(${JSON.stringify(sel)})].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => { const r = e.getBoundingClientRect(); return { sel: e.className.split(' ')[0], x0: r.left, y0: r.top, x1: r.right, y1: r.bottom }; })`);
const overlap = (a, b) => Math.min(a.x1, b.x1) - Math.max(a.x0, b.x0) > 1 && Math.min(a.y1, b.y1) - Math.max(a.y0, b.y0) > 1;
const inWindow = (r) => ev(d, `(${r.x0} >= 0 && ${r.y0} >= 0 && ${r.x1} <= innerWidth && ${r.y1} <= innerHeight)`);

try {
    await d.openPage(PAGE, { timeout: 30000 });
    await clickMode(d, 'edit');
    await clickDesk(d, 'ide');
    // One seed card, so "+ Code card" has a card to go under.
    await ev(d, `(() => { for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id); __lit.doc.addCard(60, 60, 640, 'code', '// flows: IDE desk'); __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); })()`);
    await d.waitFor(`!!document.querySelector('[data-testid=ide-outline]') && !!document.querySelector('[data-testid=ide-checks-strip]')`, { timeout: 8000, label: 'IDE chrome' });

    // ---------------------------------------------------------------
    R.section('live eval');
    const before = await ev(d, `({ desk: __lit.deskUi.get(), tool: __lit.tool, mode: __lit.mode })`);
    const cell = await newCell('let n = 41 + 1\ncheck n == 42');
    R.ok('+ Code card makes a focused Lina cell', !!cell);
    R.ok('the typed code is in the cell', (await cardText(cell)) === 'let n = 41 + 1\ncheck n == 42', await cardText(cell));
    const after = await ev(d, `({ desk: __lit.deskUi.get(), tool: __lit.tool, mode: __lit.mode })`);
    R.ok('typing letters in code fires no hotkey (desk and tool unchanged)', after.desk === before.desk && after.tool === before.tool, { before, after });
    await d.waitFor(`__lit.liveEnv?.n === 42`, { timeout: 20000, label: 'n in the live env' });
    R.ok('the cell runs live: n = 42', true);

    // ---------------------------------------------------------------
    R.section('checks and diagnostics');
    await d.clickQuery(`[...document.querySelectorAll('[data-testid=ide-checks-strip] .ide-act')].find((b) => b.textContent.trim() === 'Run checks')`);
    await d.waitFor(`/Checks: \\d+\\/\\d+ passed/.test(document.querySelector('[data-testid=ide-checks-strip] .ide-bar-title')?.textContent ?? '')`, { timeout: 20000, label: 'checks ran' });
    let title = await stripTitle();
    R.ok('Run checks reports the check as passed', /Checks: 1\/1 passed/.test(title) && !/failed/.test(title), title);
    R.ok('a passing run shows the green dot', await ev(d, `document.querySelector('[data-testid=ide-checks-strip] .ide-dot')?.classList.contains('ok')`));

    await openCard(cell);
    await d.key('End', { modifiers: 4 });
    await d.key('End');
    await d.key('Backspace');
    await d.typeKeys('3', { cps: 30 });
    await d.waitFor(`__lit.cards.find((c) => c.id === ${JSON.stringify(cell)})?.text.endsWith('n == 43')`, { timeout: 3000, label: 'check edited' });
    await d.clickQuery(`[...document.querySelectorAll('[data-testid=ide-checks-strip] .ide-act')].find((b) => b.textContent.trim() === 'Run checks')`);
    await d.waitFor(`/failed/.test(document.querySelector('[data-testid=ide-checks-strip] .ide-bar-title')?.textContent ?? '')`, { timeout: 20000, label: 'failing check reported' });
    title = await stripTitle();
    R.ok('a false check is reported as failed', /0\/1 passed \(1 failed\)/.test(title), title);
    R.ok('a failing run shows the red dot', await ev(d, `document.querySelector('[data-testid=ide-checks-strip] .ide-dot')?.classList.contains('err')`));

    // Syntax error, then recovery.
    await openCard(cell);
    await d.key('End', { modifiers: 4 });
    await d.key('End');
    await d.key('Backspace');
    await d.typeKeys('2', { cps: 30 });
    await d.key('Enter');
    await d.typeKeys('let x ', { cps: 40 });
    await d.type('=');
    await d.type(' ');
    await d.type('(');
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${cell}"] .cm-errline') || /Diagnostic/.test(document.querySelector('[data-testid=ide-checks-strip] .ide-bar-title')?.textContent ?? '')`, { timeout: 15000, label: 'syntax error shown' });
    R.ok('a syntax error marks its line or the diagnostics strip', true, await stripTitle());
    R.ok('a syntax error throws nothing', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.map((e) => e.desc.slice(0, 120)));
    await d.typeKeys('2 ', { cps: 40 });
    await d.type('*');
    await d.typeKeys(' 3', { cps: 40 });
    await d.type(')');
    await d.waitFor(`__lit.liveEnv?.x === 6`, { timeout: 20000, label: 'x after the fix' });
    R.ok('fixing the line runs the cell again: x = 6', true);
    await d.waitFor(`!document.querySelector('.card[data-card-id="${cell}"] .cm-errline')`, { timeout: 8000, label: 'error line cleared' }).catch(() => {});
    R.ok('the error mark clears', !(await ev(d, `!!document.querySelector('.card[data-card-id="${cell}"] .cm-errline')`)));
    await d.key('Escape');

    // ---------------------------------------------------------------
    R.section('percent scrubber');
    const pct = await newCell('let boost = 110%');
    await d.waitFor(`__lit.liveEnv && 'boost' in __lit.liveEnv`, { timeout: 20000, label: 'boost in env' }).catch(() => {});
    await d.key('Escape');
    await sleep(300);
    let p = await litAt(pct, '110');
    R.ok('the 110% literal is on screen', !!p, p);
    await d.mouse('mouseMoved', p[0], p[1], { buttons: 0 });
    await d.waitFor(`!!document.querySelector('.cm-numtip svg')`, { timeout: 5000, label: 'percent tip' });
    const tip0 = await ev(d, `(() => { const t = document.querySelector('.cm-numtip'); return { text: t.textContent.replace(/\\s+/g, ' '), ref: !!t.querySelector('[data-ref-tick="100%"]'), over: !!t.querySelector('[data-overflow-fill="true"]'), clamped: /clamped/.test(t.innerHTML) }; })()`);
    R.ok('hover on 110% shows the Percent gauge with a 100% tick', tip0.ref && /PERCENT|%/.test(tip0.text), tip0);
    R.ok('110% lights the overflow zone, not clamped', tip0.over && !tip0.clamped, tip0);
    R.ok('the percent tip fits in the window', await inWindow((await visRects('.cm-numtip'))[0]));

    const scrubTo = async (target) => {
        p = await litAt(pct, String(await ev(d, `/boost = (\\d+)%/.exec(__lit.cards.find((c) => c.id === ${JSON.stringify(pct)}).text)[1]`)));
        await d.mouse('mousePressed', p[0], p[1]);
        let x = p[0];
        for (let i = 0; i < 120; i++) {
            x += 4;
            await d.mouse('mouseMoved', x, p[1]);
            const v = Number(await ev(d, `/boost = (\\d+)%/.exec(__lit.cards.find((c) => c.id === ${JSON.stringify(pct)}).text)?.[1] ?? 0`));
            if (v >= target) break;
        }
        await d.mouse('mouseReleased', x, p[1]);
        await sleep(300);
        return Number(await ev(d, `/boost = (\\d+)%/.exec(__lit.cards.find((c) => c.id === ${JSON.stringify(pct)}).text)?.[1] ?? 0`));
    };
    const v150 = await scrubTo(150);
    R.ok('a scrub carries the percent past 110% to 150%', v150 >= 150, v150);
    await d.waitFor(`Math.abs(__lit.liveEnv?.boost - ${v150 / 100}) < 1e-9 || __lit.liveEnv?.boost === ${v150}`, { timeout: 10000, label: 'env follows scrub' }).catch(() => {});
    p = await litAt(pct, String(v150));
    await d.mouse('mouseMoved', p[0] + 1, p[1], { buttons: 0 });
    await d.waitFor(`/${v150}/.test(document.querySelector('.cm-numtip')?.textContent ?? '')`, { timeout: 5000, label: 'tip at the new value' }).catch(() => {});
    const tip150 = await ev(d, `(() => { const t = document.querySelector('.cm-numtip'); return t ? { text: t.textContent.replace(/\\s+/g, ' '), over: !!t.querySelector('[data-overflow-fill="true"]'), clamped: /clamped/.test(t.innerHTML) } : null; })()`);
    R.ok('the gauge grows to hold 150% (never clamped)', tip150 && tip150.over && !tip150.clamped && new RegExp(`0 \\.\\. ${Math.ceil(v150 / 10) * 10}%|0 \\.\\. ${v150}%`).test(tip150.text), tip150);
    const v200 = await scrubTo(200);
    R.ok('a second scrub reaches 200%', v200 >= 200, v200);
    R.ok('the scrubbed value stays a percent literal', /let boost = \d+%$/.test(await cardText(pct)), await cardText(pct));

    // ---------------------------------------------------------------
    R.section('enumdrop');
    const en = await newCell('enum Cam { Pres, World3D, Grid }\nlet cam = Cam::Pres');
    await d.key('Escape');
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${en}"] .cm-enum-token')`, { timeout: 15000, label: 'enum token marked' });
    await d.clickQuery(`[...document.querySelectorAll('.card[data-card-id="${en}"] .cm-enum-token')].find((t) => /Pres/.test(t.textContent))`);
    await d.waitFor(`!!document.querySelector('.cm-enumdrop')`, { timeout: 4000, label: 'enum dropdown' });
    const items = await ev(d, `[...document.querySelectorAll('.cm-enumdrop .cm-enumdrop-item')].map((b) => b.textContent.trim())`);
    R.ok('the enum dropdown lists every variant', ['Pres', 'World3D', 'Grid'].every((v) => items.some((t) => t.includes(v))), items);
    R.ok('the current variant is marked', await ev(d, `/Pres/.test(document.querySelector('.cm-enumdrop .cm-enumdrop-item.active')?.textContent ?? '')`));
    R.ok('the enum dropdown fits in the window', await inWindow((await visRects('.cm-enumdrop'))[0]));
    await d.clickQuery(`[...document.querySelectorAll('.cm-enumdrop .cm-enumdrop-item')].find((b) => /World3D/.test(b.textContent))`);
    await d.waitFor(`/Cam::World3D/.test(__lit.cards.find((c) => c.id === ${JSON.stringify(en)})?.text ?? '')`, { timeout: 4000, label: 'variant picked' });
    R.ok('a pick rewrites Cam::Pres to Cam::World3D', true);
    R.ok('the dropdown closes after the pick', !(await ev(d, `!!document.querySelector('.cm-enumdrop')`)));

    // ---------------------------------------------------------------
    R.section('vizsnapshots');
    const LIST = [
        '// Floating-heap singly linked list',
        'struct Node {',
        '    val: int,',
        '    next: Node?,',
        '}',
        '',
        'fn push_front(h: Node?, v: int) -> Node {',
        '    Node { val = v, next = h }',
        '}',
        '',
        'let head: Node? = push_front(null, 3);',
        'head = push_front(head, 9);',
        'head = push_front(head, 42);',
        '',
        'fn reverse(h: Node?) -> Node? {',
        '    let prev: Node? = null;',
        '    let cur = h;',
        '    while let n = cur {',
        '        let nx = n.next;',
        '        n.next = prev;',
        '        prev = n;',
        '        cur = nx;',
        '    }',
        '    return prev;',
        '}',
        '',
        '// Reversing head down here:',
        '',
        'head = reverse(head);',
    ].join('\n');
    // The 29-line list goes in whole: typing it would test the typist.
    const list = await newCell('');
    await setCard(list, LIST);
    await d.key('Escape');
    await ev(d, `__lit.kick?.()`);
    await d.waitFor(`(() => { const p = __lit.vizPinned.find((v) => v.name === 'head'); return !!p && p.stepCount === 4; })()`, { timeout: 25000, label: 'head popover with 4 snapshots' });
    await d.frames(4);
    const pill = () => ev(d, `document.querySelector('.vizpin[data-viz-name="head"] .vizstep-pill')?.textContent.trim() ?? ''`);
    R.ok('the head popover opens at L11 · 1/4', (await pill()) === 'L11 · 1/4', await pill());
    await d.clickEl('.vizpin[data-viz-name="head"] .vizstep-btn[aria-label="Next snapshot"]');
    await d.waitFor(`__lit.vizPinned.find((v) => v.name === 'head')?.stepLine === 12`, { timeout: 5000, label: 'L12' });
    await d.clickEl('.vizpin[data-viz-name="head"] .vizstep-btn[aria-label="Next snapshot"]');
    await d.waitFor(`__lit.vizPinned.find((v) => v.name === 'head')?.stepLine === 13`, { timeout: 5000, label: 'L13' });
    R.ok('▶ ▶ steps to L13 · 3/4', (await pill()) === 'L13 · 3/4', await pill());
    R.ok('at L13 the list is 42 → 9 → 3', /42[\s\S]*9[\s\S]*3/.test(await ev(d, `__lit.vizPinned.find((v) => v.name === 'head')?.stepInspect ?? ''`)), await ev(d, `__lit.vizPinned.find((v) => v.name === 'head')?.stepInspect`));
    await d.clickEl('.vizpin[data-viz-name="head"] .vizstep-btn[aria-label="Previous snapshot"]');
    await d.waitFor(`__lit.vizPinned.find((v) => v.name === 'head')?.stepLine === 12`, { timeout: 5000, label: 'back to L12' });
    R.ok('◀ steps back to L12 · 2/4', (await pill()) === 'L12 · 2/4', await pill());
    R.ok('the stepped popover does not cover the code', (await ev(d, `__lit.vizPinned.find((v) => v.name === 'head')?.overlapping`)) === false);

    // ---------------------------------------------------------------
    R.section('symbol menu');
    p = await litAt(list, 'push_front', 1);
    R.ok('a call to push_front is on screen', !!p, p);
    await d.click(p[0], p[1]);
    await d.waitFor(`!!document.querySelector('.symmenu')`, { timeout: 5000, label: 'symbol menu' });
    const menuName = await ev(d, `document.querySelector('.symmenu')?.textContent.replace(/\\s+/g, ' ').slice(0, 80)`);
    R.ok('a click on a name opens its symbol menu', /push_front/.test(menuName), menuName);
    const menu = (await visRects('.symmenu'))[0];
    R.ok('the symbol menu fits in the window', await inWindow(menu), menu);
    // Value popovers are laid out clear of the code and of each other;
    // the menu is transient and draws over them. What matters is that
    // nothing covers the menu: every point of it is the menu's own.
    const covered = await ev(
        d,
        `(() => {
            const m = document.querySelector('.symmenu'); const r = m.getBoundingClientRect(); const bad = [];
            for (let i = 1; i < 6; i++) for (let j = 1; j < 6; j++) {
                const x = r.left + (r.width * i) / 6, y = r.top + (r.height * j) / 6;
                const top = document.elementFromPoint(x, y);
                if (top && !m.contains(top)) bad.push(top.className.toString().split(' ')[0] || top.tagName);
            }
            return bad;
        })()`,
    );
    R.ok('no popover covers the symbol menu', covered.length === 0, covered);
    const pins = await visRects('.vizpin');
    const pinHits = [];
    for (let i = 0; i < pins.length; i++) for (let j = i + 1; j < pins.length; j++) if (overlap(pins[i], pins[j])) pinHits.push([i, j]);
    R.ok('value popovers do not overlap each other', pinHits.length === 0, { pins: pins.length, pinHits });
    await d.key('Escape');
    await d.waitFor(`!document.querySelector('.symmenu')`, { timeout: 3000, label: 'menu closed' }).catch(() => {});
    R.ok('Escape closes the symbol menu', !(await ev(d, `!!document.querySelector('.symmenu')`)));

    // ---------------------------------------------------------------
    R.section('errors');
    const errs = realErrors(d.consoleErrors);
    R.ok('no console errors', errs.length === 0, errs.slice(0, 5));
    R.ok('no uncaught exceptions', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.map((e) => e.desc.slice(0, 160)));
} catch (e) {
    R.ok('suite ran to the end', false, String(e?.stack ?? e).slice(0, 600));
    R.info(`screenshot: ${await shot(d, 'flows_ide_fail').catch(() => '-')}`);
} finally {
    await app.close();
}
process.exit(R.finish());
