// 📡/page-mentions, the privacy rule end to end (contract c1ba2b32):
// one board carries prose and md cards citing three names —
// `@alice/mention-target` (listed, members-only, shared to bob),
// `@alice/mention-secret` (exists, never listed) and
// `@alice/mention-ghost` (never made) — plus an 8-hex card cite.
// Bob, who may read the target, sees it as a link; carol, who may
// only read the board, sees the same card with no link at all, and
// her render of a mention nobody can resolve is byte-identical to
// bob's. Two extra browsers stand in for "the market's card cites":
// the card-id span links for both readers.
//
// A manual suite: it starts its own relay, keeper, vite and
// browsers, so it does not run under run.js.
//
//   node e2e/mentions_try.js
//
// 🔒/mentions-local: rendering a mention never asks the keeper. Bob and
// carol resolve from what their own navigation already cached; a card
// naming `@dave/never-seen` (a handle nobody navigated to) and the
// prose slashes "and/or" and "TCP/IP" must add no wire lookup at all.
//
// r[verify app.link.mentions] r[verify app.link.mentions.privacy]
// r[verify app.link.mentions.local]
import { elapse } from './drive.js';
import { startNet } from './livenet.js';
import { acceptSent } from './sent.js';

const net = await startNet();
const [A, B, C] = await net.browsers(3);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const N = (expr) => `__lit.network()${expr}`;
const js = JSON.stringify;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const addCard = (d, kind, text, y) =>
    d.eval(`__lit.doc.addCard(40, ${y}, 460, ${js(kind)}, ${js(text)}); __lit.doc.dirty(); __lit.syncCards()`, true);
const cardId = (d, frag) =>
    d.eval(`(__lit.cards.find((c) => c.text && c.text.includes(${js(frag)})) ?? {}).id`, true);

