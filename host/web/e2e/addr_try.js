// A page's address, end to end (src/addr.ts): tilde handle paths
// (`/~nina/games/pong`, `/~nina`), the fragment keeps the camera, an
// old `#/name` link still opens, and a shelf-only page keeps its name
// out of the path.
//
//     node e2e/addr_try.js
//
// r[verify nav.addr.read]
// r[verify nav.addr.write]
// r[verify nav.addr.shelf-only]
// r[verify nav.addr.offline]
// r[verify nav.addr.site-owner]
// r[verify site.name.migrate]
// r[verify site.name.seam]
// r[verify site.name.spellings]
// r[verify nav.addr.back]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base, close: closeVite } = await serve();
let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const docName = () => ev(`window.__lit?.doc?.name?.() ?? null`);
const addr = () => ev(`location.pathname + location.hash`);
const settles = (expr, timeout = 15000) => d.holds(expr, { timeout });

try {
    // ── an old link opens, and the bar then shows the path ───────────
    await d.boot(`${base}#/games/pong`, { bundle: true });
    await d.waitForPage('games/pong');
    check('an old #/games/pong link opens the page', (await docName()) === 'nina/games/pong', await docName());
    check("…and the address becomes the tilde path under the site owner's handle", await settles(`location.pathname === '/~nina/games/pong'`), await addr());
    check('…with the camera in the fragment, not a request', await settles(`/^#@-?[\\d.]+,-?[\\d.]+,[\\d.]+/.test(location.hash)`), await addr());

    // ── a tilde path address opens cold ──────────────────────────────
    await d.boot(`${base}~nina/games/pong`, { bundle: true });
    await d.waitForPage('games/pong');
    check('a cold load of /~nina/games/pong opens the built-in page', (await docName()) === 'nina/games/pong', await docName());
    check('the address stays the tilde path', await settles(`location.pathname === '/~nina/games/pong'`), await addr());
    check('the manifest is asked from the root, not from under the page', (await ev(`document.querySelector('link[rel=manifest]').href`)) === `${base}manifest.webmanifest`);
    const scope = await ev(`navigator.serviceWorker.ready.then((r) => r.scope)`);
    check('the service worker covers the whole app, not /~nina/', scope === base, scope);

    // ── bare /~nina lands on welcome ─────────────────────────────────
    await d.boot(`${base}~nina`, { bundle: true });
    await d.waitForPage('welcome');
    check('a cold load of bare /~nina opens nina/welcome', (await docName()) === 'nina/welcome', await docName());
    check('…and canonicalizes to /~nina/welcome', await settles(`location.pathname === '/~nina/welcome'`), await addr());

    // ── the camera rides the fragment into a cold load ───────────────
    await d.boot(`${base}~nina/games/pong#@120.0,80.0,0.500`, { bundle: true });
    await d.waitForPage('games/pong');
    check('a camera in the fragment is applied', await settles(`Math.abs(__lit.zoom - 0.5) < 0.01`), String(await ev(`__lit.zoom`)));
    check('the tilde path stays /~nina/games/pong', await settles(`location.pathname === '/~nina/games/pong'`), await addr());

    // What the address bar was told, in order: printed when a check
    // on back and forward fails.
    await ev(`window.__addr = []; addEventListener('popstate', () => __addr.push('pop ' + location.pathname + location.hash)); addEventListener('hashchange', () => __addr.push('hash ' + location.pathname + location.hash)); for (const k of ['pushState', 'replaceState']) { const f = history[k].bind(history); history[k] = (s, t, u) => { __addr.push(k.slice(0, 4) + ' ' + u); return f(s, t, u); }; } 0`);
    const trace = async () => `${await docName()} at ${await addr()} · ${(await ev('JSON.stringify(__addr.slice(-12))'))}`;

    // ── a shelf-only page keeps its name out of the path ─────────────
    const entries = await ev(`history.length`);
    await ev(`__lit.openPage('diary of mine')`);
    await d.waitForPage('diary of mine');
    await settles(`location.hash.startsWith('#/diary')`);
    // r[verify nav.addr.back]
    check('opening another page adds one history entry, whichever write comes first', (await ev(`history.length`)) === entries + 1, await trace());
    check("a shelf-only page's name stays in the fragment", await settles(`location.pathname === '/' && location.hash.startsWith('#/diary%20of%20mine')`), await addr());

    // ── back and forward cross the two forms ─────────────────────────
    await ev(`history.back()`);
    check('back returns to the page at the tilde path', await settles(`__lit.doc?.name?.() === 'nina/games/pong' && location.pathname === '/~nina/games/pong'`), await trace());
    await ev(`history.forward()`);
    check('forward returns to the shelf-only page', await settles(`__lit.doc?.name?.() === 'diary of mine' && location.pathname === '/'`), await trace());

    // ── a request set in the fragment while on a path ────────────────
    await ev(`history.back()`);
    await settles(`location.pathname === '/~nina/games/pong'`);
    await ev(`location.hash = '#/welcome'`);
    await d.waitForPage('welcome');
    check('a #/welcome request made on a page path opens welcome', (await docName()) === 'nina/welcome', await docName());
    check('…and the address becomes /~nina/welcome', await settles(`location.pathname === '/~nina/welcome' && !location.hash.startsWith('#/')`), await addr());

    // ── a name with the owner in front is the built-in page ──────────
    const pages = await ev(`__lit.pages.length`);
    await ev(`__lit.openPage('nina/games/pong')`);
    await d.waitForPage('games/pong');
    check('a link to nina/games/pong opens the built-in page', (await docName()) === 'nina/games/pong', await docName());
    check('…and mints no second page', (await ev(`__lit.pages.length`)) === pages, String(await ev(`__lit.pages.length`)));
    // The older spelling, with no owner, is the same page.
    await ev(`__lit.openPage('welcome')`);
    await d.waitForPage('welcome');
    await ev(`__lit.openPage('games/pong')`);
    await d.waitForPage('games/pong');
    check('a link to games/pong, with no owner, opens the same page', (await docName()) === 'nina/games/pong' && (await ev(`__lit.pages.length`)) === pages, await docName());
    // r[verify site.name.id]
    check("the built-in page kept the id its unowned name gives", /^bnd[0-9a-f]{32}$/.test(await ev(`__lit.doc.id`)) && (await ev(`__lit.pages.filter((p) => p.name.toLowerCase() === 'nina/games/pong').length`)) === 1, await ev(`__lit.doc.id`));
    check('every built-in page is filed under the site owner', (await ev(`__lit.pages.filter((p) => /^bnd[0-9a-f]+$/.test(p.id) && !p.name.toLowerCase().startsWith('nina/')).map((p) => p.name).slice(0, 5)`)).length === 0, JSON.stringify(await ev(`__lit.pages.filter((p) => /^bnd[0-9a-f]+$/.test(p.id) && !p.name.toLowerCase().startsWith('nina/')).map((p) => p.name).slice(0, 5)`)));

    // ── the site's own folders are not pages ─────────────────────────
    // (The dev server serves no folder index, so this asks for the file.
    // The web server's rule for folders is host/deploy/Caddyfile `@page`.)
    const privacy = await fetch(`${base}privacy/index.html`).then((r) => r.text());
    check('/privacy/index.html is still the privacy page', /Privacy/.test(privacy) && !privacy.includes('nina-boot'));

    // ── with no network, a page path starts from the kept shell ──────
    await d.boot(`${base}~nina/games/pong`, { bundle: true });
    await d.waitForPage('games/pong');
    await ev(`navigator.serviceWorker.ready.then(() => new Promise((r) => setTimeout(r, 3000)))`);
    const kept = await ev(`caches.open('nina-shell-v1').then((c) => c.keys()).then((ks) => ks.map((k) => new URL(k.url).pathname).filter((p) => !p.includes('.') && !p.startsWith('/@') && !p.startsWith('/src') && !p.startsWith('/node_modules')))`);
    check('the shell is kept once, at the root, not once per page', Array.isArray(kept) && kept.includes('/') && !kept.some((p) => p.includes('pong')), JSON.stringify(kept));
} catch (e) {
    check('suite ran to the end', false, e?.stack ?? String(e));
    console.log(`  at ${await addr().catch(() => '?')} · status: ${await ev('window.__lit?.status ?? ""').catch(() => '?')}`);
    for (const l of (d.consoleErrors ?? []).slice(-6)) console.log(`  ! ${l}`);
} finally {
    await d.close().catch(() => {});
    await closeVite();
}
console.log(fails ? `\n${fails} failed` : '\nall passed');
process.exit(fails ? 1 : 0);
