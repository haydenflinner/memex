// Upstream pull for a forked homework page, end to end: two real
// browsers, a real keeper and relay.
//
//   T (TA, @alexta) writes hw1-template: an instructions card with a typo
//     and a starter code card, and hands out a homework link.
//   S (student, @sam) opens it, makes the copy `sam-hw1` and solves the
//     starter card.
//   T fixes the typo, edits the starter card and adds an "Edge Cases"
//     test card: one clean update, one conflict and one new card.
//   S sees "↑ 3 upstream updates", opens Review & pull, finds the clean
//     update and the new card selected and the conflict kept as theirs,
//     and applies. After a reload the typo fix and the new card are there,
//     the solution is untouched, and a second check finds nothing.
//
// Screenshots (light, dark, phone 390×844) go to $UPSTREAM_SHOTS or the
// system temp folder.
//
// r[verify app.fork.upstream-base] r[verify app.fork.upstream-merge]
// r[verify app.fork.upstream-merge.classify] r[verify app.fork.upstream-merge.apply]
// r[verify app.fork.upstream-merge.check]
//
//     node e2e/upstream_pull_try.js
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const SHOTS = process.env.UPSTREAM_SHOTS || process.env.SHOTS || fs.mkdtempSync(path.join(os.tmpdir(), 'upstream-pull-'));
fs.mkdirSync(SHOTS, { recursive: true });
const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const js = JSON.stringify;
const browsers = [];
const launch = async (label) => {
    const b = await Driver.launch();
    browsers.push(b);
    b.label = label;
    return b;
};
const net = (expr) => `__lit.network()${expr}`;
const connected = (b) => b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked to the host` });
const cardOn = (b, text, timeout = 60000) =>
    b.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${js(text)}))`, { timeout, label: `${b.label}: card "${text}"` });
const text = (b, sel) => b.eval(`document.querySelector(${js(sel)})?.textContent.trim() ?? null`);
const shot = async (b, name) => {
    const s = await b.send('Page.captureScreenshot', { format: 'png' });
    const file = path.join(SHOTS, name);
    fs.writeFileSync(file, Buffer.from(s.data, 'base64'));
    console.log(`   shot ${file}`);
};
// Replace `from` with `to` in the first card whose text holds `from`.
const edit = (b, from, to) =>
    b.eval(
        `(() => { const c = __lit.doc.cards().find((c) => (c.text ?? '').includes(${js(from)}));
            if (!c) return false;
            const i = c.text.indexOf(${js(from)});
            __lit.doc.spliceCard(c.id, i, ${from.length}, ${js(to)});
            __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards(); return true; })()`,
    );
const cardText = (b, needle) =>
    b.eval(`__lit.doc.cards().find((c) => (c.text ?? '').includes(${js(needle)}))?.text ?? null`);

const INTRO = '= HW1\nWrite a functon that adds two numbers.';
const STARTER = 'fn add(a: int, b: int) -> int {\n    0 // TODO\n}';
const SOLVED = 'fn add(a: int, b: int) -> int {\n    a + b\n}';

