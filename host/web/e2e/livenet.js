// Shared setup for the live-link e2e suites (docs/network.md "Live"):
// a dev relay, a real keeper, vite, and browsers that are persons on
// one shared page, so their hubs link directly.
//
//   const net = await startNet();   // import from ./livenet.js
//   const [A, B] = await net.browsers(2);
//   await livePair(net, A, B, 'mp-room');   // both on the page, linked
//   …
//   await net.stop();
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

export async function startNet() {
    const relay = await startRelay();
    const keeper = await startKeeper(relay.url);
    const { base, close } = await serve();
    const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
    const launched = [];
    return {
        relay,
        keeper,
        base,
        url,
        async browsers(n, opts = {}) {
            const out = [];
            for (let i = 0; i < n; i++) {
                const d = await Driver.launch(opts);
                launched.push(d);
                out.push(d);
            }
            return out;
        },
        async stop() {
            for (const d of launched) await d.close().catch(() => {});
            await close();
            keeper.stop();
            relay.stop();
        },
    };
}

const net = (expr) => `__lit.network()${expr}`;

/// Boot `A` and `B` on the net, make each a person, put both on page
/// `name` (A's, shared to B by write link) and wait for the live link.
/// `prep(A)` runs on the open page before it's shared.
/// Resolves with the page's roster id.
export async function livePair(n, A, B, name, { timeout = 120000, prep = null } = {}) {
    for (const d of [A, B]) await d.boot(n.url);
    for (const d of [A, B]) await d.waitFor(net('.connected'), { timeout, label: 'linked to the host' });
    await A.eval(net(`.create('a')`), true);
    await B.eval(net(`.create('b')`), true);
    await A.openPage(name);
    // What A puts on the page before sharing it (a game card, say).
    if (prep) await prep(A);
    const local = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${net(`.rosterOf(${JSON.stringify(local)})`)}`, { timeout: 60000, label: `${name} gets a roster` });
    const roster = await A.eval(net(`.rosterOf(${JSON.stringify(local)})`));
    const link = await A.eval(net(`.link('write')`), true);
    await B.eval(net(`.openTicket(${JSON.stringify(link)})`), true);
    await B.waitFor(`${net(`.role(${JSON.stringify(roster)})`)} === 'write' && __lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, {
        timeout: 60000,
        label: `B on ${name}`,
    });
    for (const d of [A, B]) await d.waitFor(`__lit.net().peers === 1`, { timeout: 60000, label: 'live link' });
    return roster;
}
