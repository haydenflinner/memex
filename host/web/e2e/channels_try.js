// The `#` commons end to end (channels.ts, annotate.ts): three browsers
// on a real keeper and relay. Alice and Bob friend up; Carol stays a
// stranger. A public object backfills to a tuner, a newer seq replaces
// it, a multi-chan object routes to every tuned channel it names, a
// friends-sealed value opens for the friend and not the stranger, and a
// tombstone retracts. Then the annotation cycle on `ink:<roster>`:
// strokes stay out of the doc, public/friends/private scopes gate who
// renders them, and `showAll` is the viewer's moderation choice.
// r[verify chan.tune] r[verify chan.sealed] r[verify chan.verify]
// r[verify chan.no-doc]
//
//     node e2e/channels_try.js
import { startNet } from './livenet.js';

const net = await startNet();
const [A, B, C] = await net.browsers(3);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const dec = 'new TextDecoder().decode';
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
/// Collector: `hook(d, 'got', chan)` records {person, id, seq, gone, to, value} on window.got.
const hook = (d, name, chan) =>
    d.eval(
        `window.${name} = window.${name} ?? []; __lit.channels.tune(${js(chan)}, (o) => window.${name}.push({ person: o.rec.person, id: o.rec.id, seq: o.rec.seq, gone: !!o.rec.gone, to: o.rec.to || '', value: o.value ? ${dec}(o.value) : null }))`,
        true,
    );

