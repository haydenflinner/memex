// The offline shell (public/vmedia-sw.js, docs/devlog/offlineshell-2026-12-01.md).
//   1. A first visit online opens the baked field guide (`work/ohio-birds`).
//      The service worker keeps the shell: index.html, the scripts, the
//      lite wasm and the baked page.
//   2. The network goes down for the tab and for the worker (CDP on both
//      targets, `Driver.setOffline`), and a fetch from each one fails.
//   3. A cold reload boots from cache storage, the guide opens and its
//      search still filters. On a build no online reload comes before it,
//      so this is the first visit's copy (dev may need one, see step 1).
//   4. The network comes back, and a reload comes from the network again.
//   5. With the network, the network answers: a stale index.html and a
//      stale manifest planted in the shell cache are not what loads. The
//      changed index.html reads as a new version and clears the old
//      version's kept files.
//   6. A self-versioned wasm still comes from the cache first.
//   7. After that clear, the new version starts offline too.
//
//     node e2e/offline_shell_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const PAGE = 'work/ohio-birds';
const SHELL = 'nina-shell-v1';
const ASSETS = 'nina-assets-v1';
const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const step = (s) => console.log(`- ${s} (${((Date.now() - t0) / 1000).toFixed(0)} s)`);
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// Where each document response came from, by CDP's account.
const docs = [];
d.ws.addEventListener('message', (m) => {
    try {
        const msg = JSON.parse(m.data);
        if (msg.method === 'Network.responseReceived' && msg.params.type === 'Document' && !msg.sessionId)
            docs.push({ url: msg.params.response.url, sw: !!msg.params.response.fromServiceWorker, source: msg.params.response.serviceWorkerResponseSource ?? null });
    } catch {}
});

const cacheKeys = (name) =>
    ev(`caches.open(${JSON.stringify(name)}).then((c) => c.keys()).then((ks) => ks.map((r) => r.url.replace(location.origin, '')))`);
const birds = () => ev(`[...document.querySelectorAll('.figpin .vizpoke')].map((e) => e.getAttribute('aria-label')).filter((p) => p.startsWith('bird:'))`);

