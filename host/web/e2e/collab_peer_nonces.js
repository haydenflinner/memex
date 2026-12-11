// A peer that authored keeps the nonce entry that proves it is this
// device's, across reloads, and opening pages does not crowd it out.
// Before 9ba1ddbb3 every page handle a tab pinned wrote an entry (about
// 1,450 per load); the prune keeps the newest 4,000, so two or three
// reloads dropped the entry of the peer that wrote unsent edits, and the
// push left that peer out while it marked its ops as sent.
//
//   LIT_BASE=http://127.0.0.1:5199/ node e2e/collab_peer_nonces.js
//
// r[verify page.peer.nonce-kept]
// r[verify store.save.pagehide-journal]
import { startCollab, converged, ops } from './collab_kit.js';
import { checker, appErrors, reload } from './durability_kit.js';

const { check, done } = checker('collab_peer_nonces');
const js = JSON.stringify;
const net = await startCollab();

/// The peers of the open doc that hold ops, each with its nonce entry
/// (null when localStorage has none), and the number of entries.
const nonces = (d) =>
    d.eval(
        `(() => { const vv = JSON.parse(__lit.doc.page.vvJson()); const ks = Object.keys(localStorage);` +
            ` const entry = (p) => ks.filter((k) => k.endsWith('lit:peern:' + p)).map((k) => localStorage.getItem(k))[0] ?? null;` +
            ` return JSON.stringify({ count: ks.filter((k) => k.includes('lit:peern:')).length, peers: Object.fromEntries(Object.keys(vv).map((p) => [p, entry(p)])) }); })()`,
    ).then(JSON.parse);

try {
    const [alice, bob] = await net.people(['alice', 'bob']);
    await net.share(alice, [bob], 'nonce-room');
    const page = await bob.eval('__lit.doc.id');
    const device = await bob.eval(`Object.keys(localStorage).filter((k) => k.endsWith('lit:device')).map((k) => localStorage.getItem(k))[0] ?? ''`);
    /// Bob's peers in the doc: those whose entry names his device.
    const own = (n) => Object.keys(n.peers).filter((p) => n.peers[p]?.startsWith(device + '.'));
    await ops.add(bob, 40, 300, 'code', '// bob, first tab\n');
    await converged([alice, bob], 'first edit');
    const first = await nonces(bob);
    check("bob's first-tab peer has its nonce entry", own(first).length >= 1, first.peers);
    const counts = [first.count];
    for (let i = 1; i <= 3; i++) {
        await reload(bob);
        await bob.waitFor(`__lit.doc?.id === ${js(page)}`, { timeout: 60000, label: `bob back on the page (${i})` });
        counts.push((await nonces(bob)).count);
        await ops.add(bob, 40, 300 + 120 * i, 'code', `// bob, tab ${i + 1}\n`);
    }
    await converged([alice, bob], 'after three reloads');
    // converged only says the two agree: each of Bob's four edits must be in
    const texts = await alice.eval(`JSON.stringify(__lit.doc.cards().map((c) => c.text))`).then(JSON.parse);
    const want = ['// bob, first tab', '// bob, tab 2', '// bob, tab 3', '// bob, tab 4'];
    const lostEdits = want.filter((w) => !texts.some((t) => t.includes(w)));
    check("each of bob's four tabs' edits reaches alice", lostEdits.length === 0, { lostEdits, bobLog: (bob.consoleAll ?? []).filter((l) => /^\[(session|page|pc|idb|hub)\]/.test(l)).slice(-30) });
    const last = await nonces(bob);
    check('three reloads add few nonce entries (pages that only open add none)', counts[3] - counts[0] < 30, counts);
    check("bob's first-tab peers keep their entries", own(first).every((p) => !!last.peers[p]), { first: own(first), peers: last.peers });
    const authored = own(last).length >= own(first).length + 3;
    // On a failure, name every peer: Alice's own entries tell hers from a
    // peer of Bob's that lost its entry, and Bob's session log shows a
    // rebuild (a new handle, so a new peer) or a failed entry write.
    const why = authored
        ? null
        : {
              own: own(last),
              peers: last.peers,
              alice: await nonces(alice),
              aliceDevice: await alice.eval(`Object.keys(localStorage).filter((k) => k.endsWith('lit:device')).map((k) => localStorage.getItem(k))[0] ?? ''`),
              bobLog: (bob.consoleAll ?? []).filter((l) => /^\[(session|page|pc|idb|hub)\]/.test(l)).slice(-30),
          };
    check('each new tab authors under a peer with an entry', authored, why);
    for (const d of [alice, bob]) {
        const errs = await appErrors(d);
        check(`${d.label}: no app errors or exceptions`, errs.length === 0, errs.slice(0, 3));
    }
} catch (e) {
    check('threw', false, e.stack ?? String(e));
} finally {
    await net.stop();
}
done();
