// Zero apparent data loss: a page's title and the person's name are
// never forgotten. One Chrome profile (shared IndexedDB and
// localStorage) drives the real header title field (`.db-title`)
// through every way a rename can end, then reloads, closes the tab and
// opens a new one, and checks that every surface agrees on the name:
// the header field, the page's own `title` meta (the Loro doc), the
// Drive picker row, the tab title (`document.title`), and the URL
// slug (which a title rename must NOT move).
//
//     node e2e/durability_identity_and_names.js
//
// Commit triggers covered: Enter, blur (Tab), opening another page
// from the Drive picker right after typing, a reload 0 ms after the
// last keystroke (no blur, no Enter), and closing the tab right after
// the last keystroke. The presence name (the name other people see on
// this person's cursor) must also stay the same across reload, a new
// tab, and offline reload.
//
// r[verify app.pages.title-durable]
// r[verify app.presence.name-stable]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checker, openTab, closeTab, reload, rebooted, appErrors, sleep } from './durability_kit.js';

const { base, close: closeVite } = await serve();
const profile = mkdtempSync(join(tmpdir(), 'durability-names-'));
const { check, done } = checker('durability_identity_and_names');
const root = await Driver.launch({ headless: true, profile, args: ['--window-size=1400,900'] });
let d = root;
const js = JSON.stringify;

/// Every surface that names the open page, read in one go.
const surfaces = async (tab) =>
    tab.eval(`(() => ({
        id: __lit.doc?.id,
        slug: __lit.doc?.name(),
        meta: __lit.doc?.page.metaGet('title') ?? '',
        field: document.querySelector('.db-title')?.value ?? document.querySelector('.db-title-static')?.textContent ?? null,
        tab: document.title,
        hash: decodeURIComponent(location.hash),
    }))()`);

/// The Drive picker's row for page `id`, opened and closed by real clicks.
const driveRow = async (tab, id) => {
    await tab.clickEl('[data-testid="home-picker-btn"]');
    await tab.waitForEl('.dp-list', { timeout: 10000 });
    await tab.frames(2);
    const row = await tab.eval(`(() => {
        const rows = [...document.querySelectorAll('.dp-row')];
        const want = ${js(id)};
        // a row's link carries the page; the open page has the "Open" mark
        const cur = rows.find((r) => r.classList.contains('cur'));
        return { n: rows.length, cur: cur ? cur.querySelector('.dp-name')?.textContent.trim() : null,
                 names: rows.map((r) => r.querySelector('.dp-name')?.textContent.trim()) };
    })()`);
    await tab.clickEl('.dp-close');
    await tab.waitForGone('.dp-list', { timeout: 10000 });
    return row;
};

/// Put `text` into the header title field the way a person does:
/// click it, clear it, type. Leaves the field focused (no commit).
const typeTitle = async (tab, text) => {
    await tab.waitForEl('.db-title', { visible: true, timeout: 15000 });
    await tab.clickEl('.db-title');
    await tab.key('End');
    const len = await tab.eval(`document.querySelector('.db-title').value.length`);
    for (let i = 0; i < len; i++) await tab.key('Backspace');
    await tab.typeKeys(text, { cps: 80 });
};

const openNew = async (tab, slug) => {
    await tab.eval(`__lit.openPage(${js(slug)})`, true);
    await tab.waitFor(`__lit.doc?.name() === ${js(slug)} && !!document.querySelector('.db-title')`, { timeout: 30000, label: `page ${slug} open` });
    await tab.waitForIdle();
};

/// The surfaces agree on `title` for page `slug` (the slug unchanged).
const agree = async (tab, slug, title, when) => {
    const s = await surfaces(tab);
    check(`${when}: the page's title meta is "${title}"`, s.meta === title, s);
    check(`${when}: the header field shows "${title}"`, s.field === title, s);
    check(`${when}: the tab title names "${title}"`, s.tab.includes(title), s);
    check(`${when}: the slug stays ${slug}`, s.slug === slug && s.hash.startsWith(`#/${slug}`), s);
    const row = await driveRow(tab, s.id);
    check(`${when}: the Drive picker lists the open page as "${title}"`, row.cur === title, row);
    return s;
};

