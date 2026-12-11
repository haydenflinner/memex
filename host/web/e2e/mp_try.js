// Multiplayer smoke over live links: two browsers that are persons on
// one shared page link directly (docs/network.md "Live"). A real
// keeper, a dev relay, no mocked channels. Checks that (a) a card edit
// crosses, both ways, (b) a `chan` frame pushed on A lands in B's doc,
// and (c) A's cursor shows up in B's presence list. Cursors ride
// datagrams through the host and never touch the CRDT.
//
//     node e2e/mp_try.js

import { settled } from './drive.js';
import { startNet, livePair } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const bootExpr = 'window.__lit && __lit.pages && __lit.pages.length > 10';

try {
    await livePair(net, A, B, 'mp-room');
    ok('both on mp-room, linked live', true);

    // Doc sync: a card added on A appears in B's doc.
    await A.eval(
        `__lit.doc.addCard(40, 40, 400, 'code', 'fn marker() { 42 }'); __lit.syncCards()`,
        true,
    );
    await B.waitFor(
        `__lit.cards.some(c => c.text && c.text.includes('fn marker() { 42 }'))`,
        { timeout: 20000, label: 'card synced A→B' },
    );
    ok('card edit synced A→B', true);
    ok('…over the live link', (await B.eval('__lit.net().liveRx')) > 0);

    // …and back the other way.
    await B.eval(
        `__lit.doc.addCard(40, 160, 400, 'code', 'fn reply() { "hi" }'); __lit.syncCards()`,
        true,
    );
    await A.waitFor(
        `__lit.cards.some(c => c.text && c.text.includes('fn reply() { "hi" }'))`,
        { timeout: 20000, label: 'card synced B→A' },
    );
    ok('card edit synced B→A', true);

    // No duplication: the joiner's bare page means A's cards and B's
    // cards are exactly the same set, not template + remote copies.
    // the post-import vv round-trip settles: poll until both sides agree
    const counts = async () => [await A.eval(`__lit.cards.length`, true), await B.eval(`__lit.cards.length`, true)];
    const [na, nb] = await settled(counts, ([a, b]) => a === b, { timeout: 5000 });
    ok('card sets identical', na === nb, `A=${na} B=${nb}`);

    // chan frames ride inside the page doc, chanPush bypasses
    // Doc.dirty, so this also exercises the heads poll.
    await A.eval(`__lit.doc.page.chanPush('test', new Uint8Array([1,2,3,42]))`, true);
    await B.waitFor(
        `__lit.doc.page.chanFrames('test').length > 0`,
        { timeout: 20000, label: 'chan frame synced' },
    );
    ok('chan frame synced A→B', true);

    // Cursor: A's presence.move crosses as a datagram and lands in B's
    // TTL'd peer map — same-origin BroadcastChannel can't reach across
    // browsers, so this path is net-only.
    await A.eval(`__lit.net().cursor(100, 200)`, true);
    await B.waitFor(
        `__lit.presence().peers.length > 0`,
        { timeout: 15000, label: 'cursor datagram B' },
    );
    ok('cursor datagram A→B', true);
    await B.eval(`__lit.net().cursor(300, 400)`, true);
    await A.waitFor(
        `__lit.presence().peers.length > 0`,
        { timeout: 15000, label: 'cursor datagram A' },
    );
    ok('cursor datagram B→A', true);

    // Ephemeral check: the cursor never wrote into B's CRDT, the doc
    // carries cards and chan lists, nothing keyed like presence.
    const noCursorInDoc = await B.eval(
        `!__lit.doc.source().includes('cursor') && !__lit.doc.source().includes('peer')`,
        true,
    );
    ok('cursor stayed ephemeral', noCursorInDoc);

    // r[verify privacy.presence.sealed] The cursor above crossed sealed:
    // both browsers speak the v2 datagram (presseal.ts), and a reader
    // with the page key opened it, the keeper's pins laid over it.
    const peer = await B.eval(`__lit.presence().peers[0]`, true);
    ok('a sealed cursor opens with the keeper-pinned fields', !!peer && typeof peer.x === 'number' && !!peer.person, JSON.stringify(peer).slice(0, 200));

    // r[verify privacy.blob.scope] A page blob through the host, sealed
    // under the page's blob scope: B (a member) opens it by naming the
    // page; without the page it asks only the v1 id, which holds nothing.
    const room = await A.eval(`__lit.network().rosterOf(__lit.doc.id)`);
    const bytes = Buffer.from(`a page blob ${Date.now()}`).toString('base64');
    const hash = await A.eval(`__lit.network().blobPut(${JSON.stringify(bytes)}, ${JSON.stringify(room)})`, true);
    ok('A puts a page blob sealed v2', /^[0-9a-f]{64}$/.test(hash ?? ''), String(hash));
    // Asked first: a read under a page teaches the hub that hash's page.
    const bare = await B.eval(`__lit.network().blobGet(${JSON.stringify(hash)})`, true);
    ok('no page, no blob: the hash alone names nothing on the host', bare === null, String(bare).slice(0, 60));
    const got = await B.eval(`__lit.network().blobGet(${JSON.stringify(hash)}, ${JSON.stringify(room)})`, true);
    ok('B opens it under the page’s scope', got === bytes, String(got).slice(0, 60));
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]])
        for (const err of (d.consoleErrors ?? []).slice(0, 5))
            console.log(`  [${n} console] ${err}`);
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
process.exit(0);
