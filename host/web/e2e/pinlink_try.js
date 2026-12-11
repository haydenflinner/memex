// r[verify app.link.pin]
// r[verify app.link.pin.honest]
// r[verify app.link.pin.newer]
// r[verify app.share.version]
// Version-pinned permalinks: the reader makes a pin with Share → "Copy
// link to this version", advances head, then scans the pinned link cold
// (a full reload at the pin URL, the way a QR scan lands). Read the old
// version, compare it against head, follow the toast to the newer
// version. Real browser, hit-tested presses. The address is read from
// the field the Share dialog shows, never from the clipboard: headless
// Chrome refuses clipboard reads.
import { startNet } from './livenet.js';
import { CONSOLE_ENV } from './corpus_probe.js';
import { writeFileSync } from 'node:fs';

// A scan lands on a networked app: the relay and keeper stand in for
// the real infrastructure, because the newer-version toast rides the
// social layer, which exists once the session is up.
const net = await startNet();
const base = net.base;
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
// A reader's run: the reading bar's Share menu is where a reader makes a
// pin, and a fresh profile opens in the reading view (drive.js `reader`).
const [d] = await net.browsers(1, { headless: true, reader: true, args: ['--window-size=1440,1000'] });
const ev = (e) => d.eval(e, true);
const shot = async (file) => {
    const r = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(new URL(`../../../docs/devlog/${file}`, import.meta.url), Buffer.from(r.data, 'base64'));
    console.log(`  evidence: docs/devlog/${file}`);
};
const marker = `PINNED-HEAD-MARKER-${Date.now()}`;
const TOAST = `[...document.querySelectorAll('.toast')].find((t) => t.textContent.includes('a newer version is available'))`;
// The reader's way to a pin: the reading bar's Share, then "Copy link
// to this version". The dialog shows the address in a field.
const SHARE = `document.querySelector('.readbar .rbshare > button[aria-label="Share"]')`;
const VERSION_ITEM = `[...document.querySelectorAll('.rbmenu[role="menu"] .rbitem')].find((b) => b.textContent.trim() === 'Copy link to this version')`;
const VERSION_FIELD = `document.querySelector('.rbpin .rbpinlink')`;
async function copyVersionLink(where) {
    await d.clickQuery(SHARE);
    await d.waitFor(`!!(${VERSION_ITEM})`, { timeout: 10000, label: `${where}: the Share menu is open` });
    await d.clickQuery(VERSION_ITEM);
    await d.waitFor(`!!(${VERSION_FIELD})?.value`, { timeout: 10000, label: `${where}: the link to this version is shown` });
    const shown = await ev(`(() => { const f = ${VERSION_FIELD}; const r = f.getBoundingClientRect(); return { link: f.value, w: r.width, h: r.height, head: document.querySelector('.rbpin .rbpinhead span')?.textContent ?? '' }; })()`);
    check(`${where}: the link field is on screen`, shown.w > 100 && shown.h > 10, JSON.stringify(shown));
    await d.clickQuery(`document.querySelector('.rbpin .rbpindone')`);
    await d.waitForGone('.rbpin', { timeout: 5000 });
    const pin = decodeURIComponent(/[?&]pin=([^&#\s]+)/.exec(shown.link)?.[1] ?? '');
    return { link: shown.link, pin };
}
let pin = '';
try {
    await d.boot(net.url);
    await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'linked to the host' });
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['reference/a-modest-proposal'] })`, true, 180000);
    await d.openPage('reference/a-modest-proposal', { timeout: 180000 });
    await d.waitFor(`__lit.doc.cards().length === 37`, { timeout: 30000, label: 'modest page mounted' });
    const first = await copyVersionLink('the modest page');
    pin = first.pin;
    check('Share → Copy link to this version hands out a v1 version-vector pin', pin.startsWith('v1.'), first.link.slice(0, 160));
    check('the link to this version names the page', first.link.includes('a-modest-proposal'), first.link.slice(0, 160));

    // Head advances beyond the pin: one real edit, saved through before
    // the cold scan, so the reloaded replica really is newer.
    await ev(`(() => { const c = __lit.doc.cards()[0]; __lit.doc.spliceCard(c.id, c.text.length, 0, '\\n${marker}'); __lit.doc.dirty(); __lit.syncCards(); __lit.doc.flush(); return true; })()`);
    await d.waitFor(`__lit.doc.cards().some((c) => (c.text ?? '').includes(${JSON.stringify(marker)}))`, { timeout: 10000, label: 'head edit present' });
    await d.waitFor(`__lit.pinVv() !== ${JSON.stringify(pin)}`, { timeout: 10000, label: 'head version advanced' });
    check('head advanced beyond the captured pin', true);
    const moved = await copyVersionLink('the edited page');
    check('after an edit the button pins the newer version', moved.pin.startsWith('v1.') && moved.pin !== pin, JSON.stringify({ before: pin.slice(0, 40), after: moved.pin.slice(0, 40) }));
    await d.waitForIdle();

    // ── the scan: a cold boot at the pinned URL. about:blank first, so
    // the navigation is a real load, not a same-document hash hop.
    const pinnedUrl = `${net.url}#/reference%2Fa-modest-proposal?pin=${pin}`;
    await d.navigate('about:blank');
    await d.boot(pinnedUrl, { timeout: 240000 });
    await d.waitFor(`window.__lit?.doc?.id?.startsWith('pin-')`, { timeout: 60000, label: 'pinned scratch page mounted' });
    const old = await ev(`(() => ({ marker: __lit.doc.cards().some((c) => (c.text ?? '').includes(${JSON.stringify(marker)})), cards: __lit.doc.cards().length, id: __lit.doc.id, pin: __lit.pagePins[__lit.doc.id]?.pin ?? '', name: __lit.pagePins[__lit.doc.id]?.name ?? '' }))()`);
    check('pinned URL shows the old version, not live head', old.cards === 37 && !old.marker, JSON.stringify(old));
    // A built-in page answers under the site owner (`nina/…`, sitename.ts).
    check('the scratch mount remembers its pin and page name', old.pin === pin && old.name.replace(/^nina\//, '') === 'reference/a-modest-proposal', JSON.stringify(old));
    await d.waitFor(`location.hash.includes('pin=')`, { timeout: 10000, label: 'address bar keeps the pin' });
    check('the pinned permalink survives URL rewriting', true);
    const editLocked = await ev(`(() => { const d = window.__lit?.doc; return d?.pinned === true; })()`);
    check('the projection is marked pinned (editing surface locked)', editLocked === true, String(editLocked));
    const share = await ev(`(async () => { const m = await __lit.mod('sharepage'); return m.shareUrl() ?? ''; })()`);
    check('the share link of the pinned view carries the pin', share.includes(`pin=${pin}`) && share.includes('reference/a-modest-proposal'), share);

    // The page moves under the reader: a real edit lands on the live
    // head while the pinned projection is on screen. This is the scan
    // weeks later — the print's version is no longer the page's.
    const edited = await ev(`(() => { const h = Object.values(__lit.pagePins)[0]?.head; if (!h) return 'no head handle'; const c = h.cards()[0]; h.spliceCard(c.id, c.text.length, 0, '\\n${marker}'); h.dirty(); __lit.syncCards(); h.flush(); return 'ok'; })()`);
    check('the head edit eval ran', edited === 'ok', String(edited));
    try {
        await d.waitFor(`(${TOAST}) != null`, { timeout: 30000, label: 'newer-version toast' });
    } catch (e) {
        const diag = await ev(`(() => { const h = Object.values(__lit.pagePins)[0]?.head; return { socialToasts: __lit.social().toasts(), socialReady: __lit.social().ready, headMarker: h ? h.cards().some((c) => (c.text ?? '').includes(${JSON.stringify(marker)})) : 'no-head', docId: __lit.doc?.id, status: window.__lit?.status ?? '', pinEntries: Object.keys(__lit.pagePins).length }; })()`).catch((x) => String(x));
        console.log('  diag:', JSON.stringify(diag));
        throw e;
    }
    const toast = await ev(`(() => { const t = ${TOAST}; return { compare: !![...t.querySelectorAll('.acts button')].find((b) => b.textContent.trim() === 'compare'), newer: !![...t.querySelectorAll('.acts button')].find((b) => b.textContent.trim() === 'open newer') }; })()`);
    check('toast offers compare and open newer', toast.compare && toast.newer, JSON.stringify(toast));
    await shot('pinprov-2026-12-03-pinned-toast.png');

    // compare: the pinned source against live head, in the real diff panel.
    await d.clickQuery(`[...${TOAST}.querySelectorAll('.acts button')].find((b) => b.textContent.trim() === 'compare')`);
    await d.waitFor(`!!document.querySelector('.diffpanel')`, { timeout: 15000, label: 'pin diff visible' });
    // Pierre's first mount pays a lazy chunk and a shiki warm-up; the
    // custom element's arrival is the honest "the diff is on screen".
    await d.waitFor(`!!document.querySelector('.dvmount diffs-container')`, { timeout: 90000, label: 'pin diff rendered' });
    const dv = await ev(`__lit.diffView`);
    check('compare opens the pinned/newer review in the real diff panel', dv?.kind === 'diff' && /pinned/.test(dv?.title ?? ''), JSON.stringify(dv));
    const rendered = await ev(`(() => { const deep = (el) => { let t = el.textContent ?? ''; for (const n of el.querySelectorAll('*')) { if (n.shadowRoot) t += ' ' + deep(n.shadowRoot); } return t; }; const panel = document.querySelector('.diffpanel'); return panel ? deep(panel) : ''; })()`);
    console.log('  diag: rendered diff text', rendered.length, 'chars, marker visible:', rendered.includes(marker));
    await shot('pinprov-2026-12-03-pin-diff.png');
    await d.clickQuery(`document.querySelector('.diffpanel .dvnavbtn[title^="close"]')`);
    await d.waitForGone('.diffpanel', { timeout: 10000 });

    // Still on the pinned view: its link to this version is its own pin.
    // Only now, because the sticky toast covers the right end of the
    // reading bar until the reader acts on it, and compare did.
    await d.waitFor(`(${TOAST}) == null && window.__lit?.doc?.id?.startsWith('pin-')`, { timeout: 10000, label: 'the toast is gone and the pinned view stays' });
    const onPin = await copyVersionLink('the pinned view');
    check('on the pinned view, the link to this version is the pin itself', onPin.pin === pin, JSON.stringify({ shown: onPin.pin.slice(0, 40), pin: pin.slice(0, 40) }));

    // open newer: acting on a toast dismisses it, so the second path is
    // a second scan — the way a reader who scanned again would meet it.
    await d.navigate('about:blank');
    await d.boot(pinnedUrl, { timeout: 240000 });
    await d.waitFor(`(${TOAST}) != null`, { timeout: 60000, label: 'newer-version toast on rescan' });
    await d.clickQuery(`[...${TOAST}.querySelectorAll('.acts button')].find((b) => b.textContent.trim() === 'open newer')`);
    await d.waitFor(`window.__lit?.doc && !window.__lit.doc.id.startsWith('pin-') && window.__lit.doc.cards().some((c) => (c.text ?? '').includes(${JSON.stringify(marker)}))`, { timeout: 30000, label: 'newer version open' });
    check('following the toast opens the newer version', true);
    await d.waitFor(`!location.hash.includes('pin=')`, { timeout: 10000, label: 'pin leaves the address bar' });
    check('the newer URL is the live page permalink', true);

    // ── control: a pin captured at current head offers no toast. The
    // reader makes it on the live page the toast opened.
    const { pin: headPin } = await copyVersionLink('the live page');
    check('the live page hands out a pin of its own head', headPin.startsWith('v1.') && headPin !== pin, headPin.slice(0, 40));
    await d.navigate('about:blank');
    await d.boot(`${net.url}#/reference%2Fa-modest-proposal?pin=${headPin}`, { timeout: 240000 });
    await d.waitFor(`window.__lit?.doc?.id?.startsWith('pin-')`, { timeout: 60000, label: 'head-pin scratch mounted' });
    await new Promise((r) => setTimeout(r, 5000));
    const noToast = await ev(`(${TOAST}) == null`);
    check('a pin at current head offers no newer-version toast', noToast === true, String(noToast));

    // ── control: a malformed pin fails honestly — rejected in the open,
    // and the reader stays exactly where they were.
    const beforeBad = await ev(`window.__lit?.doc?.id ?? ''`);
    await ev(`location.hash = '#/reference%2Fa-modest-proposal?pin=v2.zzzz'`);
    await new Promise((r) => setTimeout(r, 3000));
    const bad = await ev(`(() => ({ status: window.__lit?.status ?? '', id: window.__lit?.doc?.id ?? '' }))()`);
    check('a foreign pin envelope is rejected in the open', /bad version pin/.test(bad.status) && bad.id === beforeBad, JSON.stringify(bad));

    for (const e of d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(String(e))))) check('no console errors', false, e);
} finally {
    await net.stop();
}
console.log(ok ? 'pinlink ok' : 'PINLINK FAILED');
process.exit(ok ? 0 : 1);
