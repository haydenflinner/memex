// Multiplayer pong: two persons on one page, linked live
// (e2e/livenet.js), real wasm transport, two copies of the same `pong-mp` program. A shares a
// copy of the page with B, both run the game. Then we check that
// (a) both VMs claimed a seat, (b) B's paddle writes land in A's
// render (and vice versa), and (c) the owner-simulated ball moves on
// the non-owner's screen. Runs the whole chan path for real:
// Shared<T>.set → chan frames → chan:pong list → iroh → gameFrame
// feed → Shared<T>.get on the far side.
//
//     node e2e/pongmp_try.js
//

import { elapse, settled } from './drive.js';
import { startNet, livePair } from './livenet.js';

const net = await startNet();

const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

// Court state read off the draw prims. Paddles are the 18×110 rects
// at the walls (glow rects are 30×122), the ball the 18×18 square.
// NB `game.prims()` is a *count*. The specs live on `rep().prims`.
const probe = `(() => {
    const P = __lit.game.rep()?.prims ?? [];
    let p1 = null, p2 = null, ball = null, waiting = false, who = '?', peers = 0;
    for (const p of P) {
        if (p.kind === 'text') {
            if ((p.text ?? '').includes('waiting')) waiting = true;
            const m = /you: (\\w+) · peers: (\\d+)/.exec(p.text ?? '');
            if (m) { who = m[1]; peers = +m[2]; }
        }
        if (p.kind !== 'rect') continue;
        if (p.h === 110) { if (p.x < 500) p1 = p.y; else p2 = p.y; }
        if (p.w === 18 && p.h === 18) ball = { x: p.x, y: p.y };
    }
    return { p1, p2, ball, waiting, who, peers };
})()`;

// Nudge one paddle on a driver and return how far it moved locally.
async function nudge(d, key, ms = 500) {
    await d.eval(`__lit.game.hold('${key}')`, true);
    await elapse(ms, 'a held key: paddle travel is proportional to hold time');
    await d.eval(`__lit.game.release('${key}')`, true);
}

/// Bundled pages don't sync: A copies `pong-mp`'s cards onto its own page.
async function copyPong(d) {
    const room = await d.eval('__lit.doc.id');
    await d.openPage('pong-mp', { listed: true });
    const cards = await d.eval(`JSON.parse(__lit.doc.page.cardsJson()).map((c) => ({ x: c.x, y: c.y, w: c.w, kind: c.kind, text: c.text }))`);
    await d.eval(`__lit.openPage(${JSON.stringify('pong-room')})`, true);
    await d.waitFor(`__lit.doc.id === ${JSON.stringify(room)}`, { timeout: 15000 });
    for (const c of cards) await d.eval(`__lit.doc.addCard(${c.x}, ${c.y}, ${c.w || 400}, ${JSON.stringify(c.kind)}, ${JSON.stringify(c.text ?? '')})`, true);
    await d.eval('__lit.syncCards()', true);
}