try {
    for (const d of [A, B, C]) await d.boot(net.url);
    for (const d of [A, B, C]) await until(d, N('.connected'), 'linked to the host', 120000);
    for (const [d, name] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) {
        await d.eval(N(`.create(${js(name)})`), true);
        const err = await d.eval(N(`.claim(${js(name)})`), true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }
    ok('three persons with handles', true);

    // ── alice: the target (listed, members-only, bob invited) ─────
    await A.openPage('mention-target');
    await addCard(A, 'code', 'fn target_page() { 1 }', 40);
    await until(A, `!!${N(`.rosterOf(__lit.doc.id)`)}`, 'target gets a roster', 60000);
    await A.eval(N(`.access('none')`), true);
    await until(A, N(`.view(${N(`.rosterOf(__lit.doc.id)`)})?.access === 'none'`), 'target members-only');
    await A.eval(N(`.setListed(true)`), true);
    await until(A, N('.listed()'), 'target name lists');
    await A.eval(N(`.share('@bob', 'read')`), true);
    await until(A, N(`.members().some((m) => m.label === '@bob' && m.role === 'read')`), 'bob is a reader');
    const targetRoster = await A.eval(N(`.rosterOf(__lit.doc.id)`));
    ok('the target is listed but members-only', !!targetRoster, targetRoster);

    // ── alice: a page that exists but no one else may name ────────
    await elapse(1500, 'name record cooldown');
    await A.openPage('mention-secret');
    await addCard(A, 'code', 'fn secret_page() { 2 }', 40);
    // never listed: the wire never answers its name

    // ── alice: the board, public read ─────────────────────────────
    await elapse(1500, 'name record cooldown');
    await A.openPage('mention-board');
    await addCard(A, 'code', 'fn cited_card() { 42 }', 40);
    const citedId = await cardId(A, 'cited_card');
    const id8 = citedId.slice(0, 8);
    await addCard(A, 'prose', 'links: @alice/mention-target, @alice/mention-secret, @alice/mention-ghost, card ' + id8 + '.', 160);
    await addCard(A, 'prose', 'plain: @alice/mention-secret stays text.', 320);
    await addCard(A, 'md', 'md: @alice/mention-target, @alice/mention-secret, @alice/mention-ghost, card ' + id8 + '.', 480);
    await addCard(A, 'prose', 'nolook: ask @dave/never-seen, and/or read TCP/IP notes.', 640);
    const proseLinks = await cardId(A, 'links: @alice/mention-target');
    const prosePlain = await cardId(A, 'plain: @alice/mention-secret');
    const mdCard = await cardId(A, 'md: @alice/mention-target');
    ok('board cards minted', !!(proseLinks && prosePlain && mdCard), `${proseLinks} ${prosePlain} ${mdCard}`);
    await until(A, `!!${N(`.rosterOf(__lit.doc.id)`)}`, 'board gets a roster', 60000);
    await A.eval(N(`.access('read')`), true);
    await until(A, N(`.view(${N(`.rosterOf(__lit.doc.id)`)})?.access === 'read'`), 'board is public read');
    await A.eval(N(`.setListed(true)`), true);
    await until(A, N('.listed()'), 'board name lists');

    // ── bob: the share files the target, then he opens the board ──
    await acceptSent(B, { name: 'mention-target' });
    await until(B, `__lit.pages.some((p) => p.name === 'mention-target' && p.id.startsWith('library-'))`, 'the target share reaches bob', 90000);
    for (let i = 0; i < 10; i++) {
        if (await B.eval(`__lit.doc && __lit.doc.page && __lit.cards.some((c) => (c.text ?? '').includes('links: @alice/mention-target'))`, true)) break;
        await B.eval(`__lit.openPage('@alice/mention-board')`, true);
        await elapse(3000, 'the board fills for bob');
    }
    await until(B, `__lit.cards.some((c) => (c.text ?? '').includes('links: @alice/mention-target'))`, 'bob mounts the board', 60000);
    ok('bob opens the shared board', true);

    // ── carol: the board only ─────────────────────────────────────
    for (let i = 0; i < 10; i++) {
        if (await C.eval(`__lit.doc && __lit.cards.some((c) => (c.text ?? '').includes('links: @alice/mention-target'))`, true)) break;
        await C.eval(`__lit.openPage('@alice/mention-board')`, true);
        await elapse(3000, 'the board fills for carol');
    }
    await until(C, `__lit.cards.some((c) => (c.text ?? '').includes('links: @alice/mention-target'))`, 'carol mounts the board', 60000);
    ok('carol opens the public board', true);

    const bake = (d, id) => `(__lit.proseBmp[${js(id)}] ?? {})`;
    await until(B, `!!${bake(B, proseLinks)}.svg`, 'bob prose bake', 120000);
    await until(C, `!!${bake(C, proseLinks)}.svg`, 'carol prose bake', 120000);
    await until(B, `!!${bake(B, prosePlain)}.svg`, 'bob plain-card bake', 60000);
    await until(C, `!!${bake(C, prosePlain)}.svg`, 'carol plain-card bake', 60000);

    // A resolved mention links; unresolved ones stay text. The bake
    // re-runs when wire answers land (rt.mentionEpoch), so poll for
    // the link rather than asserting once.
    const bLinks = await until(B, `${bake(B, proseLinks)}.links.some((l) => l.dest === 'lit-page:@alice/mention-target')`, 'bob links the target', 60000).then(() => true);
    ok('bob sees @alice/mention-target as a link', bLinks);
    const bLinkList = await B.eval(`${bake(B, proseLinks)}.links.map((l) => l.dest)`, true);
    ok(
        'bob links the card cite, not the unreadable names',
        bLinkList.includes(`lit-card:${citedId}`) && !bLinkList.some((d2) => /mention-(secret|ghost)/.test(d2)),
        js(bLinkList),
    );

    // ── the stranger: identical card, no link ─────────────────────
    // Carol's own navigation to the board cached alice's names, so
    // the listed name resolves from that cache — the rights gate
    // (readableLibrary) is what keeps it text. Wait a beat, then hold
    // the negative.
    await elapse(12000, 'carol wire answers settle');

    // ── no keeper request per mention ─────────────────────────────
    // Before 🔒/mentions-local, rendering the `nolook:` card asked the
    // keeper for handle `dave` (and `and`, `tcp`): the control is that
    // the card is on screen for both readers when the log is read.
    for (const [d, who] of [[B, 'bob'], [C, 'carol']]) {
        await until(d, `__lit.cards.some((c) => (c.text ?? '').startsWith('nolook:'))`, `${who} has the nolook card`, 60000);
        const asked = await d.eval(`__lit.wireAskLog`, true);
        ok(`${who}: rendering mentions asked the keeper nothing`, !asked.some((k) => /^h:(dave|and|tcp)$/.test(k)), js(asked));
    }
    const cLinkList = await C.eval(`${bake(C, proseLinks)}.links.map((l) => l.dest)`, true);
    ok(
        'carol sees no page link on the identical card',
        !cLinkList.some((d2) => d2.startsWith('lit-page:')),
        js(cLinkList),
    );
    ok(
        'carol still gets the card cite link',
        cLinkList.includes(`lit-card:${citedId}`),
        js(cLinkList),
    );
    const cSvg = await C.eval(`${bake(C, proseLinks)}.svg`, true);
    ok('carol svg carries no lit-page affordance', !String(cSvg).includes('lit-page'));

    // The byte-identical promise: a mention nobody can resolve
    // renders the same for every reader — compare the baked SVGs of
    // the `plain:` card on both bodies.
    const bPlain = await B.eval(`${bake(B, prosePlain)}.svg`, true);
    const cPlain = await C.eval(`${bake(C, prosePlain)}.svg`, true);
    ok('unresolvable mention renders byte-identical for both readers', bPlain === cPlain, `bob ${String(bPlain).length}b vs carol ${String(cPlain).length}b`);

    // ── md cards: same rule in HTML ───────────────────────────────
    const mdA = (id) => `.card[data-card-id="${id}"] .mdcard a`;
    await until(B, `document.querySelector(${js(mdA(mdCard) + '[data-href^="lit-page:"]')})`, 'bob md link appears', 60000);
    const bMdHrefs = await B.eval(`[...document.querySelectorAll(${js(mdA(mdCard))})].map((a) => a.dataset.href ?? a.getAttribute('href'))`, true);
    ok(
        'bob md card links the target + card cite only',
        bMdHrefs.includes('lit-page:@alice/mention-target') && bMdHrefs.includes(`lit-card:${citedId}`) && !bMdHrefs.some((h) => /mention-(secret|ghost)/.test(h)),
        js(bMdHrefs),
    );
    const cMdHrefs = await C.eval(`[...document.querySelectorAll(${js(mdA(mdCard))})].map((a) => a.dataset.href ?? a.getAttribute('href'))`, true);
    ok(
        'carol md card: card cite links, page names stay text',
        !cMdHrefs.some((h) => h.startsWith('lit-page:')) && cMdHrefs.includes(`lit-card:${citedId}`),
        js(cMdHrefs),
    );
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await net.stop();
    process.exit(fails ? 1 : 0);
}
