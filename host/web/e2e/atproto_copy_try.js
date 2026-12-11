// The members' outside copy, end to end (docs/federation.md, spec
// chapter 12 "Outside copies"): two browsers, a real keeper, a dev
// relay, and a real PDS and PLC directory on this machine.
//
//   A ties alice.test, B ties bob.test. A shares a private page with B
//     and turns its copy on: a space exists on the PDS, bob.test is its
//     one member, the text is there and not in the public repo, and
//     both people's panels say who keeps the copy.
//   A removes B from the page: bob.test leaves the space's member list.
//   A turns the copy off: the space is gone.
//
// The local atproto network comes from e2e/atproto_net.mjs.
//
//     ATP_NET=/tmp/atp-net.json node e2e/atproto_copy_try.js
//
// r[verify atproto.copy.opt-in]
// r[verify atproto.copy.write]
// r[verify atproto.copy.members]
// r[verify atproto.copy.notice]
// r[verify atproto.copy.off]
import { ATP, addProse, atp, connected, finish, launch, net, ok, publicRecord, rkey, rosterOfOpen, shot, tie, until, url } from './atproto_kit.js';
import { acceptSent } from './sent.js';

let failure = null;
try {
    const A = await launch('A');
    await A.boot(url);
    await connected(A);
    await A.eval(net(`.create('alice')`), true);
    ok('A claims @alice', (await A.eval(net(`.claim('alice')`), true)) === null);
    const alice = await A.eval(net('.person'));
    await tie(A, ATP.alice);
    await connected(A);
    ok('A is tied to alice.test', (await A.eval(atp('.link'))).did === ATP.alice.did);

    // ── an outside copy ────────────────────────────────────────────────
    const B = await launch('B');
    await B.boot(url);
    await connected(B);
    ok('B claims @bob', (await B.eval(net(`.claim('bob')`), true)) === null);
    const bob = await B.eval(net('.person'));
    await tie(B, ATP.bob);
    await connected(B);
    ok('B is tied to bob.test', (await B.eval(atp('.link'))).did === ATP.bob.did);

    // A share needs the new member's authenticated MLS key package
    // (mls_group_try.js does the same by hand).
    await B.waitFor('__lit.channels && __lit.channels.live', { timeout: 60000, label: 'B speaks channel objects' });
    await B.eval(
        `(async () => {
            const wk = await __lit.mod('webkey');
            await wk.ensureWebKey();
            await wk.publishWebKey(__lit.channels, __lit.network().hub, 'bob');
            const mls = await __lit.mod('mls');
            window.mc = await mls.newMlsClient(__lit.network().person + ':bob');
            await mls.publishMlsKeyPackage(__lit.network().hub, 'bob', window.mc.keyPackage());
        })()`,
        true,
        60000,
    );

    await A.openPage('plans');
    await addProse(A, 'The surprise party is on Friday.');
    const plans = await rosterOfOpen(A);
    await A.eval(net(`.share('@bob', 'read')`), true);
    const shared = await A.eval('__lit.status');
    await A.waitFor(`${net('.members()')}.some((m) => m.label === '@bob')`, { timeout: 30000, label: `bob listed (share said: ${shared})` });
    ok('with the switch off, a private page has no outside copy', (await A.eval(atp('.spaceState()'), true)) === null);
    await A.eval(atp('.space(true)'), true);
    const st = await until(() => A.eval(atp('.spaceState()'), true), (v) => v?.members.length === 1 && !!v.text, 60000);
    ok('the switch makes a space whose one member is bob.test', st?.members.join() === ATP.bob.did, `${JSON.stringify(st)} — ${await A.eval('__lit.status')}`);
    ok("…holding the page's words", st?.text === 'The surprise party is on Friday.', JSON.stringify(st?.text));
    ok('the copy is not in the public repo', (await publicRecord(ATP.alice.did, 'site.standard.document', rkey(plans))) === null);
    // Open the shared page by its roster, never by name: a name can
    // also be a page of B's own.
    const mine = `__lit.pages.find((p) => ${net('.rosterOf(p.id)')} === ${JSON.stringify(plans)})?.id`;
    await acceptSent(B, { roster: plans });
    await B.waitFor(`!!${mine}`, { timeout: 60000, label: "the share reaches B's inbox" });
    await B.eval(`__lit.openPageId(${mine})`, true);
    await B.waitFor(`${net('.rosterOf(__lit.doc.id)')} === ${JSON.stringify(plans)}`, { timeout: 60000, label: 'B has the shared page open' });
    ok('B reads the page as a member, not a manager', (await B.eval(net(`.role(${JSON.stringify(plans)})`))) === 'read');
    const seen = await B.holds(`${atp('.spaceBy')} === ${JSON.stringify(alice)}`, { timeout: 30000 });
    const why = seen ? '' : await B.eval(`(async () => { const r = __lit.network().rosterOf(__lit.doc.id); const got = []; __lit.channels.tune('atspace:' + r, (o) => got.push({ id: o.rec.id.slice(0, 16), person: o.rec.person.slice(0, 8), to: (o.rec.to || '').slice(0, 8), gone: !!o.rec.gone })); await new Promise((x) => setTimeout(x, 5000)); return JSON.stringify({ roster: r, got, spaceBy: __lit.atproto().spaceBy, myRole: __lit.network().role(r), doc: __lit.doc.id }); })()`, true, 20000).catch((e) => String(e));
    ok("a member's client hears who keeps the copy", seen, why);

    // The send sheet itself, as each of them sees it.
    const panel = async (b) => {
        await b.eval(atp('.openPanel()'));
        await b.waitForEl('.sendsheet', { timeout: 15000 });
        await b.frames(4);
        await shot(b, `${b.label}-3-panel`);
        return b.eval(`document.querySelector('.sendsheet').innerText`);
    };
    // A's panel has been open since the tie was made, before the switch
    // was turned on: what it shows now is what a person watching saw.
    ok("the manager's open panel followed the switch", (await A.eval(`(() => { const l = [...document.querySelectorAll('.sendsheet label')].find((x) => x.textContent.includes('share a copy with members')); return l ? !!l.querySelector('input')?.checked : null; })()`)) === true);
    const panelA = await panel(A);
    // The tied account is an account matter: the People panel shows it,
    // the send sheet does not.
    ok('the manager is tied to the account', (await A.eval(atp('.link')))?.did === ATP.alice.did);
    ok("…and says that they keep a copy", /You share a copy of this page's text on atproto/.test(panelA));
    const box = await A.eval(`(() => { const l = [...document.querySelectorAll('.sendsheet label')].find((x) => x.textContent.includes('share a copy with members')); return l ? !!l.querySelector('input')?.checked : null; })()`);
    ok('…with the switch shown on', box === true, `switch ${box} · marks ${JSON.stringify(await A.eval(atp('.marks')))} · doc ${await A.eval('__lit.doc.id')}`);
    const panelB = await panel(B);
    ok("a member's panel names who keeps the copy and offers no switch",
        /@alice shares a copy of this page's text on atproto/.test(panelB) && !panelB.includes('share a copy with members on atproto'),
        panelB.slice(0, 900));

    await A.eval(net(`.unshare(${JSON.stringify(`p:${bob}`)})`), true);
    const st2 = await until(() => A.eval(atp('.spaceState()'), true), (v) => v?.members.length === 0, 60000);
    ok('removing bob from the page removes bob.test from the space', st2?.members.length === 0, JSON.stringify(st2));
    await A.eval(atp('.space(false)'), true);
    ok('turning the copy off deletes the space', (await A.eval(atp('.spaceState()'), true)) === null);

} catch (e) {
    failure = e;
}
await finish(failure);