/// A real click in the search widget, then typing (as fieldguide_try.js).
async function search(text) {
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('search\\n')); __lit.centerOn(c.x + 360, c.y + 160); })()`);
    await sleep(400);
    const p = await ev(`(() => { const el = [...document.querySelectorAll('.wgtin')].find((x) => x.type === 'text'); if (!el) return null; const r = el.getBoundingClientRect(); return [r.left + Math.min(40, r.width / 2), r.top + r.height / 2]; })()`);
    if (!p) throw new Error('no search input');
    await d.click(p[0], p[1]);
    for (const k of text) await d.key(k);
}

/// Reload (or navigate) and wait for the new document's app: a marker on
/// the old window tells the two documents apart.
async function reload(how = 'reload') {
    await ev(`window.__offlineShellOld = 1`);
    if (how === 'reload') await d.send('Page.reload', {});
    else await d.navigate(BASE);
    await d.waitFor(`!window.__offlineShellOld && !!(window.__lit && __lit.cards !== undefined)`, { timeout: 120000, label: 'the new document boots' });
}

try {
    await d.send('Network.enable', {});

    // 1. first visit, online
    step('first visit');
    await d.boot(BASE);
    // vite dev mints the bundle pages at boot; a build (`vite preview`)
    // lists them from a library, so mint the guide from the build's own
    // baked asset, as the dev boot does.
    const dev = await ev(`fetch(new URL('__build-health', ${JSON.stringify(BASE)}).href).then((r) => r.ok && (r.headers.get('content-type') ?? '').includes('json'), () => false)`);
    if (dev) await d.waitForBundle({ names: [PAGE] });
    else await ev(`__lit.publishBundle({ dryRun: true, noTapes: true, only: [${JSON.stringify(PAGE)}] })`);
    console.log(`  info: serving ${dev ? 'vite dev' : 'a build'}`);
    await d.openPage(PAGE, { timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 17`, { timeout: 120000, label: 'guide figure pokes' });
    await d.waitFor(`!!navigator.serviceWorker.controller`, { timeout: 30000, label: 'the worker controls the tab' });
    check('the first visit loaded its document from the network', docs[0] && !docs[0].sw, JSON.stringify(docs[0]));
    // Dev only: lazy chunks the tab fetched before the worker took
    // control need one more online load (Driver.keepDevShell). A build
    // has none, and `shell-warm` keeps the first visit whole.
    if (await d.keepDevShell(BASE)) {
        console.log('  info: dev lazy chunks loaded before the worker took control; one more online load keeps them');
        await d.openPage(PAGE, { timeout: 120000 });
        await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 17`, { timeout: 120000, label: 'guide figure (second online load)' });
    } else console.log('  info: the first visit is kept whole');
    // The worker keeps the shell as the tab loads it, and the first
    // visit's earlier requests through `shell-warm`. Wait for the pieces
    // a boot needs: the page itself, the lite wasm, the baked page.
    const root = new URL(BASE).pathname;
    const want = `(async () => {
        const s = (await (await caches.open(${JSON.stringify(SHELL)})).keys()).map((r) => r.url.replace(location.origin, ''));
        const a = (await (await caches.open(${JSON.stringify(ASSETS)})).keys()).map((r) => r.url.replace(location.origin, ''));
        return s.includes(${JSON.stringify(root)}) && [...s, ...a].some((u) => /literate_wasm_bg-.*\\.wasm/.test(u)) && s.some((u) => /ohio-birds-.*\\.loro$/.test(u));
    })()`;
    if (!(await d.holds(want, { timeout: 60000 }))) {
        // Say what is kept: "false" names none of the three missing pieces.
        const kept = await ev(`(async () => { const s = (await (await caches.open(${JSON.stringify(SHELL)})).keys()).map((r) => r.url.replace(location.origin, '')); const a = (await (await caches.open(${JSON.stringify(ASSETS)})).keys()).map((r) => r.url.replace(location.origin, '')); return JSON.stringify({ at: location.pathname + location.hash, root: s.includes(${JSON.stringify(root)}), docs: s.filter((u) => !/\\.[a-z0-9]+(\\?|$)/i.test(u)).slice(0, 8), wasm: [...s, ...a].filter((u) => /literate_wasm_bg/.test(u)).slice(0, 3), loro: s.filter((u) => /\\.loro/.test(u)).slice(0, 5), shell: s.length, assets: a.length }); })()`);
        throw new Error(`the shell is not kept: ${kept}`);
    }
    // The worker warms one URL at a time; an empty `shell-warm` with a
    // port answers once every warm queued before it is done.
    await ev(`new Promise((res) => { const ch = new MessageChannel(); ch.port1.onmessage = () => res(true); navigator.serviceWorker.controller.postMessage({ t: 'shell-warm', urls: [] }, [ch.port2]); })`);
    const shellKeys = await cacheKeys(SHELL);
    const assetKeys = await cacheKeys(ASSETS);
    const before = await ev(`performance.getEntriesByType('resource').filter((e) => !e.workerStart && e.name.startsWith(location.origin)).length`);
    const mb = await ev(`navigator.storage.estimate().then((e) => Math.round(e.usage / 1e6))`);
    console.log(`  info: ${shellKeys.length} shell entries, ${assetKeys.length} versioned wasm entries, ${mb} MB stored; this load fetched ${before} files before the worker took control`);
    check('the shell cache keeps the page', shellKeys.includes(root), shellKeys.slice(0, 8).join(' '));
    check('the shell cache keeps the baked guide', shellKeys.some((u) => /ohio-birds-.*\.loro$/.test(u)));

    // 2. the network goes away, for the tab and for the worker
    step('offline');
    await ev('__lit.doc.flush?.()');
    await d.waitForIdle();
    const net = await d.setOffline(true);
    check('the network is down for the tab', net.tab === 'down', net.tab);
    check('the network is down for the worker', net.worker === 'down', net.worker);

    // 3. a cold reload with no network
    // r[verify app.offline.cold-start]
    step('cold offline reload');
    docs.length = 0;
    await reload();
    check('a cold reload with no network boots the app', await ev(`!!(window.__lit && __lit.cards)`));
    check('…from the kept copy in cache storage', docs[0]?.sw && docs[0]?.source === 'cache-storage', JSON.stringify(docs[0]));
    await d.openPage(PAGE, { timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 17`, { timeout: 120000, label: 'guide figure (offline)' });
    check('offline, the baked guide opens with all sixteen birds', (await birds()).length === 16, (await birds()).join(' '));
    await search('river');
    await d.waitFor(`[...document.querySelectorAll('.figpin .vizpoke')].filter((e) => e.getAttribute('aria-label').startsWith('bird:')).length === 4`, { label: 'offline river filter' });
    check('offline, the guide still searches', (await birds()).join(' ') === 'bird:heron bird:kingfisher bird:eagle bird:warbler', (await birds()).join(' '));
    const still = await d.netState();
    check('the network stayed down through the offline boot', still.tab === 'down' && still.worker === 'down', JSON.stringify(still));

    // 4. the network comes back
    step('back online');
    const up = await d.setOffline(false);
    check('the network is back for the tab and the worker', up.tab === 'up' && up.worker === 'up', JSON.stringify(up));
    docs.length = 0;
    await reload();
    check('back online, a reload comes from the network again', docs[0]?.sw && docs[0]?.source === 'network', JSON.stringify(docs[0]));

    // 5. online: the network answers, not a kept copy
    // r[verify app.offline.fresh]
    step('online freshness');
    await ev(`Promise.all([
        caches.open(${JSON.stringify(SHELL)}).then((c) => Promise.all([
            c.put(${JSON.stringify(root)}, new Response('<!doctype html><title>stale shell</title><p id="stale">stale</p>', { headers: { 'Content-Type': 'text/html' } })),
            c.put('manifest.webmanifest', new Response('stale', { headers: { 'Content-Type': 'application/manifest+json' } })),
            c.put('assets/old-chunk-ZZZZZZZZ.js', new Response('old', { headers: { 'Content-Type': 'text/javascript' } })),
        ])),
        caches.open(${JSON.stringify(ASSETS)}).then((c) => c.put('assets/old-ZZZZZZZZ.wasm.gz', new Response('old'))),
    ])`);
    const manifest = await ev(`fetch(new URL('manifest.webmanifest', ${JSON.stringify(BASE)}).href).then((r) => r.text())`);
    check('online, a kept file does not answer', manifest !== 'stale' && manifest.includes('{'), manifest.slice(0, 60));
    docs.length = 0;
    await reload('navigate');
    check('online, a reload boots the fresh shell, not the planted stale one', await ev(`!document.getElementById('stale') && !!window.__lit`));
    check('…and its document came from the network through the worker', docs[0]?.sw && docs[0]?.source === 'network', JSON.stringify(docs[0]));
    await d.waitFor(`caches.open(${JSON.stringify(SHELL)}).then((c) => c.match(${JSON.stringify(root)})).then((r) => r?.text()).then((t) => !!t && !t.includes('stale shell'))`, { timeout: 20000, label: 'the stale page is replaced' });
    check('the online load replaced the stale kept page', true);

    // A changed index.html is a new version: the old one's files go.
    // r[verify app.offline.one-version]
    const leftover = [...(await cacheKeys(SHELL)), ...(await cacheKeys(ASSETS))].filter((u) => u.includes('ZZZZZZZZ'));
    check('a new version clears the old version\'s kept files', leftover.length === 0, leftover.join(' '));

    // 6. versioned heavy assets: cache first, as before
    // r[verify app.offline.versioned-cache-first]
    step('versioned cache first');
    await d.waitFor(`caches.open(${JSON.stringify(ASSETS)}).then((c) => c.keys()).then((ks) => ks.some((r) => /literate_wasm_bg-.*\.wasm/.test(r.url)))`, { timeout: 30000, label: 'the boot wasm is kept again' });
    check('the boot wasm sits in the versioned cache', true);
    const fake = `assets/probe-ABCDEFGH12.wasm.gz?n=${Date.now()}`;
    await ev(`caches.open(${JSON.stringify(ASSETS)}).then((c) => c.put(${JSON.stringify(fake)}, new Response('from-cache')))`);
    const hit = await ev(`fetch(${JSON.stringify(fake)}).then((r) => r.text())`);
    check('a versioned wasm URL answers from the cache before the network', hit === 'from-cache', hit.slice(0, 60));

    // 7. after the clear, the new version's own boot kept enough to start offline
    step('offline after a new version');
    await d.openPage(PAGE, { timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 1`, { timeout: 120000, label: 'guide figure (new version)' });
    await ev(`new Promise((res) => { const ch = new MessageChannel(); ch.port1.onmessage = () => res(true); navigator.serviceWorker.controller.postMessage({ t: 'shell-warm', urls: [] }, [ch.port2]); })`);
    const down = await d.setOffline(true);
    check('the network is down again', down.tab === 'down' && down.worker === 'down', JSON.stringify(down));
    docs.length = 0;
    await reload();
    check('the new version starts offline from cache storage', docs[0]?.source === 'cache-storage', JSON.stringify(docs[0]));
    await d.openPage(PAGE, { timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 1`, { timeout: 120000, label: 'guide figure (new version, offline)' });
    check('…and the guide opens', true);
    await d.setOffline(false);
} catch (e) {
    console.log(`  FAIL ${e.message}`);
    // What the tab could not load names the piece the shell lacks.
    for (const line of d.consoleErrors.slice(-12)) console.log(`    console: ${line.slice(0, 240)}`);
    ok = false;
} finally {
    step('done');
    await d.close().catch(() => {});
    await closeVite();
}
console.log(ok ? 'PASS' : 'FAIL');
process.exit(ok ? 0 : 1);
