// A real library visit: the keeper's person publishes a page; a
// visitor boots `?yard` against the keeper, mounts its yard, and opens
// the page — the doc takes the `library-<host>-` id, which turns on the
// visitor-only affordances desk boots never render (the "fork" chip,
// the yard→desk hop, visit status). Then the same checks at phone
// size, where the rail once clipped the fork chip off its right edge.
//
//     node e2e/library_visit_try.js
//
// Needs the keeper debug build and current wasm packages, same as
// network_try.js.
//
// r[verify nav.catalog-ns] r[verify app.phone.tray]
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

    // Rail open: the fork chip and the yard↔desk hop appear for a
    // visitor — both are absent on a plain desk boot.
    await V.eval(`document.querySelector(".chromeedge")?.click()`, true);
    await new Promise((r) => setTimeout(r, 600));
    const desk = await V.eval(`(() => {
        const a = document.querySelector('aside');
        const chips = [...a.querySelectorAll('.patchchip')].map((c) => c.textContent.trim());
        const hop = [...a.querySelectorAll('button')].map((b) => b.textContent.trim()).filter((t) => /yard|desk/.test(t));
        return { chips, hop };
    })()`, true);
    console.log('visitor rail:', JSON.stringify(desk));
    ok("the fork chip renders for a visitor's library page", desk.chips.some((t) => t === 'my copy'), desk.chips.join(','));
    ok('the rail offers the desk↔yard hop', desk.hop.length > 0, JSON.stringify(desk.hop));

    // ── visitor, phone: the fork chip must fit inside the rail ────
    const [P] = await net.browsers(1);
    await P.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await P.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await P.boot(visit);
    await P.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'P linked' });
    await P.waitFor(`(__lit.network().catalog ?? []).some((p) => p.name === 'yard-page')`, { timeout: 120000, label: 'P sees the catalog' });
    await P.openPage('yard-page');
    await P.waitFor(`__lit.cards.length > 0`, { timeout: 60000, label: 'P reads the page' });
    await P.eval(`document.querySelector(".chromeedge")?.click()`, true);
    await new Promise((r) => setTimeout(r, 700));
    const phone = await P.eval(`(() => {
        const a = document.querySelector('aside');
        const ar = a.getBoundingClientRect();
        const chip = [...a.querySelectorAll('.patchchip')].find((c) => c.textContent.trim() === 'my copy');
        const r = chip?.getBoundingClientRect();
        return {
            client: a.clientWidth, scroll: a.scrollWidth, railL: Math.round(ar.left), railR: Math.round(ar.right),
            fork: r ? { l: Math.round(r.left), r: Math.round(r.right), w: Math.round(r.width) } : null,
        };
    })()`, true);
    console.log('phone rail:', JSON.stringify(phone));
    ok('phone: the fork chip renders', !!phone.fork);
    if (phone.fork)
        ok(
            'phone: the fork chip fits inside the rail',
            phone.fork.l >= phone.railL - 1 && phone.fork.r <= phone.railR + 1,
            `chip [${phone.fork.l},${phone.fork.r}] vs rail [${phone.railL},${phone.railR}]`,
        );
    ok('phone: no horizontal rail overflow', phone.scroll <= phone.client + 1, `${phone.scroll} > ${phone.client}`);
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
