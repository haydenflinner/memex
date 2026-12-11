// Storage resilience. (1) Export everything, clear every byte of browser
// storage for the origin, import the zip back: every page returns with
// its name, title, cards (kind, text, place), strokes and layers, and
// the Drive picker lists each page by its title. (2) Damaged cached
// metadata (a truncated shelf in IndexedDB, junk in the localStorage
// keys the app reads at boot) never wipes the valid page documents:
// the pages come back by name with their content.
//
//     node e2e/durability_storage_and_export.js
//
// The export runs through the command menu (SPC, "export everything",
// Enter) and lands as a real download; the import answers the file
// chooser the command opens. `showSaveFilePicker` is removed so the
// export takes the download path every browser has.
//
// r[verify app.export.round-trip]
// r[verify app.pages.title-durable]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdtempSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checker, reload, appErrors, sleep } from './durability_kit.js';

const { base, close: closeVite } = await serve();
const profile = mkdtempSync(join(tmpdir(), 'durability-export-'));
const downloads = mkdtempSync(join(tmpdir(), 'durability-dl-'));
const { check, done } = checker('durability_storage_and_export');
const d = await Driver.launch({ headless: true, profile, args: ['--window-size=1400,900'] });
const js = JSON.stringify;
const origin = new URL(base).origin;

/// Run a command-menu command by its label, with real keys.
const command = async (label) => {
    await d.eval(`document.activeElement?.blur?.()`);
    await d.key('Escape');
    await d.key(' ');
    await d.waitFor(`!!document.querySelector('.cmdmenu') && document.activeElement === document.querySelector('.cmdmenu input')`, { timeout: 8000, label: 'command menu open' });
    await d.type(label);
    await d.waitFor(`(document.querySelector('.cmdrow')?.textContent ?? '').includes(${js(label)})`, { timeout: 8000, label: `"${label}" is the top row` });
    await d.key('Enter');
};

/// A page snapshot that must survive: title, cards, strokes, layers.
const snapshot = (slug) =>
    d.eval(`(async () => {
        await __lit.openPage(${js(slug)});
        const doc = __lit.doc;
        return {
            slug: doc.name(),
            title: doc.page.metaGet('title') ?? '',
            cards: doc.cards().map((c) => [c.kind, c.text, Math.round(c.x), Math.round(c.y), Math.round(c.w)]).sort((a, b) => (a[1] < b[1] ? -1 : 1)),
            strokes: doc.strokes().length,
            layers: doc.layers().map((l) => l.id).sort(),
        };
    })()`, true);

const makePage = async (slug, title, cards, { stroke = false } = {}) => {
    await d.eval(`__lit.openPage(${js(slug)})`, true);
    await d.waitFor(`__lit.doc?.name() === ${js(slug)}`, { timeout: 30000, label: `page ${slug}` });
    await d.eval(`(() => {
        __lit.mode = 'edit';
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        for (const [x, y, kind, text] of ${js(cards)}) __lit.doc.addCard(x, y, 420, kind, text);
        __lit.doc.addLayer(${js(slug + '-layer')}, 'notes');
        __lit.doc.dirty(); __lit.syncCards();
    })()`);
    if (stroke) {
        await d.eval(`(() => { __lit.tool = 'draw'; __lit.pen?.reset?.(); })()`);
        const at = await d.eval(`(() => { const r = document.querySelector('.canvas-wrap canvas').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height - 80]; })()`);
        const n0 = await d.eval(`__lit.doc.strokes().length`);
        await d.stroke(Array.from({ length: 8 }, (_, i) => [at[0] - 60 + i * 15, at[1] + (i % 2) * 8]));
        await d.waitFor(`__lit.doc.strokes().length > ${n0}`, { timeout: 10000, label: 'stroke landed' });
        await d.eval(`__lit.tool = 'select'`).catch(() => {});
    }
    // the title through the header field, committed with Enter
    await d.waitForEl('.db-title', { visible: true });
    await d.clickEl('.db-title');
    await d.key('End');
    const len = await d.eval(`document.querySelector('.db-title').value.length`);
    for (let i = 0; i < len; i++) await d.key('Backspace');
    await d.typeKeys(title, { cps: 80 });
    await d.key('Enter');
    await d.waitForIdle();
};

