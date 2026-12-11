// Page-index ↔ switcher consistency E2E: the seeded index pages and
// the page switcher must describe the same page set. Covers the
// divergence paths the reconcile work fixed: tombstoned leaves keeping
// their index links, links resurrecting blank shadows instead of the
// seed, orphaned docs invisible to the manifest, zombie manifest ids,
// and book-name queries listing members.
import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const driver = await Driver.launch();
const results = [];
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}`);
// Every text that is one link and nothing else, with or without a
// label: an index row is `[[games/pong|pong]]`, the book claim is
// `[[shelf/play]]`. The name is what stands before the `|`.
const LINKS = `__lit.doc.texts().map(t => /^\\[\\[([^\\[\\]|]+)(?:\\|[^\\[\\]]*)?\\]\\]$/.exec(t.content.trim())).filter(Boolean).map(m => m[1])`;
// shipped pages live under a namespace (`play/games`, `games/pong`), match by tail
const onPage = (n) => `__lit.pages.find(p => p.id === __lit.pageId)?.name?.split('/').pop() === '${n}'`;
const tail = (n) => n.slice(n.lastIndexOf('/') + 1);
// (Re)boot and wait for the shelf: the old `seeds` boot mark is gone,
// the dev bundle mint lands the index pages after boot.
const reboot = async () => {
    await driver.navigate(BASE);
    await driver.waitForApp();
    await driver.waitForBundle({ names: ['games', 'tetris', 'arcade'] });
};
try {
    await driver.boot(BASE, { bundle: true });

    // Fresh boot: every bare [[link]] on the games index resolves to a
    // searchable page, and vice versa.
    await driver.eval(`__lit.openPage('games')`, true);
    await driver.waitFor(onPage('games'), { timeout: 15000 });
    const links = await driver.eval(LINKS);
    // A link spells a built-in page without the site owner (`games/pong`);
    // the page is `nina/games/pong`.
    const names = new Set(
        (await driver.eval(`__lit.pages.map(p => p.name)`)).map((n) => n.toLowerCase().replace(/^nina\//, '')),
    );
    ok('the games index lists its games', links.includes('games/pong') && links.length > 10);
    const dangling = links.filter((l) => !names.has(l.toLowerCase()));
    ok('every games index link resolves to a page', dangling.length === 0);
    if (dangling.length) console.log('  dangling:', dangling);

    // Delete a seeded game through the real UI (confirm auto-accepted).
    // (`delete this page —`, not the 🧹 "delete this page's history".)
    // then reload, the tombstone persists and the index link is gone.
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(onPage('pong'), { timeout: 15000 });
    // A real press: the app refuses this command from a scripted click.
    await driver.clickQuery(`[...document.querySelectorAll('button')].find(b => b.title.startsWith('delete this page —'))`);
    await driver.waitFor(`!__lit.pages.some(p => (p.name === 'pong' || p.name.endsWith('/pong')))`, { timeout: 15000 });
    await driver.waitForIdle();
    await reboot();
    // Negative check over the dev mint's window (~10s after boot): the
    // mint must not re-forge a tombstoned page.
    // APP BUG: src/publish.ts buildBundle (line ~53) only checks
    // shelf.names, not shelf.gone, the DEV boot auto-mint (App.svelte
    // `pubBundle({ dryRun: true, noTapes: true })`) re-mints a deleted
    // bundle page on every dev boot, so this check fails under vite dev.
    const resurrected = await driver.holds(`__lit.pages.some(p => (p.name === 'pong' || p.name.endsWith('/pong')))`, { timeout: 15000 });
    ok('deleted seed stays out of the switcher', !resurrected);
    await driver.eval(`__lit.openPage('games')`, true);
    await driver.waitFor(onPage('games'), { timeout: 15000 });
    const links2 = await driver.eval(LINKS);
    ok('deleted seed link pruned from the index', !links2.includes('games/pong'));

    // Following the dead link resurrects the real seed, source and
    // index link both come back.
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(onPage('pong'), { timeout: 30000 });
    ok(
        'resurrected seed carries its code',
        (await driver.eval(`__lit.doc.page.source().length`)) > 100,
    );
    await driver.eval(`__lit.openPage('games')`, true);
    await driver.waitFor(onPage('games'), { timeout: 15000 });
    ok(
        'resurrected page regains its index link',
        (await driver.eval(LINKS)).includes('games/pong'),
    );

    // A stored page dropped from the manifest adopts back on boot.
    await driver.eval(`__lit.openPage('my-orphan')`, true);
    await driver.waitFor(`__lit.pages.some(p => p.name === 'my-orphan')`, { timeout: 15000 });
    await driver.eval(
        `(async () => {
            const id = __lit.pageId;
            __lit.shelf.order = __lit.shelf.order.filter((x) => x !== id);
            delete __lit.shelf.names[id];
            await __lit.saveWs();
        })()`,
        true,
    );
    await reboot();
    ok(
        'orphaned page adopts back into the manifest',
        await driver.eval(`__lit.pages.some(p => p.name === 'my-orphan')`),
    );

    // A manifest id with no stored page drops, no 'untitled' ghost.
    await driver.eval(
        `(async () => {
            __lit.shelf.order.push('deadbeef-0000-0000-0000-000000000000');
            __lit.shelf.names['deadbeef-0000-0000-0000-000000000000'] = 'ghost';
            await __lit.saveWs();
        })()`,
        true,
    );
    await reboot();
    ok(
        'zombie manifest entry drops',
        !(await driver.eval(`__lit.pages.some(p => p.id === 'deadbeef-0000-0000-0000-000000000000')`)),
    );

    // A query naming a book lists its members, `games` shows what the
    // games index shows.
    await driver.eval(`__lit.query('games')`);
    const rows = (await driver.eval(`__lit.filtered.map(r => r.name)`)).map(tail);
    ok(
        "'games' query lists member pages",
        rows.includes('pong') && rows.includes('tetris') && rows.includes('arcade'),
    );
    await driver.eval(`__lit.query('pong')`);
    const rows2 = (await driver.eval(`__lit.filtered.map(r => r.name)`)).map(tail);
    // content-search hits ride under the name matches, the name match leads
    if (rows2[0] !== 'pong') console.log('  pong rows:', rows2);
    ok("leaf query still matches by name", rows2[0] === 'pong');
} finally {
    for (const r of results) console.log(r);
    if (driver.consoleErrors?.length) console.log('console errors:', driver.consoleErrors);
    driver.proc.kill('SIGKILL');
    close();
}
// The exit code is the result: without it a failed run answered 0.
process.exit(results.length && results.every((r) => r.startsWith('ok')) ? 0 : 1);