try {
    await livePair(net, A, B, 'pong-room', { prep: copyPong });
    ok('peers linked live on pong-room', true);

    // Wait for B's copy of the game card, then run the game on both.
    await B.waitFor(
        `__lit.cards.some(c => c.text && c.text.includes('chan::open("pong")'))`,
        { timeout: 20000, label: 'game source synced' },
    );
    await A.eval(`__lit.game.start()`, true);
    await B.eval(`__lit.game.start()`, true);
    await A.waitFor(`__lit.game.frames() > 5`, { timeout: 15000, label: 'A running' });
    await B.waitFor(`__lit.game.frames() > 5`, { timeout: 15000, label: 'B running' });
    // B opened A's shared page (`library-*`, foreign): the `peers` capability
    // gate holds live and durable channel frames until B clicks Allow.
    await B.waitFor(`(__lit.visit.capAsk()?.caps ?? []).includes('peers')`, { timeout: 15000, label: 'B peers ask' });
    await B.clickQuery(`[...document.querySelectorAll('[aria-label="page capability permission"] button')].find((b) => b.textContent.trim() === 'Allow')`);
    await B.waitFor(`!(__lit.visit.capAsk()?.caps ?? []).includes('peers')`, { timeout: 15000, label: 'B peers granted' });
    ok('game running on both', true);

    // Seat claims resolve through the merged "seats" map, the
    // 'waiting for a peer…' banner disappears on both sides.
    await A.waitFor(`!(${probe}).waiting`, { timeout: 15000, label: 'A seated' });
    await B.waitFor(`!(${probe}).waiting`, { timeout: 15000, label: 'B seated' });
    ok('seats claimed on both', true);

    // Seat claims converge through the merged "seats" map, the HUD
    // says who each side thinks it is. Claims race on join, so give the
    // merge a few seconds to settle before comparing.
    const seatOf = async (d) => (await d.eval(`(${probe}).who`, true));
    let seatA = await seatOf(A);
    let seatB = await seatOf(B);
    try {
        await A.waitFor(
            `(() => { const w = (${probe}).who; return w !== '?' && w !== 'spectator' })()`,
            { timeout: 10000 },
        );
        // Re-poll until the pair differs or time out, the loser's
        // re-claim rides one more sync round trip.
        [seatA, seatB] = await settled(
            async () => [await seatOf(A), await seatOf(B)],
            ([a, b]) => a !== b && a !== 'spectator' && b !== 'spectator',
            { timeout: 20000, interval: 200 },
        );
    } catch { /* fall through to the asserts with what we have */ }
    ok('seats differ', seatA !== seatB && seatA !== 'spectator' && seatB !== 'spectator',
        `A=${seatA} B=${seatB}`);

    // The crossing: B moves its paddle, A's render of that paddle
    // follows through the chan frames.
    const field = seatB === 'left' ? 'p1' : 'p2';
    await nudge(B, seatB === 'left' ? 's' : 'arrowdown');
    const bAfter = await B.eval(probe, true);
    await A.waitFor(
        `(() => { const s = ${probe}; return s.${field} !== null && Math.abs(s.${field} - ${bAfter[field]}) < 60 })()`,
        { timeout: 20000, label: `B's ${field} visible on A` },
    );
    ok(`B's paddle moved on A (${field})`, true);

    // And back the other way: A moves, B follows.
    const aField = seatA === 'left' ? 'p1' : 'p2';
    const aKey = seatA === 'left' ? 'w' : 'arrowup';
    await nudge(A, aKey);
    const aAfter = await A.eval(probe, true);
    await B.waitFor(
        `(() => { const s = ${probe}; return s.${aField} !== null && Math.abs(s.${aField} - ${aAfter[aField]}) < 60 })()`,
        { timeout: 20000, label: `A's ${aField} visible on B` },
    );
    ok(`A's paddle moved on B (${aField})`, true);

    // The ball sim runs on the left seat only, its merged value should
    // move on both screens. Sample ball x twice on the non-owner.
    const nonOwner = seatA === 'left' ? B : A;
    const b0 = await nonOwner.eval(`(${probe}).ball`, true);
    const b1 = await settled(async () => await nonOwner.eval(`(${probe}).ball`, true), (b1) => b0 && b1 && (b0.x !== b1.x || b0.y !== b1.y));
    ok(
        'ball moves on the non-owner',
        b0 && b1 && (b0.x !== b1.x || b0.y !== b1.y),
        `ball=${JSON.stringify(b0)}→${JSON.stringify(b1)}`,
    );

    // Departure: stop B's game, its heartbeat goes stale in lamport
    // ticks (~1.5s of A ticks), A's live roster drops to one link even
    // though B's browser is still synced. members() would count B
    // forever; the heartbeat count doesn't.
    await B.eval(`__lit.game.stop()`, true);
    await A.waitFor(`(${probe}).peers === 1`, { timeout: 20000, label: 'A drops B from the roster' });
    ok('departed peer leaves the live roster', true);

    // Rejoin: a fresh session under the same user id reclaims a seat,
    // the stale holder's conn is reaped, the user's name claim stands.
    await B.eval(`__lit.game.start()`, true);
    await B.waitFor(`__lit.game.frames() > 5`, { timeout: 15000, label: 'B restarted' });
    await A.waitFor(`(${probe}).peers === 2`, { timeout: 20000, label: 'A sees B back' });
    await B.waitFor(`!(${probe}).waiting`, { timeout: 20000, label: 'B re-seated' });
    const seatB2 = await seatOf(B);
    ok('B rejoins under the same user and takes a seat', seatB2 !== 'spectator' && seatB2 !== '?', `B=${seatB2}`);

    // The wire under it all: durable chan:pong holds name claims and score
    // on both docs, while live ~pong (beats, seats, paddles, ball) rides
    // the live links and never enters the page doc.
    const [fa, fb] = [
        await A.eval(`__lit.doc.page.chanFrames('pong').length`, true),
        await B.eval(`__lit.doc.page.chanFrames('pong').length`, true),
    ];
    ok('chan frames on both sides', fa > 0 && fb > 0, `A=${fa} B=${fb}`);
    const [la, lb] = [
        await A.eval(`__lit.doc.page.chanFrames('~pong').length`, true),
        await B.eval(`__lit.doc.page.chanFrames('~pong').length`, true),
    ];
    ok('live ~pong channel never enters page doc', la === 0 && lb === 0, `A=${la} B=${lb}`);
} catch (e) {
    for (const [n, d] of [['A', A], ['B', B]]) console.log(`  [${n}] ` + (await d.eval(`JSON.stringify({ rb: __lit.game.rb?.() ?? null, fx: __lit.pageFx, peers: __lit.net().peers })`).catch((x) => String(x))));
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]]) {
        for (const err of (d.consoleErrors ?? []).slice(0, 5))
            console.log(`  [${n} console] ${err}`);
        try {
            const diag = await d.eval(`(() => ({
                status: __lit.status,
                on: __lit.game.on(),
                frames: __lit.game.frames(),
                tiles: __lit.game.tiles(),
                rep_err: __lit.game.rep()?.error ?? null,
                log: __lit.game.log().slice(-5),
                chanDoc: __lit.doc.page.chanFrames('pong').length,
                probe: ${probe},
            }))()`, true);
            console.log(`  [${n} diag]`, JSON.stringify(diag).slice(0, 800));
        } catch (de) {
            console.log(`  [${n} diag failed] ${de}`);
        }
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
