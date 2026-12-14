// A real library visit: the keeper's person publishes a page; a
// visitor boots `?yard` against the keeper, mounts its yard, and opens
// the page. The doc takes the `library-<host>-` id, which makes the
// visitor a guest: the lock pill and Share offer a copy that is theirs.
// Then a phone visitor: the folded bar fits a 390 px screen and Share
// offers the same copy.
//
//     node e2e/library_visit_try.js
//
// Needs the keeper debug build and current wasm packages, same as
// network_try.js.
//
// r[verify nav.catalog-ns] r[verify app.share.copy-first] r[verify app.phone.reader]
import { spawnSync } from 'node:child_process';
import { keeperBin } from './relay.js';
import { startNet } from './livenet.js';

const net = await startNet();
const [E, V] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};

// `net.url` is `?relay&library&home` — a desk boot that knows the host.
// The visitor flips `home` to `yard`: visit mode, not a desk.
const visit = net.url.replace('&home', '&yard');

try {
    // ── host side: the keeper's person publishes a yard page ──────
    const out = spawnSync(keeperBin, ['keycard', '--dir', net.keeper.dir, '--app', 'http://x/'], { encoding: 'utf8' });
    const frag = out.stdout.trim().slice(out.stdout.indexOf('#'));
    const keeperPerson = JSON.parse(Buffer.from(frag.slice('#t=keycard.'.length), 'base64url').toString()).r;
    await E.boot(net.url + frag);
    await E.waitFor(`__lit.network().connected && __lit.network().person === ${JSON.stringify(keeperPerson)}`, {
        timeout: 120000,
        label: "E is the keeper's person",
    });
    await E.openPage('yard-page');
    await E.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn hello() { "from the yard" }'); __lit.syncCards()`, true);
    const local = await E.eval('__lit.doc.id');
    await E.waitFor(`!!__lit.network().rosterOf(${JSON.stringify(local)})`, { timeout: 60000, label: 'yard-page syncs' });
    // Public-readable AND listed: access answers readers, `setListed`
    // is what files the name into the host's catalog (share.listed).
    await E.eval(`__lit.network().setListed(true)`, true);
    await E.eval(`__lit.network().access('read')`, true);
    console.log('[host] yard-page published by the keeper person');

    // ── visitor, desktop: visiting mode + catalog + fork affordance ──
    // A desktop window: the bar hides the lock pill under 880 px.
    await V.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await V.boot(visit);
    await V.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'V linked to the host' });
    ok('a ?yard boot is visiting mode', await V.eval(`__lit.network().visiting`, true));
    // Visiting makes the host's catalog the namespace — the answer
    // lands on network().catalog, never on the local shelf's pages.
    await V.waitFor(`(__lit.network().catalog ?? []).some((p) => p.name === 'yard-page')`, {
        timeout: 120000,
        label: 'yard-page in the catalog',
    });
    ok("the catalog carries the host's page", true);
    await V.waitFor(`__lit.network().arrive === 'mounted'`, { timeout: 60000, label: 'the visit lands' });
    await V.openPage('yard-page');
    await V.waitFor(`__lit.cards.some((c) => c.text && c.text.includes('from the yard'))`, { timeout: 60000, label: 'visitor reads it' });
    ok('a visitor opens the published page', true);
    const libDoc = await V.eval(`__lit.doc.id`, true);
    ok('the doc takes the library-prefixed id', /^library-/.test(libDoc), libDoc);

    // The bar offers the visitor a copy: the lock pill is the copy offer,
    // and Share has the same row. The old rail showed a "my copy" chip;
    // the rail is off now (`deskmode.legacyRail`).
    await V.waitFor(`document.querySelector('[data-testid=privacy-status-pill]')?.dataset.copyFirst === '1'`, { timeout: 30000, label: 'the copy offer' }).catch(() => {});
    const pill = await V.eval(`(() => {
        const e = document.querySelector('[data-testid=privacy-status-pill]');
        return { text: e?.textContent.trim() ?? null, shown: !!e?.offsetParent };
    })()`, true);
    ok('the lock pill offers the visitor a copy of the library page', pill.text === 'Make a copy that is yours' && pill.shown, JSON.stringify(pill));
    await V.clickQuery(`document.querySelector('[data-testid=share-qr-btn]')`);
    await V.waitFor(`!!document.querySelector('[data-testid=share-modal]')`, { timeout: 10000, label: 'Share opens' });
    const row = await V.eval(`document.querySelector('[data-testid=share-copy-for-me]')?.textContent.replace(/\\s+/g, ' ').trim() ?? null`, true);
    ok('Share offers the visitor the same copy', /^Make a copy that is yours/.test(row ?? ''), String(row));
    ok('Share offers a guest no homework link', !(await V.eval(`!!document.querySelector('[data-testid=share-assign]')`, true)));
    await V.key('Escape');

    // ── visitor, phone: the bar fits the screen ───────────────────
    // A phone visitor is a reader. The reader keeps the bar, folded, and
    // it must fit a 390 px screen with no sideways scroll.
    const [P] = await net.browsers(1, { reader: true });
    await P.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await P.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await P.boot(visit);
    await P.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'P linked' });
    await P.waitFor(`(__lit.network().catalog ?? []).some((p) => p.name === 'yard-page')`, { timeout: 120000, label: 'P sees the catalog' });
    await P.openPage('yard-page');
    await P.waitFor(`__lit.cards.length > 0`, { timeout: 60000, label: 'P reads the page' });
    ok('phone: the visit opens the library page', /^library-/.test(await P.eval(`__lit.doc.id`, true)));
    await P.waitFor(`!!document.querySelector('.deskbar [data-testid=share-qr-btn]')?.offsetParent`, { timeout: 10000, label: 'the phone bar shows Share' });
    const fit = `(() => {
        const W = innerWidth;
        const box = (e) => { const r = e.getBoundingClientRect(); return { t: (e.getAttribute('data-testid') ?? e.className.split(' ').slice(0, 2).join('.')), l: Math.round(r.left), r: Math.round(r.right), w: Math.round(r.width) }; };
        const bar = [...document.querySelectorAll('.deskbar button, .deskbar input')].map(box).filter((x) => x.w > 0);
        const modal = document.querySelector('[data-testid=share-modal]');
        return { W, scroll: document.documentElement.scrollWidth, bar: bar.length, out: bar.filter((x) => x.l < -1 || x.r > W + 1), modal: modal ? box(modal) : null };
    })()`;
    const bar = await P.eval(fit, true);
    console.log('phone bar:', JSON.stringify(bar));
    ok('phone: the folded bar fits the screen', bar.bar > 0 && bar.out.length === 0, JSON.stringify(bar.out));
    ok('phone: no sideways scroll', bar.scroll <= bar.W + 1, `${bar.scroll} > ${bar.W}`);
    // The folded bar hides the lock pill, so Share is the phone visitor's
    // way to a copy.
    await P.tapEl('.deskbar [data-testid=share-qr-btn]');
    await P.waitFor(`!!document.querySelector('[data-testid=share-copy-for-me]')`, { timeout: 10000, label: 'Share opens on the phone' });
    const sheet = await P.eval(fit, true);
    console.log('phone share:', JSON.stringify(sheet.modal));
    ok('phone: Share offers the visitor a copy', (await P.eval(`document.querySelector('[data-testid=share-copy-for-me]')?.textContent ?? ''`)).includes('Make a copy that is yours'));
    ok('phone: the Share sheet fits the screen', !!sheet.modal && sheet.modal.l >= -1 && sheet.modal.r <= sheet.W + 1, JSON.stringify(sheet.modal));
    await P.key('Escape');
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const [n, d] of [['E', E], ['V', V]]) {
        console.log(`[${n}] ` + (await d.eval(`JSON.stringify({ status: __lit.status, visiting: __lit.network().visiting, person: !!__lit.network().person, doc: __lit.doc?.id, pages: __lit.pages.map((p) => p.name).slice(0, 8) })`).catch(String)));
        for (const l of (d.consoleErrors ?? []).slice(-5)) console.log(`[${n}] ! ${l}`);
    }
} finally {
    await net.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