try {
    for (const d of [A, B, C]) await d.boot(net.url);
    for (const d of [A, B, C]) await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    const names = ['alice', 'bob', 'carol'];
    for (const [i, d] of [A, B, C].entries()) {
        await d.eval(`__lit.network().create(${js(names[i])})`, true);
        const err = await d.eval(`__lit.network().claim(${js(names[i])})`, true);
        if (err) throw new Error(`claim ${names[i]}: ${err}`);
    }
    for (const d of [A, B, C]) await until(d, `__lit.social().ready`, 'social page made', 60000);
    const [pa, pb, pc] = await Promise.all([A, B, C].map((d) => d.eval(`__lit.network().person`)));
    for (const [i, d] of [A, B, C].entries()) ok(`${names[i]} speaks channel objects`, await d.eval(`__lit.channels && __lit.channels.live`, true));

    // Alice and Bob are friends; Carol stays a stranger.
    await A.eval(`__lit.social().add('@bob')`, true);
    await until(B, `__lit.social().toasts().some((t) => t.kind === 'request' && t.person === ${js(pa)})`, 'B gets the request');
    await B.eval(`__lit.social().actOn('request', 'accept')`, true);
    await until(A, `__lit.social().state(${js(pb)}) === 'friend'`, 'A sees the friendship');
    await until(B, `__lit.social().state(${js(pa)}) === 'friend'`, 'B sees the friendship');
    ok('alice and bob are friends', true);
    const aSocial = await A.eval(`__lit.social().mySocial`, true);

    // ── the object protocol ──
    await hook(B, 'gotA', 't-a');
    await A.eval(`__lit.channels.put('probe', ['#T-A'], 'hello')`, true); // canon: '#' strips, lowercases
    await until(B, `window.gotA.some((o) => o.person === ${js(pa)} && o.value === 'hello')`, 'B hears the object');
    ok('a public object reaches a tuner, #name canonicalized', true);
    ok('…signed as alice', (await B.eval(`window.gotA[0].person`, true)) === pa);

    await A.eval(`__lit.channels.put('probe', ['t-a'], 'v2')`, true);
    await until(B, `window.gotA.some((o) => o.value === 'v2' && o.seq === 2)`, 'B sees seq 2');
    ok('a newer seq replaces the object', true);

    await hook(B, 'gotAB', 't-b');
    await A.eval(`__lit.channels.put('multi', ['t-a', 't-b'], 'both')`, true);
    await until(B, `window.gotA.some((o) => o.id === 'multi') && window.gotAB.some((o) => o.id === 'multi' && o.value === 'both')`, 'multi-chan routing');
    ok('an object routes to every tuned channel it names', true);

    await hook(B, 'gotS', 't-s');
    await hook(C, 'gotSC', 't-s');
    await A.eval(`__lit.channels.put('sec', ['t-s'], 'hidden', { to: ${js(aSocial)} })`, true);
    await until(B, `window.gotS.some((o) => o.id === 'sec')`, 'B hears the sealed object');
    await until(C, `window.gotSC.some((o) => o.id === 'sec')`, 'C hears the sealed object');
    const bSec = await B.eval(`window.gotS.find((o) => o.id === 'sec')?.value`, true);
    const cSec = await C.eval(`window.gotSC.find((o) => o.id === 'sec')?.value`, true);
    ok('a friends-sealed value opens for a friend', bSec === 'hidden', js(bSec));
    ok('…and not for a stranger', cSec === null, js(cSec));

    await A.eval(`__lit.channels.del('probe', ['t-a'])`, true);
    await until(B, `window.gotA.some((o) => o.id === 'probe' && o.gone)`, 'B gets the tombstone');
    ok('a tombstone retracts', true);

    // ── friend ink on a page ──
    await A.eval(`__lit.openPage('anno-target')`, true);
    const local = await A.eval(`__lit.doc.id`, true);
    await until(A, `!!__lit.network().rosterOf(${js(local)})`, 'the page gets a roster', 60000);
    const roster = await A.eval(`__lit.network().rosterOf(${js(local)})`, true);
    const docStrokes0 = await A.eval(`__lit.doc.strokes().length`, true);
    for (const d of [A, B, C]) await d.eval(`__lit.annos.watch(${js(roster)})`, true);

    await A.eval(`__lit.annos.beginStroke(1, 0, 0, 1, 0.1, 'pen', false);
        __lit.annos.pushPoint(10, 10, 0.5, 1);
        __lit.annos.pushPoint(20, 15, 0.5, 2);
        __lit.annos.pushPoint(30, 10, 0.5, 3);
        __lit.annos.endStroke(${js(roster)}, [])`, true);
    ok('a stroke records on my layer', (await A.eval(`__lit.annos.mine(${js(roster)}).length`, true)) === 1);
    ok('…without touching the doc', (await A.eval(`__lit.doc.strokes().length`, true)) === docStrokes0);

    await A.eval(`__lit.annos.setShare(${js(roster)}, 'public')`, true);
    await until(B, `__lit.annos.layers(${js(roster)}).some((l) => l.person === ${js(pa)} && l.scope === 'public' && l.strokes.length === 1)`, 'B sees the public ink');
    ok('public ink renders for a friend', true);
    ok('a stranger received it but filters it', await C.eval(`__lit.annos.annotators(${js(roster)}).includes(${js(pa)}) && !__lit.annos.layers(${js(roster)}).length`, true));
    await C.eval(`__lit.annos.setShowAll(true)`, true);
    await until(C, `__lit.annos.layers(${js(roster)}).some((l) => l.person === ${js(pa)})`, 'C opts in');
    ok('…and showAll is the stranger’s choice', true);

    await A.eval(`__lit.annos.setShare(${js(roster)}, 'friends')`, true);
    await until(B, `__lit.annos.layers(${js(roster)}).some((l) => l.person === ${js(pa)} && l.scope === 'friends')`, 'B sees the sealed repost');
    ok('friends scope still renders for a friend', true);
    await until(C, `!__lit.annos.annotators(${js(roster)}).includes(${js(pa)})`, 'C loses it');
    ok('…and a stranger can’t open it — no layer, no leak', true);

    await A.eval(`__lit.annos.setShare(${js(roster)}, 'private')`, true);
    await until(B, `!__lit.annos.layers(${js(roster)}).some((l) => l.person === ${js(pa)})`, 'B loses the layer');
    ok('going private tombstones it everywhere', true);
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 500));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        const st = await d.eval(`JSON.stringify({ status: __lit.status, gotA: window.gotA?.length, gotS: window.gotS, gotSC: window.gotSC })`, true).catch((x) => String(x));
        console.log(`  [${n}] ${String(st).slice(0, 1200)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 8)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