try {
    const T = await launch('T');
    const S = await launch('S');
    for (const b of [T, S]) await b.boot(url);
    for (const b of [T, S]) await connected(b);
    await T.eval(net(`.create('alexta')`), true);
    ok('T claims @alexta', (await T.eval(net(`.claim('alexta')`), true)) === null);
    await S.eval(net(`.create('sam')`), true);
    ok('S claims @sam', (await S.eval(net(`.claim('sam')`), true)) === null);

    // ── T writes the template and assigns it ───────────────────────────
    await T.openPage('hw1-template');
    await T.eval(
        `__lit.doc.addCard(40, 80, 520, 'prose', ${js(INTRO)});
         __lit.doc.addCard(40, 240, 520, 'code', ${js(STARTER)});
         __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards()`,
        true,
    );
    await T.waitForIdle();
    await T.clickQuery(`document.querySelector('[data-testid=share-qr-btn]')`);
    await T.waitFor(`!!document.querySelector('[data-testid=share-modal]')`, { timeout: 10000, label: 'share sheet opens' });
    await T.clickQuery(`document.querySelector('[data-testid=share-assign]')`);
    await T.waitFor(`/[?&]assign/.test(document.querySelector('.sm-link')?.value ?? '')`, { timeout: 60000, label: 'homework link made' }).catch(async (e) => {
        console.log(`[T] share sheet: ${await text(T, '[data-testid=share-modal]')}`);
        console.log(`[T] link box: ${await T.eval(`document.querySelector('.sm-link')?.value ?? null`)}`);
        throw e;
    });
    const assignLink = await T.eval(`document.querySelector('.sm-link')?.value ?? null`);
    ok('T makes a homework link', /#t=link\./.test(assignLink ?? ''), js(assignLink));
    await T.key('Escape');

    // ── S opens it and makes a copy ────────────────────────────────────
    const given = new URL(assignLink);
    await S.navigate(`${url}${given.search ? '&' + given.search.slice(1) : ''}${given.hash}`);
    await S.waitForApp();
    await connected(S);
    await cardOn(S, 'functon', 90000);
    await cardOn(S, '// TODO', 30000);
    await S.waitFor(`!!document.querySelector('[data-testid=copy-bar-make]')`, { timeout: 30000, label: 'copy bar shows' });
    const tplId = await S.eval('__lit.doc.id');
    await S.clickQuery(`document.querySelector('[data-testid=copy-bar-make]')`);
    await S.waitFor(`__lit.doc.id !== ${js(tplId)}`, { timeout: 20000, label: 'the copy opens' });
    ok('the copy is sam-hw1', (await S.eval('__lit.doc.name()')) === 'sam-hw1', await S.eval('__lit.doc.name()'));
    const ref = JSON.parse((await S.eval(`__lit.doc.page.metaGet('upstream_ref') ?? 'null'`)) ?? 'null');
    const base = JSON.parse((await S.eval(`__lit.doc.page.metaGet('upstream_base') ?? '[]'`)) ?? '[]');
    const map = JSON.parse((await S.eval(`__lit.doc.page.metaGet('upstream_map') ?? '[]'`)) ?? '[]');
    ok('the copy records its upstream page', ref?.id === tplId && !!ref?.heads, js(ref));
    // A new page starts with one empty prose card, so the template has three.
    const tplCards = await T.eval(`__lit.doc.cards().map((c) => c.id)`);
    ok('the copy records a base snapshot of every template card, with hashes',
        base.length === tplCards.length && tplCards.every((id) => base.some((c) => c.id === id && c.hash && c.kind))
            && base.some((c) => c.text === INTRO) && base.some((c) => c.text === STARTER), js(base));
    ok('the copy maps each upstream card to its own card', map.length === tplCards.length && map.every((p) => p.up === p.local), js(map));
    ok('the copy is in review mode, not auto-merge', (await S.eval(`__lit.doc.page.metaGet('pull')`)) === 'review');

    // ── S solves the starter card ──────────────────────────────────────
    ok('S edits the starter card', await edit(S, '0 // TODO', 'a + b'));
    await S.waitForIdle();
    ok('the copy is up to date before the TA moves', !(await S.eval(`!!document.querySelector('[data-testid=upstream-pill]')`)));

    // ── T fixes the typo, edits the starter, adds a test card ──────────
    ok('T fixes the typo', await edit(T, 'functon', 'function'));
    ok('T edits the starter card', await edit(T, '0 // TODO', '0 // TODO: return the sum'));
    await T.eval(
        `__lit.doc.addCard(40, 420, 520, 'code', ${js('// Edge Cases\ncheck add(-1, 1) == 0\ncheck add(0, 0) == 0')});
         __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards()`,
        true,
    );
    await T.waitForIdle();

    // ── S sees the pill ────────────────────────────────────────────────
    const pillUp = await S.waitFor(`/3 upstream updates/.test(document.querySelector('[data-testid=upstream-pill]')?.textContent ?? '')`, {
        timeout: 90000,
        label: 'S sees ↑ 3 upstream updates',
    }).then(() => true, () => false);
    ok('S sees "↑ 3 upstream updates from hw1-template"', pillUp && /from hw1-template/.test((await text(S, '[data-testid=upstream-pill]')) ?? ''),
        await text(S, '[data-testid=upstream-pill]'));
    await shot(S, '01-pill-light.png');

    // ── S reviews ──────────────────────────────────────────────────────
    await S.clickQuery(`document.querySelector('[data-testid=upstream-review]')`);
    await S.waitFor(`document.querySelectorAll('[data-testid=upstream-row]').length === 3`, { timeout: 30000, label: 'three rows' });
    const rows = await S.eval(
        `[...document.querySelectorAll('[data-testid=upstream-row]')].map((r) => ({ change: r.dataset.change, choice: r.dataset.choice,
            badge: r.querySelector('.up-badge')?.textContent.trim(), title: r.querySelector('.up-title')?.textContent.trim() }))`,
    );
    const by = (c) => rows.find((r) => r.change === c);
    ok('the typo fix is a clean update, selected', by('fast_forward')?.choice === 'apply' && by('fast_forward')?.badge === 'Clean update', js(rows));
    ok('the Edge Cases card is a new card, selected', by('add')?.choice === 'apply' && by('add')?.badge === 'New card' && by('add')?.title === 'Edge Cases', js(rows));
    ok('the starter edit is a conflict that keeps the solution', by('conflict')?.choice === 'keep_mine' && by('conflict')?.badge === 'Conflict — kept yours by default', js(rows));
    ok('the conflict offers Take upstream and Insert as new card',
        js(await S.eval(`[...document.querySelector('[data-testid=upstream-row][data-change=conflict]').querySelectorAll('[data-testid=upstream-choice]')].map((b) => b.textContent.trim())`))
            === js(['Keep mine', 'Take upstream', 'Insert as new card']));
    ok('the conflict shows a readable diff of both sides',
        await S.eval(`(() => { const r = document.querySelector('[data-testid=upstream-row][data-change=conflict]');
            return [...r.querySelectorAll('.dl.del')].some((d) => d.textContent.includes('a + b')) && [...r.querySelectorAll('.dl.add')].some((d) => d.textContent.includes('return the sum')); })()`));
    ok('Apply says it writes 2 updates', /\(2\)/.test((await text(S, '[data-testid=upstream-apply]')) ?? ''), await text(S, '[data-testid=upstream-apply]'));
    await shot(S, '02-review-light.png');

    // Dark mode and a phone: the same sheet, nothing wider than the screen.
    await S.eval(`document.documentElement.dataset.theme = 'dark'`);
    await S.frames(3);
    await shot(S, '03-review-dark.png');
    await S.eval(`document.documentElement.dataset.theme = 'light'`);
    await S.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await S.frames(4);
    const over = await S.eval(`(() => { const m = document.querySelector('[data-testid=upstream-modal]'); const r = m.getBoundingClientRect();
        return { left: r.left, right: r.right, vw: innerWidth, scroll: m.scrollWidth - m.clientWidth,
            rows: [...m.querySelectorAll('.up-row')].map((x) => x.scrollWidth - x.clientWidth) }; })()`);
    ok('the sheet fits a 390×844 phone with no sideways overflow',
        over.left >= 0 && over.right <= over.vw + 0.5 && over.scroll <= 0 && over.rows.every((d) => d <= 0), js(over));
    await shot(S, '04-review-phone.png');
    await S.send('Emulation.clearDeviceMetricsOverride', {});
    await S.frames(4);

    // ── S applies ──────────────────────────────────────────────────────
    await S.clickQuery(`document.querySelector('[data-testid=upstream-apply]')`);
    await S.waitFor(`!document.querySelector('[data-testid=upstream-modal]')`, { timeout: 20000, label: 'sheet closes' });
    ok('the status names the pull', /pulled 2 updates from “hw1-template” · kept yours on 1/.test((await S.eval('__lit.status')) ?? ''), await S.eval('__lit.status'));
    ok('the typo fix arrived', (await cardText(S, 'adds two numbers')) === '= HW1\nWrite a function that adds two numbers.', await cardText(S, 'adds two numbers'));
    ok('the Edge Cases card arrived', !!(await cardText(S, '// Edge Cases')));
    ok('the solution was not overwritten', (await cardText(S, 'fn add')) === SOLVED, await cardText(S, 'fn add'));
    ok('the pill is gone', !(await S.eval(`!!document.querySelector('[data-testid=upstream-pill]')`)));
    await S.waitForIdle();
    await shot(S, '05-after-pull.png');

    // ── reload and re-check ────────────────────────────────────────────
    const copyId = await S.eval('__lit.doc.id');
    await S.navigate(url);
    await S.waitForApp();
    await S.openPage('sam-hw1');
    ok('the same copy opens after the reload', (await S.eval('__lit.doc.id')) === copyId);
    ok('after the reload the typo fix persisted', (await cardText(S, 'adds two numbers')) === '= HW1\nWrite a function that adds two numbers.');
    ok('after the reload the Edge Cases card persisted', !!(await cardText(S, '// Edge Cases')));
    ok('after the reload the solution is intact', (await cardText(S, 'fn add')) === SOLVED, await cardText(S, 'fn add'));
    await connected(S).catch(() => {});
    // ⌘K page.pull-upstream opens the review, which checks again.
    await S.eval(`__lit.pull()`, true);
    await S.waitFor(`!!document.querySelector('[data-testid=upstream-empty]')`, { timeout: 30000, label: 'review says up to date' }).catch(() => {});
    ok('re-checking finds 0 updates', /Up to date/.test((await text(S, '[data-testid=upstream-empty]')) ?? ''),
        `${await text(S, '[data-testid=upstream-modal]')}`);
    ok('no pill after the re-check', !(await S.eval(`!!document.querySelector('[data-testid=upstream-pill]')`)));
    await shot(S, '06-recheck-up-to-date.png');
    await S.clickQuery(`document.querySelector('[data-testid=upstream-done]')`);
    ok('Done closes the sheet', await S.waitFor(`!document.querySelector('[data-testid=upstream-modal]')`, { timeout: 5000 }).then(() => true, () => false));

    // ── the pull is one undo step ──────────────────────────────────────
    // T edits the instructions again: a clean update on the card S
    // already pulled. S applies it, then one undo takes the whole pull
    // back, base included, so the update is offered again.
    ok('T edits the instructions again', await edit(T, 'adds two numbers', 'adds two whole numbers'));
    await T.waitForIdle();
    await S.eval(`__lit.pull()`, true);
    await S.waitFor(`document.querySelectorAll('[data-testid=upstream-row]').length === 1`, { timeout: 60000, label: 'one more update' });
    ok('a second TA edit to a pulled card is a clean update', (await S.eval(`document.querySelector('[data-testid=upstream-row]')?.dataset.change`)) === 'fast_forward');
    await S.clickQuery(`document.querySelector('[data-testid=upstream-apply]')`);
    await S.waitFor(`!document.querySelector('[data-testid=upstream-modal]')`, { timeout: 20000, label: 'sheet closes' });
    ok('the second pull arrived', !!(await cardText(S, 'adds two whole numbers')));
    ok('the solution is still intact after the second pull', (await cardText(S, 'fn add')) === SOLVED, await cardText(S, 'fn add'));
    await S.eval(`document.activeElement?.blur?.()`);
    await S.key('z');
    const undone = await S.waitFor(`!__lit.doc.cards().some((c) => (c.text ?? '').includes('adds two whole numbers'))`, { timeout: 8000, label: 'undo' })
        .then(() => true, () => false);
    ok('one undo takes the whole pull back', undone, await S.eval('__lit.status'));
    await S.eval(`__lit.pull()`, true);
    await S.waitFor(`document.querySelectorAll('[data-testid=upstream-row]').length === 1`, { timeout: 30000, label: 'offered again' }).catch(() => {});
    ok('after the undo the update is offered again', (await S.eval(`document.querySelector('[data-testid=upstream-row]')?.dataset.change ?? null`)) === 'fast_forward');
    await S.key('Escape');
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            console.log(`[${b.label}] status: ${await b.eval('__lit.status')}`);
            console.log(`[${b.label}] doc: ${await b.eval('__lit.doc?.name()')}`);
            for (const l of (b.consoleErrors ?? []).slice(-6)) console.log(`[${b.label}] ! ${l}`);
        } catch (err) {
            console.log(`[${b.label}] dump failed: ${err}`);
        }
    }
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\nshots: ${SHOTS}\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
