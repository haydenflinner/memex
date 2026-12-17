// A collaborator goes offline, keeps working, reloads, and comes back
// (e2e/collab_kit.js: a real relay and keeper, one browser per person).
//
//   Alice and Bob share a page. Bob's network is cut (the tab and its
//   service worker). Edits stop crossing in both directions, which
//   proves the cut. Bob adds a card, types into a shared card and
//   retitles the page while Alice edits the same card. Bob reloads with
//   no network: his work, his handle and his presence name are all
//   still there. He edits again, the network comes back, and both
//   browsers converge with every edit from both sides present once.
//
// r[verify app.person.handle-kept]
// r[verify app.presence.name-stable]
// r[verify app.pages.title-durable]
// r[verify app.pages.joined-reopens]
//
//     node e2e/collab_offline_reconnect.js   (needs literate-keeper and iroh-relay built)
import { startCollab, converged, cardText, ops, identity, typeTitle, fingerprint, cut, N } from './collab_kit.js';
import { checker, appErrors, reload, sleep } from './durability_kit.js';

const { check, done } = checker('collab_offline_reconnect');
const js = JSON.stringify;
const net = await startCollab();
const PAGE = 'or-room';
const hasCard = (d, id) => d.eval(`__lit.doc.cards().some((c) => c.id === ${js(id)})`);
// The title the header shows: the field when the page is editable, the
// plain label while it is read-only (after an offline reload the page is
// read-only until the room's roster loads). The header can draw a frame
// after the doc opens, so wait a short time for `want`, then report what
// is shown and in which element.
const SHOWN_TITLE = `(() => { const i = document.querySelector('.db-title'); if (i) return { el: 'field', title: i.value };` +
    ` const s = document.querySelector('.db-title-static'); return s ? { el: 'label', title: s.textContent.trim() } : { el: 'none', title: null }; })()`;
const shownTitle = async (d, want) => {
    await d.waitFor(`${SHOWN_TITLE}.title === ${js(want)}`, { timeout: 5000, label: 'header shows the title' }).catch(() => {});
    return d.eval(SHOWN_TITLE);
};

