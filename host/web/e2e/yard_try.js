// The empty yard. A fresh keeper publishes nothing; a visit must still
// land — "no published pages" with a way back to the visitor's desk —
// and never sit on "waiting on a link" with a blank page. This is the
// nina.family first-visit regression: a rebuilt keeper drops its names
// table, every visitor hung.
//
//     node e2e/yard_try.js
//
// r[verify nav.yard-empty]
import { startNet } from './livenet.js';

const net = await startNet();
const [V] = await net.browsers(1);
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const visit = net.url.replace('&home', '');

try {
    await V.boot(visit);
    await V.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'linked to the host' });

    // The keeper's person publishes nothing: the catalog answer is
    // empty, and the arrival still resolves.
    await V.waitFor(`__lit.network().arrive === 'mounted'`, { timeout: 120000, label: 'arrival resolves' });
    ok('an empty catalog lands, never waits', true);
    ok(
        'the dead end is named',
        (await V.eval(`__lit.status`, true)).includes('no published pages'),
        await V.eval(`__lit.status`, true),
    );
    ok('the catalog is empty, not absent', (await V.eval(`JSON.stringify(__lit.network().catalog)`, true)) === '[]');

    // The status line shows the desk escape.
    const desk = await V.eval(
        `[...document.querySelectorAll('.status .tabgrab')].map((b) => b.textContent.trim())`,
        true,
    );
    ok('a way back to My pages is shown', desk.includes('My pages'), JSON.stringify(desk));

    // And it isn't stuck behind "waiting on a link".
    ok(
        'no armed-link wait remains',
        (await V.eval(`__lit.status`, true)) !== 'waiting on a link' ||
            (await V.eval(`__lit.status`, true)).includes('no published pages'),
    );
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    console.log(`[V] ` + (await V.eval(`JSON.stringify({ status: __lit.status, arrive: __lit.network().arrive, visiting: __lit.network().visiting, catalog: __lit.network().catalog, doc: __lit.doc?.id })`).catch(String)));
    for (const l of (V.consoleAll ?? []).filter((l) => !l.startsWith('[rtc]')).slice(-15)) console.log(`[V]   ${l}`);
    for (const l of (V.consoleErrors ?? []).slice(-5)) console.log(`[V] ! ${l}`);
} finally {
    await net.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