try {
    await d.boot(`${base}?nomint`);

    // ── 1. Enter commits ────────────────────────────────────────────
    await openNew(d, 'dur-enter');
    await typeTitle(d, 'Enter Title');
    await d.key('Enter');
    await d.waitForIdle();
    await agree(d, 'dur-enter', 'Enter Title', 'Enter');
    await reload(d);
    await d.openPage('dur-enter');
    await agree(d, 'dur-enter', 'Enter Title', 'Enter, after reload');

    // ── 2. blur (Tab away) commits ──────────────────────────────────
    await openNew(d, 'dur-blur');
    await typeTitle(d, 'Blur Title');
    await d.key('Tab');
    await d.waitForIdle();
    await agree(d, 'dur-blur', 'Blur Title', 'blur');

    // ── 3. opening another page right after typing commits ─────────
    await openNew(d, 'dur-switch');
    await typeTitle(d, 'Switch Title');
    // a real press on the home mark moves focus off the field first
    await d.clickEl('[data-testid="home-picker-btn"]');
    await d.waitForEl('.dp-list', { timeout: 10000 });
    const other = await d.eval(`[...document.querySelectorAll('.dp-row')].findIndex((r) => !r.classList.contains('cur'))`);
    check('switch: the Drive picker offers another page', other >= 0, String(other));
    await d.clickQuery(`[...document.querySelectorAll('.dp-row')].filter((r) => !r.classList.contains('cur'))[0]`);
    await d.waitFor(`__lit.doc?.name() !== 'dur-switch'`, { timeout: 15000, label: 'another page open' });
    await d.waitForIdle();
    await d.openPage('dur-switch');
    await agree(d, 'dur-switch', 'Switch Title', 'switch away and back');

    // ── 4. reload 0 ms after the last keystroke (no blur, no Enter) ─
    await openNew(d, 'dur-reload');
    await typeTitle(d, 'Reload Title');
    await d.eval('window.__preReload = 1');
    await d.send('Page.reload', {});
    await rebooted(d);
    await d.openPage('dur-reload');
    await agree(d, 'dur-reload', 'Reload Title', 'reload right after typing');

    // ── 5. close the tab right after typing, open a new one ─────────
    await openNew(d, 'dur-close');
    await typeTitle(d, 'Close Title');
    const t2 = await openTab(d);
    await closeTab(d);
    d = t2;
    await d.boot(`${base}?nomint#/dur-close`);
    await d.openPage('dur-close');
    await agree(d, 'dur-close', 'Close Title', 'tab closed right after typing, new tab');

    // ── 6. every renamed page still has its title after one more reload
    await reload(d);
    for (const [slug, title] of [['dur-enter', 'Enter Title'], ['dur-blur', 'Blur Title'], ['dur-switch', 'Switch Title'], ['dur-reload', 'Reload Title'], ['dur-close', 'Close Title']]) {
        await d.openPage(slug);
        const s = await surfaces(d);
        check(`final: ${slug} is still "${title}"`, s.meta === title && s.field === title, s);
    }
    const rows = await driveRow(d, null);
    for (const title of ['Enter Title', 'Blur Title', 'Switch Title', 'Reload Title', 'Close Title'])
        check(`final: the Drive picker lists "${title}"`, rows.names.includes(title), rows.names);

    // ── 7. Escape cancels: the old title stays ──────────────────────
    await d.openPage('dur-enter');
    await typeTitle(d, 'Never Saved');
    await d.key('Escape');
    await d.waitForIdle();
    const esc = await surfaces(d);
    check('Escape: the old title stays', esc.meta === 'Enter Title' && esc.field === 'Enter Title', esc);

    // ── 8. the presence name stays across reload, new tab, offline ──
    const nameOf = (tab) => tab.eval(`__lit.presence?.()?.self?.name ?? null`);
    const n0 = await nameOf(d);
    check('presence: this person has a name', typeof n0 === 'string' && n0.length > 0, String(n0));
    await reload(d);
    const n1 = await nameOf(d);
    check('presence: the name survives a reload', n1 === n0, `${n0} → ${n1}`);
    const t3 = await openTab(d);
    await t3.boot(`${base}?nomint`);
    const n2 = await nameOf(t3);
    check('presence: a second tab in the profile has the same name', n2 === n0, `${n0} → ${n2}`);
    await closeTab(t3);
    await d.setOffline(true).catch((e) => check('offline: the network could be cut', false, e.message));
    await reload(d).catch((e) => check('offline: the app reloads offline', false, e.message));
    const n3 = await nameOf(d).catch(() => null);
    check('presence: the name survives an offline reload', n3 === n0, `${n0} → ${n3}`);
    await d.openPage('dur-reload').catch(() => {});
    const off = await surfaces(d).catch((e) => ({ err: e.message }));
    check('offline: a renamed page keeps its title on an offline reload', off.meta === 'Reload Title' && off.field === 'Reload Title', off);
    await d.setOffline(false).catch(() => {});

    const errs = appErrors(d);
    check('no app errors in the console', errs.length === 0, errs.slice(0, 5).join(' | '));
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close().catch(() => {});
    await root.close().catch(() => {});
    rmSync(profile, { recursive: true, force: true });
    closeVite();
}
done();