try {
    const [A, B] = await net.people(['alice', 'bob']);
    for (const d of [A, B]) await d.eval(`__lit.mode = 'edit'`);
    let shared = '';
    await net.share(A, [B], PAGE, {
        prep: async (d) => {
            shared = await ops.add(d, 40, 60, 'code', '// shared\n');
        },
    });
    await converged([A, B], 'joined');
    const bobWho = JSON.parse(await identity(B));
    check('bob is a person with the handle bob', bobWho.handle === 'bob' && !!bobWho.person, bobWho);
    // a joiner's copy is a library doc with no name of its own: wait by id
    const bobDoc = await B.eval('__lit.doc.id');

    // ── an online reload reopens the shared page (and lets the service
    // worker keep every file the app fetched, as days of use would) ──
    await reload(B);
    const back = await B.waitFor(`__lit.doc?.id === ${js(bobDoc)}`, { timeout: 60000, label: 'bob back on the page' }).then(() => true, () => false);
    check('after a reload bob is back on the shared page', back, await B.eval('JSON.stringify({ id: __lit.doc?.id ?? null, status: __lit.status ?? null })').catch(() => '?'));
    await B.eval(`__lit.mode = 'edit'`);
    await converged([A, B], 'after the reload');
    // The cards match from local state alone; the cut needs bob's link
    // to be open again, or it has nothing to close.
    await B.waitFor(N('.connected'), { timeout: 60000, label: 'bob linked again after the reload' });

    // ── the cut is real ──
    // Right after a reload the relay link can be between two connects.
    // Cut only once bob has an open link, so the cut has one to close.
    await B.waitFor(`window.__collabOpen() > 0`, { timeout: 30000, label: 'bob has an open link' }).catch(() => {});
    const closed = await cut(B, true);
    check('the cut closed bob\'s open links', closed > 0, closed);
    const fromA = await ops.add(A, 420, 60, 'code', '// alice, while bob is away\n');
    const fromB = await ops.add(B, 40, 300, 'code', '// bob, offline\n');
    await sleep(6000);
    check('while bob is offline, alice\'s new card does not reach him', !(await hasCard(B, fromA)));
    check('and bob\'s new card does not reach alice', !(await hasCard(A, fromB)));

    // ── both work on the same card; bob retitles ──
    for (let k = 0; k < 5; k++) {
        await ops.splice(A, shared, -1, 0, `alice ${k}\n`);
        await ops.splice(B, shared, -1, 0, `bob ${k}\n`);
    }
    await typeTitle(B, 'Bob Offline Notes');
    await B.waitFor(`__lit.doc.page.metaGet('title') === 'Bob Offline Notes'`, { timeout: 10000, label: 'bob\'s title set' });
    const bobBefore = await fingerprint(B);

    // ── bob reloads with no network ──
    await reload(B);
    await B.waitFor(`__lit.doc?.id === ${js(bobDoc)}`, { timeout: 60000, label: 'bob back on the page offline' }).catch(async (e) => {
        throw new Error(`${e.message}; now on ${await B.eval('JSON.stringify({ id: __lit.doc?.id ?? null, name: __lit.doc?.name?.() ?? null })').catch(() => '?')}, want ${bobDoc}`);
    });
    await B.eval(`__lit.mode = 'edit'`);
    check('after an offline reload bob\'s page is exactly as he left it', (await fingerprint(B)) === bobBefore);
    const bobTitle = await shownTitle(B, 'Bob Offline Notes');
    check('his offline title is kept', bobTitle.title === 'Bob Offline Notes', bobTitle);
    const bobOff = JSON.parse(await identity(B));
    check('his handle is still bob with no network', bobOff.handle === 'bob', bobOff);
    check('his person and presence name are unchanged', bobOff.person === bobWho.person && bobOff.name === bobWho.name, { before: bobWho, after: bobOff });

    await ops.splice(B, shared, -1, 0, 'bob after reload\n');
    await ops.splice(A, shared, 0, 0, 'alice at the top\n');

    // ── back online ──
    await cut(B, false);
    await B.waitFor(`__lit.network().connected`, { timeout: 180000, label: 'bob relinks' });
    const fp = JSON.parse(await converged([A, B], 'reconnect', { timeout: 180000 }));
    const t = await cardText(A, shared);
    const want = ['alice at the top\n', ...[0, 1, 2, 3, 4].flatMap((k) => [`alice ${k}\n`, `bob ${k}\n`]), 'bob after reload\n'];
    check('every edit from both sides is in the shared card exactly once', want.every((s) => t.split(s).length === 2), t);
    check('both new cards are on both sides', fp.cards.some((c) => c[0] === fromA) && fp.cards.some((c) => c[0] === fromB));
    await A.waitFor(`__lit.doc.page.metaGet('title') === 'Bob Offline Notes'`, { timeout: 30000, label: 'alice gets bob\'s title' });
    const aliceTitle = await shownTitle(A, 'Bob Offline Notes');
    check('bob\'s offline title reaches alice', aliceTitle.title === 'Bob Offline Notes', aliceTitle);

    // ── after relinking, the keeper's answer keeps the handle ──
    await B.eval(`__lit.network().refreshMe()`, true);
    const bobOn = JSON.parse(await identity(B));
    check('online again, bob is still bob', bobOn.handle === 'bob' && bobOn.person === bobWho.person, bobOn);
    for (const d of [A, B]) check(`${d.label}: no app errors`, appErrors(d).length === 0, appErrors(d).slice(0, 5));
} catch (e) {
    check('threw', false, e instanceof Error ? e.stack : String(e));
} finally {
    await net.stop();
    done();
}
