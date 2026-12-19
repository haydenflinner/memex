// Page snapshots: a public page's writer rasterizes its composite as a
// webp blob and re-points its published name record at it (`thumb`);
// a visitor gets the ref in the catalog answer — before any page bytes
// sync — paints it where the canvas warms, and the live page fades over
// it. The same blob feeds the page switcher's row pictures.
//
// Needs the WebGPU-capable driver (the default): the capture reads the
// engine's save composite. `LITERATE_E2E_SHELL=1` boots gpuReduced and
// the publish side no-ops by design.
//
//     node e2e/snap_try.js
import { spawnSync } from 'node:child_process';
import { keeperBin } from './relay.js';
import { startNet } from './livenet.js';

const net = await startNet();
const [E, F] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
// `&yard` is the visit word — a bare `?library` boot mounts your own
// desk and never lists the host's catalog. The armed `#/snap-door`
// link is what the snapshot cover exists for: a deep-link landing
// holds `arrive` pending while the page resolves and syncs, so the
// prefetched blob paints in the gap. A bare `?yard` lands on the
// catalog's lobby in under a second — before any blob can arrive —
// and the cover never opens by design.
const visit = net.url.replace('&home', '&yard') + '#/snap-door';

try {
    const out = spawnSync(keeperBin, ['keycard', '--dir', net.keeper.dir, '--app', 'http://x/'], { encoding: 'utf8' });
    const frag = out.stdout.trim().slice(out.stdout.indexOf('#'));
    const keeperPerson = JSON.parse(Buffer.from(frag.slice('#t=keycard.'.length), 'base64url').toString()).r;

    // The operator publishes a public page: `setListed` files the name
    // into the catalog, `access('read')` answers readers.
    await E.boot(net.url + frag);
    // A keycard link asks first, in the ask stack, not a confirm() box.
    await E.waitFor(`!!document.querySelector('.ticketask')`, { timeout: 60000, label: 'the keycard link asks' });
    await E.clickQuery(`[...document.querySelectorAll('.ticketask button')].find((b) => b.textContent.trim() === 'Go on')`);
    await E.waitFor(`__lit.network().connected && __lit.network().person === ${JSON.stringify(keeperPerson)}`, {
        timeout: 120000,
        label: 'E is the keeper person',
    });
    await E.openPage('snap-door');
    // A thick page: the visitor's mount must outlast the thumb's blob
    // fetch or the snapshot paint window never opens (a one-card page
    // lands before the blob and the cover race is unwinnable).
    await E.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn snapshot_me() { "visible" }');
        for (let i = 0; i < 200; i++) __lit.doc.addCard(40, 120 + i * 30, 300, 'code', 'fn filler_' + i + '() { ' + i + ' }');
        __lit.syncCards()`, true);
    const local = await E.eval('__lit.doc.id');
    await E.waitFor(`!!__lit.network().rosterOf(${JSON.stringify(local)})`, { timeout: 60000, label: 'snap-door syncs' });
    await E.eval(`__lit.network().setListed(true)`, true);
    await E.eval(`__lit.network().access('read')`, true);
    await E.waitFor(`!!__lit.engine`, { timeout: 60000, label: 'engine' });

    // The capture: composite → webp → content blob → name record's thumb.
    // `access('read')` already queued one; publish() waits its own.
    await E.eval(`__lit.snap().publish()`, true);
    const rec = await E.waitFor(
        `(async () => { const r = (await __lit.network().names()).find((n) => n.name === 'snap-door'); return r?.thumb?.b ? JSON.stringify(r.thumb) : ''; })()`,
        { timeout: 60000, label: 'the name record carries a thumb' },
    );
    const thumb = JSON.parse(rec);
    ok('the published record carries a snapshot ref', /^[0-9a-f]{64}$/.test(thumb.b) && thumb.w > 0 && thumb.h > 0, JSON.stringify(thumb));
    ok("the writer's own shelf learns the ref", !!(await E.eval(`__lit.snap().thumbOf(${JSON.stringify(local)})`, true)));

    // The visitor: a MutationObserver installed before navigation catches
    // the transient snapshot img — it lives only until the live mount
    // lands, and may be gone before __lit exists.
    await F.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `window.__snapSeen = false;
         new MutationObserver((_, mo) => {
             if (document.querySelector && document.querySelector('.pagesnap,.bootsnap')) { window.__snapSeen = true; mo.disconnect(); }
         }).observe(document, { subtree: true, childList: true });`,
    });
    await F.boot(visit);
    const libLocal = await F.waitFor(
        `(async () => { const p = (__lit.pages || []).find((x) => x.name === 'snap-door'); return p ? __lit.snap().thumbOf(p.id) && p.id : ''; })()`,
        { timeout: 120000, label: 'the catalog carries the thumb' },
    );
    ok('the catalog answers the visitor with the thumb ref', !!libLocal);

    // Its blob was prefetched with the catalog; the picture paints where
    // the canvas lands before page bytes finish syncing.
    await F.waitFor(`!!__lit.snap().paint`, { timeout: 60000, label: 'the snapshot blob landed' });
    ok('the visitor paints a snapshot before the page mounts', await F.eval(`window.__snapSeen === true`, true), 'no .pagesnap/.bootsnap ever mounted');

    // …and the live page fades over it: the cover drops with the mount.
    await F.waitFor(`__lit.doc && __lit.doc.id === ${JSON.stringify(libLocal)} && !__lit.snap().cover`, {
        timeout: 60000,
        label: 'the live page replaces the snapshot',
    });
    ok('the live page replaces the snapshot', true);
    await F.waitFor(`__lit.cards.some((c) => c.text && c.text.includes('visible'))`, { timeout: 60000, label: 'content lands' });
    ok('the page under the snapshot is the real one', true);

    // The switcher reads the same blob: the row's picture is the
    // snapshot, no second render.
    await F.eval(`__lit.openMenu()`, true);
    const rowThumb = await F.waitFor(
        `[...document.querySelectorAll('.pgthumb')].some((i) => i.src.startsWith('blob:'))`,
        { timeout: 30000, label: 'a switcher row shows the snapshot' },
    ).catch(() => false);
    ok('the page switcher reuses the snapshot', !!rowThumb);

    // A repeat visit paints from the local cache: the ref persists on
    // the visit shelf.
    ok('the visit shelf keeps the ref', !!(await F.eval(`__lit.shelf.thumbs && __lit.shelf.thumbs[${JSON.stringify(libLocal)}]`, true)));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const [n, d] of [['E', E], ['F', F]]) {
        console.log(
            `[${n}] ` + (await d.eval(`JSON.stringify({ status: __lit.status, doc: __lit.doc?.id, paint: __lit.snap?.().paint, cover: __lit.snap?.().cover })`).catch(String)),
        );
        for (const l of (d.consoleAll ?? []).filter((l) => l.includes('[snap]') || l.includes('name')).slice(-10)) console.log(`[${n}]   ${l}`);
        for (const l of (d.consoleErrors ?? []).slice(-5)) console.log(`[${n}] ! ${l}`);
        console.log(`[${n}] names ` + JSON.stringify(await d.eval(`__lit.network ? __lit.network().names() : []`, true).catch(String)));
    }
} finally {
    await net.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
