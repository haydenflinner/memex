/**
 * The age view end to end.
 *
 * Opens a scratch page and imports two code cards whose history is
 * dated 40 days back (built on a bare handle with `commitAt`, since a
 * doc never stamps a commit older than one it holds). One card then
 * gets a fresh line. In the age view the two cards must wear different
 * tints, the fresh one warmer; the edited card's editor must show two
 * bands; the doc must not change; a new edit must turn its card warm;
 * leaving the view must take every tint away.
 *
 *   LIT_BASE=http://127.0.0.1:5173/ LIT_WASM_REBUILD=0 node e2e/age_view_try.js [--shots DIR]
 */
// r[verify app.view.age]
// r[verify app.view.age.tint]
// r[verify app.view.age.bands]
// r[verify app.view.age.readonly]
// r[verify app.phone.flow.label]
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const shotsAt = process.argv.indexOf('--shots');
const SHOTS = shotsAt > 0 ? process.argv[shotsAt + 1] : '/tmp';
const { base: BASE, close: closeVite } = await serve();

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const DAY = 86_400_000;
const driver = await Driver.launch({ headless: true });
const L = (expr) => driver.eval(`(() => { const { doc } = window.__lit; return (${expr}); })()`, true);
const shot = async (name) => {
    const s = await driver.send('Page.captureScreenshot', { format: 'png' });
    const p = join(SHOTS, name);
    writeFileSync(p, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${p}`);
};
/// The card's computed background and chip text.
const look = (id) =>
    L(`(() => {
        const el = document.querySelector('.card[data-card-id="${id}"]');
        if (!el) return null;
        return { bg: getComputedStyle(el).backgroundColor, chip: el.querySelector('.agechip')?.textContent ?? null,
                 labels: [...el.querySelectorAll('.cm-age-label')].map((l) => l.textContent),
                 starts: el.querySelectorAll('.cm-age-start').length };
    })()`);
const rgb = (css) => (css?.match(/\d+(\.\d+)?/g) ?? []).map(Number);
/// Warmth: red over blue. Fresh tints lean red, old ones lean blue.
const warmth = (css) => {
    const [r, , b] = rgb(css);
    return (r ?? 0) - (b ?? 0);
};
const clickLens = (id) =>
    L(`(() => { const b = [...document.querySelectorAll('.lensbtn')].find((x) => x.title.startsWith('${id} ')); b?.click(); return !!b; })()`);

try {
    await driver.boot(BASE);
    if (!(await L(`typeof doc?.page?.cardAges === 'function' && typeof doc?.page?.commitAt === 'function'`))) {
        console.log('SKIP — the wasm package has no cardAges/commitAt binding yet (rebuild pkg-lite)');
        process.exit(2);
    }
    const NAME = `ageprobe-${Date.now() % 100000}`;
    await driver.openPage(NAME);

    // Dated history: a bare handle takes any stamp, the page imports it.
    const ids = JSON.parse(
        await L(`(() => {
            const P = doc.page.constructor;
            const h = P.bare();
            // Each add opens a gesture, which commits the one before:
            // stamp each card's commit on its own.
            const old = Date.now() - 40 * ${DAY};
            const a = h.addCard(40, 360, 360, 'code', 'let a = 1\\nlet b = 2\\nlet c = 3\\n');
            h.commitAt(old);
            const b = h.addCard(440, 360, 360, 'code', 'let x = 1\\nlet y = 2\\nlet z = 3\\n');
            h.commitAt(old);
            // A prose card: the phone column shows prose, not source.
            h.addCard(40, 200, 760, 'prose', 'This paragraph was written forty days ago.');
            h.commitAt(old);
            doc.page.importUpdate(h.exportSince(new Uint8Array()));
            h.free?.();
            __lit.syncCards();
            return JSON.stringify([a, b]);
        })()`),
    );
    const [A, B] = ids;
    // A fresh line at the top of B.
    await L(`(doc.spliceCard(${JSON.stringify(B)}, 0, 0, 'let fresh = 0\\n'), __lit.syncCards(), doc.dirty(), true)`);
    await L(`Promise.all([__lit.cmView(${JSON.stringify(A)}), __lit.cmView(${JSON.stringify(B)})]).then(() => true)`);
    const ages = await L(`doc.cardAges(${JSON.stringify(B)})`);
    check('cardAges gives B two runs', ages.runs.length === 2, JSON.stringify(ages.runs));

    // Commit what's pending, then note the version the view must keep.
    // The edit's own follow-ups (reflow, save) land first: wait until
    // the version holds still for a second.
    let heads0 = '';
    for (let i = 0, still = 0; i < 40 && still < 4; i++) {
        await L(`(doc.page.commitAt(Date.now()), true)`);
        const h = await L(`doc.page.headsKey()`);
        still = h === heads0 ? still + 1 : 0;
        heads0 = h;
        await new Promise((r) => setTimeout(r, 250));
    }

    // -- into the age view ---------------------------------------------------
    if (!(await clickLens('age'))) {
        // Chrome hidden: set the remembered lens and reload.
        await L(`(localStorage.setItem('literate:lens', 'age'), true)`);
        await driver.boot(BASE);
        await driver.openPage(NAME);
    }
    await driver.waitFor(`!!document.querySelector('.card[data-card-id="${A}"].agetint')`, { timeout: 5000, label: 'age tint on' });
    await driver.waitFor(`document.querySelectorAll('.card[data-card-id="${B}"] .cm-age-label').length > 0`, {
        timeout: 5000,
        label: 'bands drawn',
    });
    const a1 = await look(A);
    const b1 = await look(B);
    check('both cards tinted', a1.bg !== 'rgba(0, 0, 0, 0)' && b1.bg !== 'rgba(0, 0, 0, 0)', `${a1.bg} / ${b1.bg}`);
    check('tints differ', a1.bg !== b1.bg, `${a1.bg} / ${b1.bg}`);
    check('the fresh card is warmer', warmth(b1.bg) > warmth(a1.bg), `${b1.bg} vs ${a1.bg}`);
    check(
        'old card chip reads its age',
        /^5 w/.test(a1.chip ?? ''),
        `${a1.chip} ${JSON.stringify(await L(`doc.cardAges(${JSON.stringify(A)})`))} ${JSON.stringify(await L(`doc.cards().map((c) => [c.id, c.text])`))}`,
    );
    check('fresh card chip reads now', /^now/.test(b1.chip ?? ''), b1.chip);
    check('edited code card shows two bands', b1.labels.length === 2 && b1.starts === 1, JSON.stringify(b1));
    check('untouched card is one band', a1.labels.length === 1, JSON.stringify(a1.labels));
    check('a legend shows the scale', await L(`!!document.querySelector('.agelegend .agebar')`));
    // A desktop-sized window over both cards for the pictures.
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await L(`(__lit.centerOn(420, 420), true)`);
    await driver.frames(6);
    await shot('age_view_light.png');

    // The view itself wrote nothing.
    await driver.frames(10);
    await L(`(doc.page.commitAt(Date.now()), true)`);
    check('the age view leaves the doc unchanged', (await L(`doc.page.headsKey()`)) === heads0);

    // Dark theme: the tints follow.
    await L(`(__lit.theme = 'dark', true)`);
    await driver.waitFor(
        `getComputedStyle(document.querySelector('.card[data-card-id="${A}"]')).backgroundColor !== ${JSON.stringify(a1.bg)}`,
        { timeout: 5000, label: 'dark tints' },
    );
    const a2 = await look(A);
    const b2 = await look(B);
    check('dark tints differ and stay warm-to-cool', a2.bg !== b2.bg && warmth(b2.bg) > warmth(a2.bg), `${b2.bg} / ${a2.bg}`);
    await shot('age_view_dark.png');
    await L(`(__lit.theme = 'light', true)`);

    // A new edit turns its card warm.
    await L(`(doc.spliceCard(${JSON.stringify(A)}, 0, 0, '// new\\n'), __lit.syncCards(), doc.dirty(), true)`);
    const warm = await driver.settle(
        `document.querySelector('.card[data-card-id="${A}"] .agechip')?.textContent ?? ''`,
        (t) => t.startsWith('now'),
        { timeout: 3000 },
    );
    check('a fresh edit turns its card warm', warm.startsWith('now'), warm);

    // -- out of the age view -------------------------------------------------
    await clickLens('everything');
    await driver.waitFor(`!document.querySelector('.card.agetint')`, { timeout: 5000, label: 'tints gone' });
    check('leaving removes every tint', !(await L(`!!document.querySelector('.card.agetint, .agechip')`)));
    check('leaving removes the bands', !(await L(`!!document.querySelector('.cm-age-label, .cm-age-band')`)));
    check('leaving removes the legend', !(await L(`!!document.querySelector('.agelegend')`)));

    // Back in, at phone width (last: the phone layout moves the chrome).
    await clickLens('age');
    await driver.waitFor(`!!document.querySelector('.agelegend')`, { timeout: 5000, label: 'age view again' });
    // Phone width: the legend must fit the 390 px column.
    // The phone column comes up at boot, so boot again at phone size;
    // the age view is remembered.
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await driver.boot(BASE);
    await driver.openPage(NAME);
    await driver.waitFor(`!!document.querySelector('.card[data-card-id="${B}"].agetint')`, { timeout: 10000, label: 'phone tint' });
    await driver.frames(10);
    check(
        'a prose card in the phone column wears its tint',
        await L(`[...document.querySelectorAll('.cards.phoneflow > .card.prose.agetint')].some((c) => c.offsetHeight > 0)`),
    );
    const lw = await L(`(() => { const r = document.querySelector('.agelegend')?.getBoundingClientRect(); return r ? [r.left, r.right] : null; })()`);
    check('the legend fits a phone width', !!lw && lw[0] >= 0 && lw[1] <= 390, JSON.stringify(lw));
    // A card at the column's top wears its age chip in the 14 px gap
    // above it — the same strip the fixed ▭ sheet switch rides. The
    // column's agelens padding must keep the two from meeting.
    const tucks = await L(`(() => {
        const t = document.querySelector('.flowtoggle')?.getBoundingClientRect();
        const chips = [...document.querySelectorAll('.agechip')].map((c) => c.getBoundingClientRect());
        if (!t || !chips.length) return { toggle: !!t, chips: chips.length };
        return { toggle: true, chips: chips.length,
                 hit: chips.some((c) => c.left < t.right && c.right > t.left && c.top < t.bottom && c.bottom > t.top) };
    })()`);
    check("a top card's label stays clear of the sheet switch", tucks?.hit === false, JSON.stringify(tucks));
    await shot('age_view_phone.png');
} catch (e) {
    failed++;
    console.log(`  FAIL ${e?.stack ?? e}`);
} finally {
    await L(`(localStorage.setItem('literate:lens', 'everything'), true)`).catch(() => {});
    await driver.close();
    closeVite();
}
console.log(`${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