const drivePickerNames = async () => {
    await d.clickEl('[data-testid="home-picker-btn"]');
    await d.waitForEl('.dp-list', { timeout: 10000 });
    await d.frames(2);
    const names = await d.eval(`[...document.querySelectorAll('.dp-row .dp-name')].map((e) => e.textContent.trim())`);
    await d.clickEl('.dp-close');
    await d.waitForGone('.dp-list');
    return names;
};

const PAGES = [
    ['ex-notes', 'Export Notes', [[80, 80, 'code', 'fn double(x: int) -> int { x * 2 }\ncheck double(21) == 42\n'], [80, 360, 'prose', '= Groceries\n- milk\n- bread\n']], { stroke: true }],
    ['ex-second', 'Second Page', [[80, 80, 'prose', 'Plain words, *some emphasis*.\n'], [560, 80, 'code', '// a second code card\nlet n = 3\n']]],
];

try {
    // the download path every browser has
    await d.send('Page.addScriptToEvaluateOnNewDocument', { source: `try { delete window.showSaveFilePicker; window.showSaveFilePicker = undefined; } catch {}` });
    await d.boot(`${base}?nomint`);

    // ── 1. pages with titles, code, prose, a stroke and layers ─────
    for (const [slug, title, cards, opts] of PAGES) await makePage(slug, title, cards, opts);
    const before = {};
    for (const [slug] of PAGES) before[slug] = await snapshot(slug);
    check('setup: the pages hold what was put on them', before['ex-notes'].title === 'Export Notes' && before['ex-notes'].cards.length === 2 && before['ex-notes'].strokes >= 1 && before['ex-second'].title === 'Second Page', js(before));

    // ── 2. export everything as a download ─────────────────────────
    await d.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads, eventsEnabled: true }).catch(async () => {
        await d.send('Page.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads });
    });
    await command('export everything');
    let zip = null;
    for (let i = 0; i < 300 && !zip; i++) {
        const f = readdirSync(downloads).find((n) => n.endsWith('.zip'));
        if (f && statSync(join(downloads, f)).size > 0) zip = join(downloads, f);
        else await sleep(100);
    }
    check('export: a zip downloads', !!zip, readdirSync(downloads).join(','));
    await d.waitForStatus(/exported \d+ page/, { timeout: 30000 }).catch(() => {});
    const status = await d.eval('__lit.status');
    check('export: the status counts the pages', /exported [2-9]\d* page/.test(status), status);
    await sleep(500);

    // ── 3. clear every byte of storage, reload: the pages are gone ─
    await d.send('Storage.clearDataForOrigin', { origin, storageTypes: 'all' });
    await reload(d);
    const gone = await d.eval(`__lit.pages.map((p) => p.name ?? p)`);
    check('clear: the cleared profile no longer lists the pages', !gone.includes('ex-notes') && !gone.includes('ex-second'), js(gone));

    // ── 4. import the zip back through the file chooser ────────────
    await d.send('DOM.enable');
    await d.send('Page.setInterceptFileChooserDialog', { enabled: true });
    const chooser = d.waitEvent('Page.fileChooserOpened', { timeout: 15000 });
    await command('import everything');
    const ev = await chooser;
    await d.send('DOM.setFileInputFiles', { files: [zip], backendNodeId: ev.params.backendNodeId });
    await d.waitForStatus(/imported \d+ page|import everything failed/, { timeout: 60000 }).catch(async (e) => {
        throw new Error(`${e.message}; status ${js(await d.eval('__lit.status'))}; errors ${d.consoleErrors.slice(-5).join(' | ')}`);
    });
    const imp = await d.eval('__lit.status');
    check('import: the status counts both pages', /imported [2-9]\d* page/.test(imp) && !/could not read/.test(imp), imp);

    // ── 5. every page is back, whole ───────────────────────────────
    // the picker first, before any page is opened (opening one backfills it)
    const listed = await drivePickerNames();
    for (const [, title] of PAGES) check(`round trip: the Drive picker lists "${title}" before any page is opened`, listed.includes(title), js(listed));
    for (const [slug] of PAGES) {
        const after = await snapshot(slug);
        const b = before[slug];
        check(`round trip: ${slug} keeps its name`, after.slug === slug, js(after.slug));
        check(`round trip: ${slug} keeps its title "${b.title}"`, after.title === b.title, js(after.title));
        check(`round trip: ${slug} keeps every card's kind, text and place`, js(after.cards) === js(b.cards), `${js(after.cards)} vs ${js(b.cards)}`);
        check(`round trip: ${slug} keeps its strokes`, after.strokes === b.strokes, `${after.strokes} vs ${b.strokes}`);
        check(`round trip: ${slug} keeps its layers`, js(after.layers) === js(b.layers), `${js(after.layers)} vs ${js(b.layers)}`);
    }

    // ── 6. a reload after the import keeps it all ──────────────────
    await reload(d);
    for (const [slug] of PAGES) {
        const again = await snapshot(slug);
        check(`after reload: ${slug} is unchanged`, js(again) === js(before[slug]), `${js(again)} vs ${js(before[slug])}`);
    }

    // ── 7. damaged cached metadata never wipes valid page docs ─────
    await d.waitForIdle();
    await sleep(500);
    await d.eval(`(async () => {
        // junk in the localStorage keys the app reads at boot
        for (let i = 0; i < localStorage.length; i++) {
            const k = localStorage.key(i);
            if (/^lit:view:/.test(k)) localStorage.setItem(k, '{"truncated');
        }
        localStorage.setItem('nina:profiles', 'not json [');
        // a truncated shelf in IndexedDB (the bytes of a torn write)
        const db = await new Promise((ok, fail) => { const r = indexedDB.open('literate'); r.onsuccess = () => ok(r.result); r.onerror = () => fail(r.error); });
        const raw = await new Promise((ok) => { const r = db.transaction('pages').objectStore('pages').get('shelf'); r.onsuccess = () => ok(r.result); r.onerror = () => ok(null); });
        if (raw instanceof Uint8Array && raw.byteLength > 8) {
            await new Promise((ok) => { const tx = db.transaction('pages', 'readwrite'); tx.objectStore('pages').put(raw.slice(0, Math.floor(raw.byteLength / 3)), 'shelf'); tx.oncomplete = ok; tx.onerror = ok; });
        }
        db.close();
        return raw ? raw.byteLength : -1;
    })()`, true);
    await reload(d);
    const after = await d.eval(`__lit.pages.map((p) => p.name ?? p)`);
    for (const [slug] of PAGES) check(`damaged shelf: ${slug} is still listed`, after.includes(slug), js(after));
    const listed2 = await drivePickerNames();
    for (const [, title] of PAGES) check(`damaged shelf: the Drive picker lists "${title}" again before any page is opened`, listed2.includes(title), js(listed2));
    for (const [slug] of PAGES) {
        const s = await snapshot(slug);
        check(`damaged shelf: ${slug} keeps its content and title`, js(s.cards) === js(before[slug].cards) && s.title === before[slug].title, js(s));
    }

    const errs = appErrors(d, [/unreadable carry doc/, /quarantined/]);
    check('no app errors in the console', errs.length === 0, errs.slice(0, 4).join(' | '));
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close().catch(() => {});
    rmSync(profile, { recursive: true, force: true });
    rmSync(downloads, { recursive: true, force: true });
    closeVite();
}
done();
