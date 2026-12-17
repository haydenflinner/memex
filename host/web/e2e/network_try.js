// The network end to end (docs/network.md): real browsers, a real keeper,
// a dev iroh relay, no mocked channels.
//
//   A becomes a person, claims @alice, writes a page.
//   B (another device) pairs with A by ticket: it joins A's person, gets
//     A's pages through the index page, and edits flow both ways.
//   C claims @carol (which makes it a person, no join step); A shares the
//     page with @carol, it reaches C's inbox,
//     C opens it, reads it, writes to it.
//   D (no person at all) opens A's read link and reads the page.
//   A removes @carol. C's next write is refused.
//
// The steps name the shared page and @carol by their stable ids. They
// never use a window global or the share sheet's rows. A page that
// reloads mid-run (a vite full reload) loses both. A removal that names
// no one must fail here, not as a wait on C.
//
//     node e2e/network_try.js
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (npm run wasm, wasm:lite:dev, wasm:net,
// wasm:seal).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { acceptSent } from './sent.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[net] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
// Keep the dev lesson mint off the shelves whose edits we are measuring.
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home&nomint`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const browsers = [];
let garden = null;
const launch = async (label) => {
    const b = await Driver.launch();
    browsers.push(b);
    b.label = label;
    return b;
};
const net = (expr) => `__lit.network()${expr}`;
const connected = (b) => b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked to the host` });
const cardOn = (b, text, timeout = 40000) =>
    b.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify(text)}))`, { timeout, label: `${b.label}: card "${text}"` });
const addCard = (b, text, y = 40) => b.eval(`__lit.doc.addCard(40, ${y}, 400, 'code', ${JSON.stringify(text)}); __lit.syncCards()`, true);

try {
    const A = await launch('A');
    const B = await launch('B');
    const C = await launch('C');
    for (const b of [A, B, C]) await b.boot(url);
    for (const b of [A, B, C]) await connected(b);
    ok('three devices linked to the keeper', true);

    // ── A becomes a person ─────────────────────────────────────────────
    const keycard = await A.eval(net(`.create('alice')`), true);
    ok('A is a person (keycard held until saved)', typeof keycard === 'string' && keycard.length === 64, String(keycard));
    const alice = await A.eval(net('.person'));
    ok('A claims @alice', (await A.eval(net(`.claim('alice')`), true)) === null);

    await A.openPage('garden');
    await addCard(A, 'fn alice_wrote() { 1 }');
    const gardenA = await A.eval('__lit.doc.id');
    const ownerRoster = net(`.rosterOf(${JSON.stringify(gardenA)})`);
    const filedRoster = `${net('.rosters()')}[${JSON.stringify(gardenA)}]`;
    await A.waitFor(`!!${ownerRoster} && ${filedRoster} === ${ownerRoster}`, { timeout: 60000, label: 'garden gets a roster' });
    garden = await A.eval(ownerRoster);
    ok('the page syncs through its own roster', /^[0-9a-f]{64}$/.test(garden), garden);

    // ── B pairs with A ─────────────────────────────────────────────────
    const pair = await A.eval(net('.pairTicket()'), true);
    ok('A mints a pairing ticket', typeof pair === 'string' && pair.includes('#t=link.'), String(pair));
    await B.eval(net(`.openTicket(${JSON.stringify(pair)})`), true);
    await B.waitFor(`${net('.person')} === ${JSON.stringify(alice)}`, { timeout: 60000, label: 'B joins A' });
    ok('B is now a device of A', true);
    await B.waitFor(`__lit.pages.some((p) => p.name === 'garden')`, { timeout: 90000, label: "garden reaches B's shelf" });
    await B.openPage('garden');
    await cardOn(B, 'fn alice_wrote() { 1 }', 90000);
    ok("A's page arrives on B with its content", true);
    await addCard(B, 'fn b_wrote() { 2 }', 160);
    await cardOn(A, 'fn b_wrote() { 2 }');
    ok('an edit on B reaches A', true);

    // ── A page deleted on A leaves B's shelf too ───────────────────────
    await A.openPage('scratch');
    await addCard(A, 'fn scratch() { 0 }');
    await B.waitFor(`__lit.pages.some((p) => p.name === 'scratch')`, { timeout: 90000, label: "scratch reaches B's shelf" });
    await A.eval('__lit.deletePage()', true);
    await B.waitFor(`!__lit.pages.some((p) => p.name === 'scratch')`, { timeout: 60000, label: "scratch leaves B's shelf" });
    ok("a page deleted on A leaves B's shelf", true);
    await A.openPage('garden');

    // ── C becomes @carol; A shares with her ────────────────────────────
    // No join step: claiming a handle makes C a person on the way.
    ok('C claims @carol', (await C.eval(net(`.claim('carol')`), true)) === null);
    const carol = await C.eval(net('.person'));
    ok('…and became a person doing it', /^[0-9a-f]{64}$/.test(carol), String(carol));
    await A.eval(net(`.share('@carol', 'write')`), true);
    await A.waitFor(`${net('.members()')}.some((m) => m.label === '@carol')`, { timeout: 30000, label: 'carol listed' });
    ok('A shares the page with @carol', true);
    await acceptSent(C, { name: 'garden' });
    await C.waitFor(`__lit.pages.some((p) => p.name === 'garden')`, { timeout: 60000, label: "the share reaches C's inbox" });
    await C.openPage('garden');
    await cardOn(C, 'fn b_wrote() { 2 }', 90000);
    // Pairing can reconcile a different binding for the same local page.
    // Forge and remove on the roster C received, after both owners agree.
    garden = await C.eval(net('.rosterOf(__lit.doc.id)'));
    ok('C reads the shared page', /^[0-9a-f]{64}$/.test(garden) &&
        await A.eval(ownerRoster) === garden && await B.eval(ownerRoster) === garden);
    await addCard(C, 'fn carol_wrote() { 3 }', 280);
    await cardOn(A, 'fn carol_wrote() { 3 }');
    ok("C's edit reaches A", true);

    // ── C forges ops under A's peer: readers refuse them ───────────────
    const peerA = await A.eval('__lit.doc.page.peerId()');
    const forgedEnd = await C.eval(`(() => {
        const P = __lit.doc.page.constructor;
        const fake = P.load(__lit.doc.page.save());
        fake.setPeerId(${JSON.stringify(peerA)});
        const before = fake.vvBytes();
        fake.addCard(40, 520, 400, 'code', 'fn forged() { 0 }');
        return __lit.network().debugWrite(${JSON.stringify(garden)}, fake.exportSince(before));
    })()`, true);
    await addCard(C, 'fn carol_after_forge() { 5 }', 640);
    await cardOn(A, 'fn carol_after_forge() { 5 }');
    await cardOn(B, 'fn carol_after_forge() { 5 }');
    ok('the keeper admits the forgery (C may write)', typeof forgedEnd === 'number' && forgedEnd > 0, String(forgedEnd));
    ok('A refuses it on import', (A.consoleAll ?? []).some((l) => l.includes("can't claim")));
    ok("ops forged under A's peer never land on A or B",
        !(await A.eval(`__lit.cards.some((c) => c.text && c.text.includes('forged()'))`)) &&
            !(await B.eval(`__lit.cards.some((c) => c.text && c.text.includes('forged()'))`)));

    // ── D opens a read link, with no person at all ─────────────────────
    const link = await A.eval(net(`.link('read')`), true);
    ok('A mints a read link', typeof link === 'string' && link.includes('#t=link.'), String(link));
    const D = await launch('D');
    await D.boot(link.replace(/^[^#]*/, url));
    await connected(D);
    await cardOn(D, 'fn carol_wrote() { 3 }', 90000);
    ok('D reads the page through the link', true);

    // ── A removes @carol ───────────────────────────────────────────────
    const carolP = `p:${carol}`;
    const listsCarol = `(${net(`.view(${JSON.stringify(garden)})`)}?.members ?? []).some((m) => m.principal === ${JSON.stringify(carolP)})`;
    ok("A's roster lists @carol before the removal", await A.eval(listsCarol));
    // unshare raises when the removal does not land.
    // r[verify send.takeback.reports]
    await A.eval(net(`.unshare(${JSON.stringify(carolP)})`), true);
    ok("A's roster drops @carol", !(await A.eval(listsCarol)));
    await C.waitFor(`${net(`.role(${JSON.stringify(garden)})`)} === ''`, { timeout: 30000, label: 'C sees the removal' });
    ok('C loses the page after removal', true);
    await addCard(C, 'fn carol_late() { 4 }', 400);
    await new Promise((r) => setTimeout(r, 4000));
    ok("C's write after removal never reaches A",
        !(await A.eval(`__lit.cards.some((c) => c.text && c.text.includes('carol_late'))`)));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            console.log(`[${b.label}] status: ${await b.eval('__lit.status')} · main-frame loads: ${b.mainNavs ?? 0}`);
            const g = JSON.stringify(garden ?? '');
            console.log(`[${b.label}] ` + (await b.eval(`JSON.stringify({ doc: __lit.doc?.id, name: __lit.doc?.name(), person: __lit.network().person, pages: __lit.pages.filter((p) => p.id.startsWith('library-') || p.name === 'garden').map((p) => p.id + ':' + p.name), role: ${g} && __lit.network().role(${g}), keys: ${g} && !!__lit.network().view(${g}), seq: ${g} && __lit.network().view(${g})?.seq, members: ${g} && __lit.network().view(${g})?.members?.map((m) => m.principal.slice(0, 10) + ':' + m.role), hub: __lit.network().debug() })`)));
            console.log(`[${b.label}] held: ` + (await b.eval(`(async () => { const { Doc } = await __lit.mod('page'); const id = __lit.doc?.id; const held = Doc.isOpenLive(id); const d = await Doc.openLive(id); return JSON.stringify({ held, same: d === __lit.doc, cards: d.page.cardsJson().length, name: d.name(), local: __lit.network().rosterOf ? __lit.network().rosterOf(id) : null }); })()`, true)));
            for (const l of (b.consoleAll ?? []).slice(-30)) console.log(`[${b.label}]   ${l}`);
            for (const l of (b.consoleErrors ?? []).slice(-6)) console.log(`[${b.label}] ! ${l}`);
        } catch (e) {
            console.log(`[${b.label}] dump failed: ${e}`);
        }
    }
    console.log('[keeper] ' + keeper.log().slice(-3000));
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
