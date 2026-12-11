// Ambient `bot` cards. Solo lifecycle and the cursor-page trick.
//
//   solo: a bot card ticks on its own wasm slot, particles paint on the
//         shared overlay, edits debounce-restart, a bad compile dies on
//         the card's chip without touching the page, delete stops it.
//   peers: B plants a `bot` card on its `cursor` page (published as its
//         name `cursor`, public-read). On a page A and B share, the
//         program runs on A's screen anchored to B's cursor.
//
//     node e2e/bot_try.js
import { startNet, livePair } from './livenet.js';

const net = await startNet();

const results = [];
const ok = (name, cond, detail = '') => {
    const line = `${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
    results.push(line);
    console.log(line);
};
async function poll(d, expr, ms = 20000) {
    return (await d.poll(expr, Boolean, { timeout: ms, interval: 100 })).value || null;
}

// The bot program every check uses (one burst a frame orbiting the
// anchor (`host::bot_x/bot_y`) card centre, or the peer's cursor).
const ORBIT = `let t = 0.0s
loop {
    t += game::input().dt
    let a = t.to("s") * 2.4
    let x = host::bot_x() + a.cos() * 60.0px
    let y = host::bot_y() + a.sin() * 34.0px
    game::burst(x, y, 2.0, 30.0px/s, 2.5px, 0.9s, 24.0px/s^2, ["#ffd166", "#4cc9f0"])
    game::yield_frame()
}`;

const addBot = (x, y) =>
    `(() => { const id = __lit.doc.addCard(${x}, ${y}, 340, 'bot', ${JSON.stringify(ORBIT)}); __lit.doc.dirty(); __lit.syncCards(); return id; })()`;

const [A, B] = await net.browsers(2);
let fails = 0;
try {
    // ── solo lifecycle on A ──
    // A and B are persons sharing `lesson-room`, linked live.
    await livePair(net, A, B, 'lesson-room');
    await A.openPage('bots-e2e');

    const botId = await A.eval(addBot(200, 200), true);
    ok('bot card starts ticking', !!(await poll(A, `__lit.bots().some(b => b.key === ${JSON.stringify(botId)} && b.frames > 10)`, 15000)));
    ok('bot bursts flow', !!(await poll(A, `__lit.bots().find(b => b.key === ${JSON.stringify(botId)})?.bursts > 0`)));

    // edit → debounce → restart (frames reset, program keeps running)
    await poll(A, `__lit.bots()[0].frames > 80`);
    const f0 = await A.eval(`__lit.bots()[0].frames`, true);
    await A.eval(
        `(() => { const id = ${JSON.stringify(botId)}; const len = __lit.doc.cards().find(c => c.id === id).text.length; __lit.doc.spliceCard(id, 0, len, ${JSON.stringify(ORBIT.replace('2.4', '1.2'))}); __lit.doc.dirty(); __lit.syncCards(); })()`,
        true,
    );
    ok('edit restarts the session', !!(await poll(A, `(__lit.bots()[0]?.frames ?? 1e9) < ${Math.max(1, Math.floor(f0 / 2))}`, 15000)), `frames stuck at ${f0}`);

    // broken program → dead chip, doc alive
    await A.eval(
        `(() => { const id = ${JSON.stringify(botId)}; const len = __lit.doc.cards().find(c => c.id === id).text.length; __lit.doc.spliceCard(id, 0, len, 'this is not valid mimas !!!'); __lit.doc.dirty(); __lit.syncCards(); })()`,
        true,
    );
    ok('bad compile marks the bot dead', !!(await poll(A, `!!__lit.bots()[0]?.dead`, 15000)));
    ok('doc keeps ticking', !!(await A.eval(`!!__lit.doc && __lit.doc.name() === 'bots-e2e'`, true)));

    // heal → runs again
    await A.eval(
        `(() => { const id = ${JSON.stringify(botId)}; const len = __lit.doc.cards().find(c => c.id === id).text.length; __lit.doc.spliceCard(id, 0, len, ${JSON.stringify(ORBIT)}); __lit.doc.dirty(); __lit.syncCards(); })()`,
        true,
    );
    ok('healed bot runs again', !!(await poll(A, `__lit.bots()[0] && !__lit.bots()[0].dead && __lit.bots()[0].frames > 10`, 15000)));

    // delete → teardown
    await A.eval(`__lit.doc.deleteCard(${JSON.stringify(botId)}); __lit.doc.dirty(); __lit.syncCards()`, true);
    ok('deleted card stops its session', !!(await poll(A, `__lit.bots().length === 0`)));

    // page swap → teardown; return → re-boot
    await A.eval(addBot(300, 260), true);
    await poll(A, `__lit.bots().length === 1`);
    await A.openPage('welcome');
    ok('page swap stops bots', !!(await poll(A, `__lit.bots().length === 0`)));
    await A.openPage('bots-e2e');
    ok('returning reboots the bot', !!(await poll(A, `__lit.bots().length === 1 && __lit.bots()[0].frames > 5`, 15000)));

    // ── B's cursor-page bot runs on A's screen ──
    await A.openPage('lesson-room');

    // B's `cursor` page: an ordinary page by that name, the session
    // makes it public-read and publishes it as B's name `cursor`.
    await B.openPage('cursor');
    await B.eval(addBot(80, 80), true);
    // …then back to the shared page, a cursor bot only runs while the
    // peer's cursor is on *this* page.
    await B.openPage('lesson-room');

    // B waves its cursor so presence carries it to A, `net().cursor`
    // pokes the same `presence.move` a real pointermove does. Presence
    // TTLs out at 3s, so B keeps waving on an interval the whole time
    // A's checks poll, a still cursor IS a gone peer (by design the
    // bot only runs while the peer's cursor is live).
    await B.eval(
        `window.__botwave = setInterval(() => { const t = Date.now() / 300; __lit.net().cursor(360 + Math.sin(t) * 120, 320 + Math.cos(t * 0.7) * 60); }, 150)`,
        true,
    );
    ok('A sees B on the page', !!(await poll(A, `__lit.presence().peers.length >= 1`, 20000)));
    const botsDbg = async () =>
        JSON.stringify({
            bots: await A.eval(`__lit.bots()`, true),
            bNames: await B.eval(`__lit.network().names().then((ns) => ns.map((n) => n.name + ':' + (n.page || '').slice(0, 8)))`, true),
            aSees: await A.eval(`__lit.network().cursorPage(__lit.presence().peers[0]?.person ?? '')`, true),
            aCur: await A.eval(`JSON.stringify({ docs: __lit.cursorDocs(), pageId: __lit.pageId, peerPages: __lit.presence().peers.map((p) => p.page) })`, true),
        });
    // A cursor-bot session keys on the peer's presence id and carries
    // `peer` set (the `peer:` prefix is only the restart-timer
    // namespace). "B's bot on A" = a session with peer = B's id.
    const peerBot = `__lit.bots().find(b => b.peer)`;
    ok(
        'B cursor bot runs on A',
        !!(await poll(A, `(() => { const b = ${peerBot}; return b && b.frames > 5 && !b.dead; })()`, 30000)),
        await botsDbg(),
    );
    ok(
        'B cursor bot emits particles on A',
        !!(await poll(A, `(${peerBot})?.bursts > 0`, 15000)),
        await botsDbg(),
    );
    await B.eval(`clearInterval(window.__botwave)`, true);
} finally {
    for (const r of results) if (r.startsWith('FAIL')) fails++;
    console.log(fails ? `\n${fails} FAIL` : '\nall green');
    await net.stop();
}
process.exit(fails ? 1 : 0);
