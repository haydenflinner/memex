// Speculative fetches on a visit (spec app.load.prefetch): a page open
// subscribes ahead to at most the first 3 page links a reader meets,
// none on cell data or on a phone whose browser has no
// navigator.connection, and a click still opens any link.
//
// The operator publishes 18 pages t0..t17 and a `hub` page that links
// to all of them. The hub's cards are added bottom first, so doc order
// and reading order differ: the top card links t0 t1 t2. Three fresh
// visitors land on `#/hub`: a desktop Chrome, the same with a cellular
// connection, and a phone viewport with no Network Information API (an
// iPhone in Safari). Each run prints the page subscriptions the visit
// made, so the before/after counts read off the log.
//
//     node e2e/prefetch_try.js
// r[verify app.load.prefetch-first] r[verify app.load.prefetch-cell]
// r[verify app.load.prefetch-unknown] r[verify app.load.prefetch-click]
import { spawnSync } from 'node:child_process';
import { keeperBin } from './relay.js';
import { startNet } from './livenet.js';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const N = 18;
const net = await startNet();
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const visit = net.url.replace('&home', '&yard') + '#/hub';

// The visit's page subscriptions: every roster the hub asked the host
// for, and which of them are the t* pages.
const SUBS = `(() => {
    const subs = new Set((__lit.network().debug()?.subs ?? []).map((s) => s.page));
    const keyOf = (id) => id.slice(id.indexOf('-', 'library-'.length) + 1).slice(0, 8);
    const targets = (__lit.pages || []).filter((p) => /^t\\d+$/.test(p.name) && subs.has(keyOf(p.id))).map((p) => p.name);
    return JSON.stringify({ subs: subs.size, targets: targets.sort((a, b) => +a.slice(1) - +b.slice(1)) });
})()`;

// A visited page's doc carries no name of its own; the shelf names it.
const ON = (name) => `((__lit.pages || []).find((p) => p.name === ${JSON.stringify(name)})?.id === __lit.doc?.id)`;

async function visitor(label, prep) {
    const [V] = await net.browsers(1);
    try {
        await prep(V);
        await V.boot(visit);
        await V.waitFor(`${ON('hub')} && __lit.cards.length >= 3`, { timeout: 120000, label: `${label}: hub lands` });
        // The prefetch fires 800 ms after page-open; give its subs time.
        await sleep(5000);
        const got = JSON.parse(await V.eval(SUBS, true));
        console.log(`[${label}] page subscriptions ${got.subs}, linked pages fetched ahead ${got.targets.length}: ${got.targets.join(' ')}`);
        // A click on a link past the budget still opens its page.
        await V.eval(`__lit.openPage('t15')`, true);
        await V.waitFor(`${ON('t15')} && __lit.cards.some((c) => c.text.includes('page t15'))`, {
            timeout: 60000,
            label: `${label}: t15 opens`,
        });
        ok(`${label}: a click on t15 opens it`, true);
        return got.targets;
    } catch (e) {
        console.log(`[${label}] ` + (await V.eval(`JSON.stringify({ doc: __lit.doc?.id, hub: (__lit.pages || []).find((p) => p.name === 'hub')?.id, target: __lit.pageTarget, cards: __lit.cards?.length, status: __lit.status, arrive: __lit.network().arrive, pages: (__lit.pages || []).map((p) => p.name).slice(0, 30) })`).catch(String)));
        for (const l of (V.consoleErrors ?? []).slice(-8)) console.log(`[${label}] ! ${l}`);
        throw e;
    } finally {
        await V.close().catch(() => {});
    }
}

try {
    const [E] = await net.browsers(1);
    const out = spawnSync(keeperBin, ['keycard', '--dir', net.keeper.dir, '--app', 'http://x/'], { encoding: 'utf8' });
    const frag = out.stdout.trim().slice(out.stdout.indexOf('#'));
    const keeperPerson = JSON.parse(Buffer.from(frag.slice('#t=keycard.'.length), 'base64url').toString()).r;
    await E.boot(net.url + frag);
    // A keycard link asks first, in the ask stack, not a confirm() box.
    await E.waitFor(`!!document.querySelector('.ticketask')`, { timeout: 60000, label: 'the keycard link asks' });
    await E.clickQuery(`[...document.querySelectorAll('.ticketask button')].find((b) => b.textContent.trim() === 'Go on')`);
    await E.waitFor(`__lit.network().connected && __lit.network().person === ${JSON.stringify(keeperPerson)}`, {
        timeout: 120000,
        label: 'E is the keeper person',
    });
    const publish = async (name, cards) => {
        await E.openPage(name);
        await E.eval(`${cards}; __lit.syncCards()`, true);
        const local = await E.eval('__lit.doc.id');
        await E.waitFor(`!!__lit.network().rosterOf(${JSON.stringify(local)})`, { timeout: 60000, label: `${name} syncs` });
        await E.eval(`__lit.network().setListed(true)`, true);
        await E.eval(`__lit.network().access('read')`, true);
    };
    for (let i = 0; i < N; i++) await publish(`t${i}`, `__lit.doc.addCard(40, 40, 400, 'prose', 'This is page t${i}.')`);
    const links = (a, b) => Array.from({ length: b - a }, (_, k) => `[[t${a + k}]]`).join(' ');
    await publish(
        'hub',
        `__lit.doc.addCard(40, 900, 500, 'prose', 'More: ${links(10, N)}');
         __lit.doc.addCard(40, 500, 500, 'prose', 'Also: ${links(3, 10)}');
         __lit.doc.addCard(40, 100, 500, 'prose', 'Start: ${links(0, 3)}')`,
    );
    await E.waitFor(`(async () => (await __lit.network().names()).filter((n) => /^(t\\d+|hub)$/.test(n.name)).length === ${N + 1})()`, {
        timeout: 60000,
        label: 'every page is listed',
    });
    // E stays up: its writes keep flowing to the host while visitors land.

    const desk = await visitor('desktop', async () => {});
    ok('desktop fetches the first three links in reading order', desk.join(' ') === 't0 t1 t2', desk.join(' '));

    const cell = await visitor('cellular', (V) =>
        V.send('Page.addScriptToEvaluateOnNewDocument', {
            source: `Object.defineProperty(Navigator.prototype, 'connection', { configurable: true, get: () => ({ type: 'cellular', effectiveType: '4g', saveData: false }) });`,
        }),
    );
    ok('cell data fetches no linked page ahead', cell.length === 0, cell.join(' '));

    const phone = await visitor('phone, no connection API', async (V) => {
        await V.send('Page.addScriptToEvaluateOnNewDocument', {
            source: `Object.defineProperty(Navigator.prototype, 'connection', { configurable: true, get: () => undefined });`,
        });
        await V.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 3, mobile: true });
    });
    ok('a phone without the API fetches no linked page ahead', phone.length === 0, phone.join(' '));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
} finally {
    await net.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
