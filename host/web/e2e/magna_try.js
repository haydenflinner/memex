/** MAGNA election reference end to end: dense links, one-click portrait
 *  lookup, two-click cross-reference navigation, and the console's live
 *  search field. Input is real input throughout — pointer presses and
 *  key events — because the showcase's claim is navigability, not DOM
 *  manipulation. */
// r[verify page.kind.table]
// r[verify page.on.click]
import { mkdirSync, writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const EXISTING_BASE = process.env.LITERATE_BASE ?? process.env.LIT_BASE;
const { base: BASE, close: closeVite } = EXISTING_BASE
    ? { base: EXISTING_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const notes = [];
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};
const note = (k, v) => notes.push(`${k}=${v}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const driver = await Driver.launch({ args: ['--window-size=1280,960'] });
const ev = (expr, awaitPromise = false) => driver.eval(expr, awaitPromise);
const docName = () => ev(`window.__lit?.doc?.name?.() ?? ''`);
const cardBy = (pred) => `__lit.cards.find((c) => ${pred})`;
const clickCard = async (expr, label) => {
    const id = await ev(`(${expr})?.id`);
    if (!id) throw new Error(`no card for ${label}`);
    const pt = JSON.parse(await ev(`JSON.stringify((() => { const r = document.querySelector('[data-card-id="${id}"]').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })())`));
    await driver.click(pt.x, pt.y);
};
const pointOf = async (id) => JSON.parse(await ev(`JSON.stringify((() => { const r = document.querySelector('[data-card-id="${id}"]').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })())`));
const clickProseLink = async (needle, label) => {
    const expr = `[...document.querySelectorAll('.proselink')].find((a) => (a.getAttribute('href') ?? '').includes(${JSON.stringify(needle)}))`;
    if (!(await ev(`!!(${expr})`))) throw new Error(`no prose link for ${label}`);
    await driver.clickQuery(expr);
};
const proseText = () => ev(`(__lit.cards ?? []).filter((c) => c.kind === 'prose').map((c) => c.text).join('\\n')`);
mkdirSync('/tmp/magna-shots', { recursive: true });
const shot = async (name) => {
    const s = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`/tmp/magna-shots/${name}.png`, Buffer.from(s.data, 'base64'));
};

try {
    await driver.boot(BASE, { bundle: false });
    const density = await ev(`(async () => (await __lit.mod('magna')).magnaDensity())()`, true);
    note('density', JSON.stringify(density));
    ok(density.elections === 60, `density: 60 elections (${density.elections})`);
    ok(density.candidates >= 90, `density: at least 90 candidate cards (${density.candidates})`);
    ok(density.states >= 51, `density: 51 state-level cards (${density.states})`);
    ok(density.links >= 5000, `density: at least 5000 prose links (${density.links})`);

    await driver.waitForBundle({ names: ['reference/magna'], timeout: 180000 });
    let t0 = Date.now();
    await driver.openPage('reference/magna', { listed: true, timeout: 30000 });
    let ms = Date.now() - t0;
    note('console_open_ms', ms);
    ok(ms < 5000, `console opens fast after mint (${ms}ms)`);
    await driver.waitFor(`document.querySelectorAll('.proselink').length > 50`, { timeout: 30000, label: 'console links typeset' });
    ok(true, 'console prose links are baked');
    ok(!(await ev(`!!document.querySelector('.errorpill')`)), 'console has no error pill');
    await shot('console-desktop');

    await ev(`__lit.msg.lens('run')`);
    await driver.waitFor(`document.querySelector('.lens-run') !== null`, { timeout: 5000, label: 'run lens' });

    // Quick button: console → the 2024 state-by-state election card in one click.
    t0 = Date.now();
    await clickCard(cardBy(`c.kind === 'button' && c.text === '2024 election'`), '2024 quick button');
    await driver.waitForPage('magna/election-2024', { timeout: 20000 });
    ms = Date.now() - t0;
    note('election_open_click_ms', ms);
    let text = await proseText();
    ok(text.includes('Donald Trump') && text.includes('312 electoral votes'), '2024 election card carries the headline fact');
    ok(text.includes('Pennsylvania'), '2024 election card carries state rows');
    ok(await ev(`(__lit.cards ?? []).some((c) => c.kind === 'data' && c.text.includes('magna-electoral-row'))`), 'election page carries its source rows as a data card');
    note('clicks_to_2024_fact', 1);
    await shot('election-2024-desktop');

    // Portrait path: console → candidate → state. The second click is the
    // cross-linked fact a newsroom producer is usually after.
    await driver.openPage('reference/magna', { listed: true, timeout: 20000 });
    await ev(`__lit.msg.lens('run')`);
    await clickCard(cardBy(`c.kind === 'face' && c.props?.target === 'magna/candidate-donald-trump'`), 'Donald Trump portrait');
    await driver.waitForPage('magna/candidate-donald-trump', { timeout: 20000 });
    text = await proseText();
    ok(text.includes('Donald Trump') && text.includes('2016') && text.includes('2024'), 'portrait click lands on the candidate card');
    await shot('candidate-trump-desktop');
    await driver.waitFor(`document.querySelectorAll('.proselink').length > 20`, { timeout: 20000, label: 'candidate links typeset' });
    await clickProseLink('state-pennsylvania', 'Pennsylvania link');
    await driver.waitForPage('magna/state-pennsylvania', { timeout: 20000 });
    text = await proseText();
    ok(text.includes('= Pennsylvania') && text.includes('election-2024'), 'state link lands on Pennsylvania electoral history');
    note('clicks_portrait_to_state_fact', 2);
    await shot('state-pennsylvania-desktop');

    // Search path: type a state name into the live field and press the
    // lookup button. Typing is real key input; the navigation itself is one click.
    await driver.openPage('reference/magna', { listed: true, timeout: 20000 });
    await ev(`__lit.msg.lens('run')`);
    const fid = await ev(`${cardBy(`c.props?.name === 'lookup'`)}?.id`);
    ok(!!fid, 'lookup field exists');
    await driver.waitFor(`(__lit.cards ?? []).filter((c) => c.kind === 'face').every((c) => c.h > 100)`, { timeout: 10000, label: 'portrait faces settled' });
    await driver.frames(3);
    const fc = JSON.parse(await ev(`JSON.stringify(__lit.cards.find((c) => c.id === '${fid}'))`));
    await ev(`__lit.centerOn(${fc.x + fc.w / 2}, ${fc.y + fc.h / 2})`);
    await sleep(600);
    let pt = await pointOf(fid);
    for (let i = 0; i < 20; i++) {
        await sleep(100);
        const q = await pointOf(fid);
        if (Math.abs(q.x - pt.x) < 0.5 && Math.abs(q.y - pt.y) < 0.5) break;
        pt = q;
    }
    await shot('lookup-before-dblclick');
    await ev(`window.__magnaInputLog = []; addEventListener('pointerdown', (e) => __magnaInputLog.push(['down', e.clientX, e.clientY, e.target.tagName]), true); addEventListener('dblclick', (e) => __magnaInputLog.push(['dbl', e.clientX, e.clientY, e.target.tagName]), true)`);
    await driver.click(pt.x, pt.y, { clickCount: 1 });
    await driver.click(pt.x, pt.y, { clickCount: 2 });
    let editing = await driver.holds(`!!document.activeElement?.closest('[data-card-id="${fid}"] .cm-editor')`, { timeout: 3000 });
    let editorPath = editing ? 'double-click' : '';
    if (!editing) {
        for (let i = 0; i < 320; i++) {
            await driver.key('Tab');
            if (await ev(`!!document.activeElement?.closest('[data-card-id="${fid}"].card .kindface')`)) break;
        }
        if (await ev(`!!document.activeElement?.closest('[data-card-id="${fid}"].card .kindface')`)) {
            await driver.key('Enter');
            editing = await driver.holds(`!!document.activeElement?.closest('[data-card-id="${fid}"] .cm-editor')`, { timeout: 3000 });
            if (editing) editorPath = 'keyboard';
        }
    }
    if (!editing) {
        console.log(`  [diag] viewport=${await ev(`innerWidth + 'x' + innerHeight`)} mobile=${await ev(`__lit.mobile`)} locked=${await ev(`__lit.editLocked`)} mode=${await ev(`__lit.mode`)} hit=${await ev(`__lit.hit(${pt.x}, ${pt.y})?.cardId ?? null`)} want=${fid} active=${await ev(`document.activeElement?.tagName ?? ''`)} input=${await ev(`JSON.stringify(window.__magnaInputLog ?? [])`)}`);
    }
    note('lookup_editor_path', editorPath || 'none');
    ok(editing, 'real input opens the lookup field editor');
    if (editing) {
        await driver.typeKeys('california', { cps: 12 });
        await driver.key('Escape');
        await sleep(300);
        await clickCard(cardBy(`c.kind === 'button' && c.text === 'look up'`), 'lookup button');
        await driver.waitForPage('magna/state-california', { timeout: 20000 });
        text = await proseText();
        ok(text.includes('= California'), 'typed lookup lands on California');
        note('clicks_lookup_to_state_fact', 1);
    }

    // Phone path: the same portrait web is tappable in the one-column
    // reader, not only on the producer's laptop.
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await driver.waitFor(`__lit.mobile === true`, { timeout: 5000, label: 'phone layout' });
    await driver.openPage('reference/magna', { listed: true, timeout: 20000 });
    await ev(`__lit.msg.lens('run')`);
    await driver.waitFor(`(__lit.cards ?? []).some((c) => c.kind === 'face' && c.props?.target === 'magna/candidate-donald-trump')`, { timeout: 10000, label: 'phone portrait present' });
    await clickCard(cardBy(`c.kind === 'face' && c.props?.target === 'magna/candidate-donald-trump'`), 'phone Donald Trump portrait');
    await driver.waitForPage('magna/candidate-donald-trump', { timeout: 20000 });
    text = await proseText();
    ok(text.includes('Donald Trump') && text.includes('2024'), 'phone portrait tap lands on the candidate card');
    note('clicks_phone_portrait_to_candidate', 1);
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false });

    // The producer desks exist and say what they are: shared impersonation
    // cards, not fake per-reader overlays.
    await driver.openPage('magna/desk-pj', { listed: true, timeout: 20000 });
    text = await proseText();
    ok(text.includes('not a private overlay') && text.includes('per-reader projected state'), 'PJ desk documents the personalization boundary');
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
    console.log(`  [diag] page=${await docName().catch(() => '?')} status=${await ev(`__lit.status ?? ''`).catch(() => '?')}`);
} finally {
    console.log(notes.join('\n'));
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
