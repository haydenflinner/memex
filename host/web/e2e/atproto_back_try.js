// Taking back from atproto, end to end (docs/federation.md, spec
// chapter 12 "Taking back"): one browser, a real keeper, a dev relay,
// and a real PDS and PLC directory on this machine.
//
//   A ties alice.test.
//   An open wall (anyone may write) gets a listing with no text.
//   A page that is deleted takes its listing with it.
//   A device with no session cannot take a record back: the app says
//     so and the record stays. When the device signs in again, the
//     start-up sweep deletes it.
//
// The local atproto network comes from e2e/atproto_net.mjs.
//
//     ATP_NET=/tmp/atp-net.json node e2e/atproto_back_try.js
//
// r[verify atproto.listing.open-wall]
// r[verify atproto.page.gone]
// r[verify atproto.sweep]
import { ATP, addProse, atp, connected, finish, launch, net, ok, publicRecord, rkey, rosterOfOpen, tie, until, url } from './atproto_kit.js';

const doc = (roster) => publicRecord(ATP.alice.did, 'site.standard.document', rkey(roster));
/// List the open page, the way a person who is told "rate" does: again.
const list = async (b, on) => {
    for (let i = 0; i < 6 && (await b.eval(net('.listed()'))) !== on; i++) {
        if (i) await new Promise((r) => setTimeout(r, 1500));
        await b.eval(net(`.setListed(${on})`), true);
    }
    return (await b.eval(net('.listed()'))) === on;
};

let failure = null;
try {
    const A = await launch('A');
    await A.boot(url);
    await connected(A);
    await A.eval(net(`.create('alice')`), true);
    ok('A claims @alice', (await A.eval(net(`.claim('alice')`), true)) === null);
    await tie(A, ATP.alice);
    await connected(A);

    // ── an open wall ───────────────────────────────────────────────────
    await A.openPage('wall');
    await addProse(A, 'Sign the wall. A visitor wrote this line.');
    const wall = await rosterOfOpen(A);
    await A.eval(net(`.access('write')`), true);
    ok('the wall is listed', await list(A, true));
    const wallDoc = await until(() => doc(wall), Boolean, 60000);
    ok('an open wall gets a listing', !!wallDoc && wallDoc.path === '/wall', JSON.stringify(wallDoc));
    ok("…with no text: the words on it are not all the owner's", !!wallDoc && !('textContent' in wallDoc), JSON.stringify(wallDoc?.textContent));

    // ── a deleted page ─────────────────────────────────────────────────
    await A.openPage('garden');
    await addProse(A, 'Water the tomatoes at dawn.');
    const garden = await rosterOfOpen(A);
    await A.eval(net(`.access('read')`), true);
    ok('the garden is listed', await list(A, true));
    ok('the garden has a listing', !!(await until(() => doc(garden), Boolean, 60000)));
    await A.eval('__lit.deletePage()', true);
    await A.waitFor(`!__lit.pages.some((p) => p.name === 'garden')`, { timeout: 60000, label: 'the garden is deleted' });
    ok('deleting the page deletes its listing', (await until(() => doc(garden), (v) => v === null, 30000)) === null, await A.eval('__lit.status'));
    ok('…and forgets its mark', !Object.values(await A.eval(atp('.marks'))).some((m) => m.r === garden));

    // ── a device with no session ───────────────────────────────────────
    await A.openPage('notes');
    await addProse(A, 'Notes that were public for a while.');
    const notes = await rosterOfOpen(A);
    await A.eval(net(`.access('read')`), true);
    ok('the notes are listed', await list(A, true));
    ok('the notes have a listing', !!(await until(() => doc(notes), Boolean, 60000)));
    // The same person on a device that never signed in to the account:
    // this browser, with the session's name forgotten.
    await A.eval(`localStorage.removeItem('nina:atp')`);
    await A.boot(url);
    await connected(A);
    await A.waitFor(`${atp('.link')}?.here === false`, { timeout: 60000, label: 'the tie shows, with no session here' });
    await A.openPage('notes');
    ok('the notes are unlisted here', await list(A, false));
    await A.waitFor(`/atproto record stays/.test(__lit.status)`, { timeout: 15000, label: 'the app says the record stays' });
    ok('a device with no session says the record stays', true);
    await new Promise((r) => setTimeout(r, 3000));
    ok('…and it does stay', !!(await doc(notes)));
    ok('…with the mark kept for a later device', Object.values(await A.eval(atp('.marks'))).some((m) => m.r === notes && m.pub === true));
    // Sign in again. Nothing is opened or edited: the sweep finds it.
    await tie(A, ATP.alice);
    await connected(A);
    ok('after a sign-in the sweep takes the record back', (await until(() => doc(notes), (v) => v === null, 45000)) === null, await A.eval('__lit.status'));
    ok('the open wall keeps its listing', !!(await doc(wall)));
} catch (e) {
    failure = e;
}
await finish(failure);
