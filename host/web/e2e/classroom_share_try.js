// The classroom share path end to end (classroom dogfood 2026-12-10, P0
// and P1): a TA hands out homework, a student makes a copy, a pasted
// link opens without a reload. Real browsers, a real keeper and relay.
//
//   T (TA, @alexta) writes hw1-template. The Share sheet does not offer a
//     dead `#/hw1-template` address for a page only on T's device, and
//     its Assign button makes a capability link with `?assign` and a QR.
//   S (student, @sam) opens that link. A copy bar offers "Make my copy"
//     (no confirm() box), and the lock pill says "Make a copy that is
//     yours". One press makes `sam-hw1`, which follows the template.
//   T makes a read link to another page; S pastes it into the address of
//     the open app (a fragment change only) and the page opens.
//
// r[verify app.share.no-dead-link] r[verify app.share.assign] r[verify app.share.assign-ticket]
// r[verify app.share.copy-bar] r[verify app.share.copy-first] r[verify app.share.make-my-copy]
// r[verify app.fork.name] r[verify app.share.ticket-hashchange] r[verify app.qr.interop]
// r[verify app.live.card-added-note] r[verify data.grid.link-cells]
//
//     node e2e/classroom_share_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const js = JSON.stringify;
const browsers = [];
const launch = async (label) => {
    const b = await Driver.launch();
    browsers.push(b);
    b.label = label;
    return b;
};
const net = (expr) => `__lit.network()${expr}`;
const connected = (b) => b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked to the host` });
const cardOn = (b, text, timeout = 60000) =>
    b.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${js(text)}))`, { timeout, label: `${b.label}: card "${text}"` });
const text = (b, sel) => b.eval(`document.querySelector(${js(sel)})?.textContent.trim() ?? null`);
const value = (b, sel) => b.eval(`document.querySelector(${js(sel)})?.value ?? null`);

