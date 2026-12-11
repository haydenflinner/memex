// The reading bar's breadcrumbs (spec/chapters/07-app.typ
// `app.chrome.breadcrumbs`): open three pages in a row, then go back to
// the first one by pressing its crumb. The URL and the open page follow,
// the browser's own Forward agrees with the trail afterwards, a long
// trail folds behind an ellipsis that a keyboard can open and use, and a
// narrow bar never scrolls sideways.
//
//   LIT_BASE=http://127.0.0.1:5193/ node e2e/breadcrumbs_try.js
//   SHOTS=/some/dir node e2e/breadcrumbs_try.js   # keep screenshots
//
// r[verify app.chrome.breadcrumbs] r[verify app.chrome.breadcrumbs.back] r[verify app.chrome.breadcrumbs.collapse]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const { base, close } = await serve();
const SHOTS = process.env.SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const shot = async (d, name) => {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (s) writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const PAGES = ['help', 'words', 'htc/htc-pictures'];
const MORE = ['games/pong', 'welcome', 'games'];
const crumbs = `[...document.querySelectorAll('.readbar .crumbs .crumb[data-crumb]')].map((b) => ({ i: +b.dataset.crumb, t: b.textContent.trim(), tag: b.tagName }))`;
const here = `document.querySelector('.readbar .crumbs [aria-current="page"]')?.textContent.trim() ?? null`;
const crumbAt = (i) => `document.querySelector('.readbar .crumbs .crumb[data-crumb="${i}"]')`;
const isOpen = (name) => `(() => { const p = __lit.doc?.name?.() ?? ''; return p === ${JSON.stringify(name)} || p.endsWith('/' + ${JSON.stringify(name)}); })()`;

const d = await Driver.launch({ reader: true });
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await d.boot(base);
    await d.waitForBundle({ names: [...PAGES, ...MORE] });
    // The boot page is the trail's start; count from where PAGES[0] sits.
    await d.openPage(PAGES[0], { timeout: 60000 });
    const b = (await d.eval(crumbs)).length;
    for (const p of PAGES.slice(1)) await d.openPage(p, { timeout: 60000 });
    await d.waitFor(`${crumbs}.length === ${b + 2}`, { timeout: 10000, label: 'two more past crumbs' });
    await shot(d, 'trail-3');
    const c3 = await d.eval(crumbs);
    check('three pages in a row add two past crumbs, oldest first', c3.length === b + 2 && c3.every((c, k) => c.i === k && c.tag === 'BUTTON'), JSON.stringify(c3));
    check('the open page is the last crumb, marked current, not a button', !!(await d.eval(here)) && (await d.eval(`document.querySelector('.readbar .crumbs [aria-current="page"]').tagName`)) !== 'BUTTON');
    const depth = await d.eval(`history.state?.trail`);
    check('the history entry carries the trail depth', depth === b + 2, String(depth));

    // back to the first page by its crumb: two steps back
    await d.clickQuery(crumbAt(b));
    await d.waitFor(isOpen(PAGES[0]), { timeout: 30000, label: 'the first page opens again' });
    await sleep(400);
    const url = await d.eval(`location.pathname + location.hash`);
    check('the URL names the first page', url.includes(PAGES[0]) && !url.includes('htc-pictures'), url);
    check('the trail ends before the first page', (await d.eval(crumbs)).length === b, JSON.stringify(await d.eval(crumbs)));
    check('history went back two entries', (await d.eval(`history.state?.trail`)) === b, String(await d.eval(`history.state?.trail`)));
    await shot(d, 'back-to-first');

    // the browser's own Forward (the toolbar button's CDP twin) agrees
    const h = await d.send('Page.getNavigationHistory');
    await d.send('Page.navigateToHistoryEntry', { entryId: h.entries[h.currentIndex + 1].id });
    await d.waitFor(isOpen(PAGES[1]), { timeout: 30000, label: 'Forward opens the second page' });
    await sleep(300);
    const fw = await d.eval(crumbs);
    check('after Forward the trail ends at the first page', fw.length === b + 1, JSON.stringify(fw));

    // a long trail folds; the ellipsis opens it and keeps the keyboard
    for (const p of [PAGES[2], ...MORE]) await d.openPage(p, { timeout: 60000 });
    await d.waitFor(`!!document.querySelector('.readbar .crumbs .crumb.more')`, { timeout: 10000, label: 'the ellipsis' });
    const n = await d.eval(`history.state?.trail`);
    const folded = await d.eval(crumbs);
    check('a long trail keeps the first crumb and the last two', folded.map((c) => c.i).join(',') === `0,${n - 2},${n - 1}`, `${n}: ${JSON.stringify(folded)}`);
    await shot(d, 'folded');
    await d.clickEl('.readbar .crumbs .crumb.more');
    await d.waitFor(`${crumbs}.length === ${n}`, { timeout: 5000, label: 'the whole trail' });
    const focused = await d.eval(`document.activeElement?.dataset?.crumb ?? null`);
    check('the ellipsis moves the focus to the first crumb it showed', focused === '1', String(focused));
    await d.key('Enter');
    await d.waitFor(`${crumbs}.length === 1`, { timeout: 30000, label: 'Enter on crumb 1 goes back to it' });
    check('Enter on a crumb goes back to its page', (await d.eval(`history.state?.trail`)) === 1);

    // a narrow bar: no sideways scroll
    for (const p of [PAGES[2], ...MORE]) await d.openPage(p, { timeout: 60000 });
    await d.send('Emulation.setDeviceMetricsOverride', { width: 700, height: 800, deviceScaleFactor: 1, mobile: false });
    await sleep(600);
    const fit = await d.eval(`(() => { const b = document.querySelector('.readbar'); const c = document.querySelector('.readbar .crumbs'); return b && c ? { bar: [b.scrollWidth, b.clientWidth], doc: [document.documentElement.scrollWidth, innerWidth], n: ${crumbs}.length } : null; })()`);
    check('a narrow bar does not scroll sideways', !!fit && fit.bar[0] <= fit.bar[1] + 1 && fit.doc[0] <= fit.doc[1] + 1, JSON.stringify(fit));
    check('a narrow bar keeps one tail crumb', fit?.n === 2, JSON.stringify(fit));
    await shot(d, 'narrow');
} catch (e) {
    console.log(`  FAIL ${e?.stack ?? e}`);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'breadcrumbs: all ok' : 'breadcrumbs: FAILED');
process.exit(ok ? 0 : 1);
