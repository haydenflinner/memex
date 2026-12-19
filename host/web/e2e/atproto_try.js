// Atproto end to end (docs/federation.md): real browsers, a
// real keeper, a dev iroh relay, and a real PDS and PLC directory on
// this machine. Nothing is mocked; no public service is contacted.
//
//   A becomes a person, claims @alice, and ties the PDS account
//     alice.test through the PDS's own OAuth screens.
//   A makes a page public and lists it: a publication and a document
//     record land in alice.test's public repo, and the keeper's
//     verification routes answer with the same AT-URIs.
//   A unlists it: the document record is gone.
//   A disconnects: every record the app wrote is gone. (The members'
//   copy is e2e/atproto_copy_try.lina: one script must fit one hold of
//   the build lock.)
//
// The local atproto network comes from `e2e/atproto_net.mjs` (it needs
// `@atproto/dev-env`, which this package does not depend on: install it
// in a scratch directory and run the script from there).
//
//     node /path/to/atproto_net.mjs /tmp/atp-net.json &
//     ATP_NET=/tmp/atp-net.json node e2e/atproto_try.js
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages.
// r[verify atproto.tie.make]
// r[verify atproto.tie.undo]
// r[verify atproto.publication]
// r[verify atproto.listing.record]
// r[verify atproto.listing.remove]
// r[verify atproto.verify.publication]
// r[verify atproto.verify.document]
import { ATP, BASE, addProse, atp, connected, finish, keeperGet, launch, net, ok, publicRecord, rkey, rosterOfOpen, shot, tie, until, url } from './atproto_kit.js';

let failure = null;
try {
    const A = await launch('A');
    await A.boot(url);
    await connected(A);
    await A.eval(net(`.create('alice')`), true);
    ok('A claims @alice', (await A.eval(net(`.claim('alice')`), true)) === null);
    const alice = await A.eval(net('.person'));

    // ── the account tie ────────────────────────────────────────────────
    ok('before a tie the keeper vouches for no publication', (await keeperGet('/.well-known/site.standard.publication/p/alice')).status === 404);
    await tie(A, ATP.alice);
    ok('the consent screen names only narrow grants', !!A.consentText && !/full access|all of your/i.test(A.consentText), (A.consentText ?? '').slice(0, 300));
    await connected(A);
    ok('A is tied to alice.test', (await A.eval(atp('.link'))).did === ATP.alice.did);
    ok("the account's half names the person", (await publicRecord(ATP.alice.did, 'family.nina.person', 'self'))?.person === alice);
    const pubUri = `at://${ATP.alice.did}/site.standard.publication/${rkey(alice)}`;
    const wk = await until(() => keeperGet('/.well-known/site.standard.publication/p/alice'), (r) => r.status === 200);
    ok('the keeper vouches for the publication', wk.status === 200 && wk.body === pubUri, `${wk.status} ${wk.body}`);

    // ── an outside listing ─────────────────────────────────────────────
    await A.openPage('garden');
    await addProse(A, '= The Garden\nWater the *tomatoes* at dawn.');
    await A.eval(`__lit.doc.addCard(40, 300, 400, 'code', 'let secret_number = 41'); __lit.doc.dirty(); __lit.syncCards()`);
    const garden = await rosterOfOpen(A);
    ok('a private page sends nothing out', (await publicRecord(ATP.alice.did, 'site.standard.document', rkey(garden))) === null);
    await A.eval(net(`.access('read')`), true);
    ok('a public page that is not listed sends nothing out', (await publicRecord(ATP.alice.did, 'site.standard.document', rkey(garden))) === null);
    await A.eval(net('.setListed(true)'), true);
    const doc = await until(() => publicRecord(ATP.alice.did, 'site.standard.document', rkey(garden)), Boolean, 60000);
    ok('a public, listed page gets an outside listing', !!doc, await A.eval('__lit.status'));
    ok('…it names the publication and its path', doc?.site === pubUri && doc?.path === '/garden', JSON.stringify([doc?.site, doc?.path]));
    ok("…its text is the page's prose, without marks or code", doc?.textContent === 'The Garden\nWater the tomatoes at dawn.', JSON.stringify(doc?.textContent));
    ok('…its pointer names the live page and holds no key', doc?.content?.$type === 'family.nina.page' && doc.content.page === garden && Object.keys(doc.content).sort().join() === '$type,host,name,page', JSON.stringify(doc?.content));
    const pub = await publicRecord(ATP.alice.did, 'site.standard.publication', rkey(alice));
    ok('the publication lives at /p/alice', pub?.url === `${new URL(BASE).origin}/p/alice`, JSON.stringify(pub));
    const stub = await until(() => keeperGet('/p/alice/garden'), (r) => r.status === 200);
    const docUri = `at://${ATP.alice.did}/site.standard.document/${rkey(garden)}`;
    ok('the keeper vouches for the listing', stub.status === 200 && stub.body.includes(`<link rel="site.standard.document" href="${docUri}"`), `${stub.status} ${stub.body.slice(0, 300)}`);
    ok('…and holds no page content', !stub.body.includes('tomatoes'));
    // The keeper takes one name record a second from a link, and the
    // page's first picture has just been published: a person who is
    // told "rate" clicks again, and so does this.
    for (let i = 0; i < 6 && (await A.eval(net('.listed()'))); i++) {
        if (i) await new Promise((r) => setTimeout(r, 1500));
        await A.eval(net('.setListed(false)'), true);
    }
    const unlisted = `${await A.eval('__lit.status')} · listed ${await A.eval(net('.listed()'))}`;
    const gone = await until(() => publicRecord(ATP.alice.did, 'site.standard.document', rkey(garden)), (v) => v === null);
    ok('unlisting deletes the outside listing', gone === null, `${unlisted} · marks ${JSON.stringify(await A.eval(atp('.marks')))} · ${(A.consoleAll ?? []).filter((l) => l.startsWith('[atproto]')).join(' | ')}`);

    // ── undoing the tie ────────────────────────────────────────────────
    await A.eval(atp('.disconnect()'), true);
    ok('disconnecting clears the tie in the app', (await A.eval(atp('.link'))) === null, await A.eval('__lit.status'));
    ok("…deletes the account's half", (await publicRecord(ATP.alice.did, 'family.nina.person', 'self')) === null);
    ok('…deletes the publication', (await publicRecord(ATP.alice.did, 'site.standard.publication', rkey(alice))) === null);
    const wk2 = await until(() => keeperGet('/.well-known/site.standard.publication/p/alice'), (r) => r.status === 404);
    ok('…and the keeper stops vouching', wk2.status === 404, `${wk2.status} ${wk2.body}`);
} catch (e) {
    failure = e;
}
await finish(failure);