try {
    const T = await launch('T');
    const S = await launch('S');
    // A desktop window: the lock pill is hidden in a narrow bar.
    for (const b of [T, S]) await b.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    for (const b of [T, S]) await b.boot(url);
    for (const b of [T, S]) await connected(b);
    await T.eval(net(`.create('alexta')`), true);
    ok('T claims @alexta', (await T.eval(net(`.claim('alexta')`), true)) === null);
    await S.eval(net(`.create('sam')`), true);
    ok('S claims @sam', (await S.eval(net(`.claim('sam')`), true)) === null);

    // ── T writes the template ──────────────────────────────────────────
    await T.openPage('hw1-template');
    await T.eval(`__lit.doc.addCard(40, 120, 520, 'code', 'let answer = "" // TODO'); __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards()`, true);

    // ── the Share sheet: no dead local link ────────────────────────────
    await T.clickQuery(`document.querySelector('[data-testid=share-qr-btn]')`);
    await T.waitFor(`!!document.querySelector('[data-testid=share-modal]')`, { timeout: 10000, label: 'share sheet opens' });
    const box = await value(T, '.sm-link');
    ok('a page only on this device puts no #/name address in the link box', !/#\//.test(box ?? ''), js(box));
    ok('the sheet says the page is only on this device', (await text(T, '[data-testid=share-modal] .sm-sub')) === 'Only this device holds this page.',
        await text(T, '[data-testid=share-modal] .sm-sub'));
    ok('the copy button offers to make a link', (await text(T, '[data-testid=share-copy]')) === 'Make a link', await text(T, '[data-testid=share-copy]'));

    // ── Assign: a capability homework link with a QR ───────────────────
    // Assign is under More options.
    await T.clickQuery(`document.querySelector('[data-testid=share-modal] details > summary')`);
    await T.waitFor(`!!document.querySelector('[data-testid=share-assign]')?.offsetParent`, { timeout: 5000, label: 'More options opens' });
    await T.clickQuery(`document.querySelector('[data-testid=share-assign]')`);
    await T.waitFor(`/[?&]assign/.test(document.querySelector('.sm-link')?.value ?? '')`, { timeout: 30000, label: 'homework link made' }).catch(() => {});
    const assignLink = await value(T, '.sm-link');
    ok('Assign makes a capability link', /#t=link\./.test(assignLink ?? ''), js(assignLink));
    ok('the homework link carries ?assign', /[?&]assign(?=[&#=]|$)/.test(assignLink ?? ''), js(assignLink));
    await T.waitFor(`(document.querySelector('.sm-qr')?.src ?? '').startsWith('data:image/png')`, { timeout: 15000, label: 'QR drawn' }).catch(() => {});
    ok('the QR code renders', (await T.eval(`(document.querySelector('.sm-qr')?.src ?? '').startsWith('data:image/png')`)) === true,
        (await text(T, '[data-testid=share-qr-error]')) ?? 'no image');
    ok('the old "only in your pages" status is not left behind', !/only in your pages/.test((await T.eval('__lit.status')) ?? ''));
    await T.key('Escape');

    // ── S opens the homework link ──────────────────────────────────────
    // Open the link as given; only the dev relay and keeper are added.
    const given = new URL(assignLink);
    await S.navigate(`${url}${given.search ? '&' + given.search.slice(1) : ''}${given.hash}`);
    await S.waitForApp();
    await connected(S);
    await cardOn(S, 'let answer', 90000);
    await S.waitFor(`!!document.querySelector('[data-testid=copy-bar]')`, { timeout: 30000, label: 'copy bar shows' }).catch(() => {});
    ok('the student sees a "Make my copy" bar', /Make my copy/.test((await text(S, '[data-testid=copy-bar]')) ?? ''), await text(S, '[data-testid=copy-bar]'));
    ok('the lock pill offers a copy on the TA page', (await text(S, '[data-testid=privacy-status-pill]')) === 'Make a copy that is yours',
        await text(S, '[data-testid=privacy-status-pill]'));
    const tplId = await S.eval('__lit.doc.id');

    await S.clickQuery(`document.querySelector('[data-testid=copy-bar-make]')`);
    await S.waitFor(`__lit.doc.id !== ${js(tplId)}`, { timeout: 20000, label: 'the copy opens' });
    const copyName = await S.eval('__lit.doc.name()');
    ok('the copy is named <handle>-<page>, not upstream-…', copyName === 'sam-hw1', copyName);
    ok('the copy follows the template through reviewed pulls', !!(await S.eval(`__lit.doc.page.metaGet('parent')`)) && (await S.eval(`__lit.doc.page.metaGet('pull')`)) === 'review'
        && !!(await S.eval(`__lit.doc.page.metaGet('upstream_base')`)));
    ok('the copy is marked as homework', (await S.eval(`__lit.doc.page.metaGet('assigned')`)) === '1');
    ok('the copy bar goes away', !(await S.eval(`!!document.querySelector('[data-testid=copy-bar]')`)));
    ok("the student's own copy's lock pill is not a copy offer", (await text(S, '[data-testid=privacy-status-pill]')) !== 'Make a copy that is yours',
        await text(S, '[data-testid=privacy-status-pill]'));

    // ── a pasted link opens in the running app ─────────────────────────
    await T.openPage('hw1-notes');
    await T.eval(`__lit.doc.addCard(40, 120, 520, 'code', 'let pasted_link_note = 1'); __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards()`, true);
    const readLink = await T.eval(net(`.link('read')`), true);
    ok('T mints a read link', typeof readLink === 'string' && readLink.includes('#t=link.'), String(readLink));
    // The address bar changes only the fragment: no reload, no boot.
    await S.eval(`window.__noReload = 1; location.hash = ${js(readLink.slice(readLink.indexOf('#')))}`);
    const status = await S.eval('__lit.status');
    ok('S says the page is on its way at once', /Opening shared page|Connecting/.test(status ?? ''), js(status));
    await cardOn(S, 'pasted_link_note', 60000).catch(() => {});
    ok('the pasted link opens the page without a reload',
        (await S.eval(`__lit.cards.some((c) => (c.text ?? '').includes('pasted_link_note'))`)) && (await S.eval('window.__noReload')) === 1);
    ok('the ticket is scrubbed from the address', !(await S.eval(`location.hash.startsWith('#t=')`)));

    // ── a collaborator's new card is announced ─────────────────────────
    // r[verify app.live.card-added-note]
    await T.eval(`__lit.doc.addCard(40, 300, 520, 'code', '// hint: try n.to_str()'); __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards()`, true);
    await cardOn(S, 'hint: try n.to_str()', 60000).catch(() => {});
    ok("S's status names the collaborator's new card", /A collaborator added a card: “\/\/ hint: try n\.to_str\(\)”/.test((await S.eval('__lit.status')) ?? ''),
        await S.eval('__lit.status'));

    // ── a URL in a data table is a link ────────────────────────────────
    // r[verify data.grid.link-cells]
    await T.eval(`__lit.doc.addCard(40, 460, 520, 'data', ${js(`student, page\njordan, ${readLink}`)}); __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards()`, true);
    await T.waitFor(`!!document.querySelector('a.dglink')`, { timeout: 15000, label: 'link cell' }).catch(() => {});
    ok('a URL cell renders as a link to that URL', (await T.eval(`document.querySelector('a.dglink')?.getAttribute('href') ?? null`)) === readLink,
        await T.eval(`document.querySelector('a.dglink')?.outerHTML ?? null`));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            console.log(`[${b.label}] status: ${await b.eval('__lit.status')}`);
            console.log(`[${b.label}] doc: ${await b.eval('__lit.doc?.name()')}`);
            for (const l of (b.consoleErrors ?? []).slice(-6)) console.log(`[${b.label}] ! ${l}`);
        } catch (err) {
            console.log(`[${b.label}] dump failed: ${err}`);
        }
    }
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
