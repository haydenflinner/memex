// Multiplayer game input: two persons on one page, linked live (e2e/livenet.js), real
// wasm transport. A shares a `use game` page with B, both
// run it. Then each side's held key must appear in the other's
// `input().players[i]` at its sorted-endpoint-id rank, not the far
// side's own rank. Rides the `{t:'ginput'}` frame on the live link
// (hub.ts). Two authors put a plain `use game` program under rollback
// once its shared genesis boots, where every `players[i].local` reads
// false, so "me" is `game::player()`, the rank in both modes.
//
//     node e2e/ginput_try.js

import { startNet, livePair } from './livenet.js';

const net = await startNet();

const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

// Reports each player's held count and whether it's this side's rank,
// a remote-held key reads `h>0 l=false` on the far side.
const gameSrc = `use game;

fn init() -> int { 0 }

fn tick(w: int, inp: Input, evs: [Ev]) -> int { w + 1 }

fn draw(w: int) {
    let inp = game::input();
    let i = 0;
    while i < inp.players.len() {
        let p = inp.players[i];
        game::text(10.0px, 10.0px + i * 30.0px,
            f"pc={inp.players.len()} p{i} h={p.held.len()} d={p.mouse_down} l={i == game::player()}",
            14.0px, "#fff");
        i = i + 1;
    }
}
`;

// A text prim naming a player (any index) holding `n` keys, remote-flagged.
const remoteHeld = (n) =>
    `(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.includes('h=${n}') && p.text.includes('l=false'))`;

try {
    await livePair(net, A, B, 'mp-ginput', { prep: (d) => d.eval(`__lit.doc.addCard(40, 40, 800, 'code', ${JSON.stringify(gameSrc)}); __lit.syncCards()`, true) });
    await B.waitFor(`__lit.cards.some(c => c.text && c.text.includes('use game'))`, { timeout: 30000, label: 'game source synced' });
    ok('peers linked live on mp-ginput', true);

    // Both run the game, a's page auto-ran when opened; B's lands
    // open after join and starts on its own.
    await A.eval(`__lit.game.on() || __lit.game.start()`, true);
    await B.eval(`__lit.game.on() || __lit.game.start()`, true);
    await A.waitFor(`(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.includes('pc=2'))`, {
        timeout: 20000,
        label: 'A sees 2 players',
    });
    await B.waitFor(`(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.includes('pc=2'))`, {
        timeout: 20000,
        label: 'B sees 2 players',
    });
    ok('both sides see pc=2', true);

    // Ranks agree with the sorted endpoint ids: each side's local
    // entry sits at its own sorted position.
    const idA = await A.eval(`__lit.net().id`, true);
    const idB = await B.eval(`__lit.net().id`, true);
    const iA = [idA, idB].sort().indexOf(idA);
    const iB = 1 - iA;
    ok('sorted ranks differ', iA !== iB, `A@${iA} B@${iB}`);
    const localAt = `(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.startsWith('pc=2 p${iA}') && p.text.endsWith('l=true'))`;
    ok('A local at sorted rank', await A.waitFor(localAt, { timeout: 10000, label: 'A local rank' }).then(() => true, () => false), `A@${iA}`);

    // A holds a key, b's feed must surface a remote player holding it.
    await A.eval(`__lit.game.hold('w')`, true);
    await B.waitFor(remoteHeld(1), { timeout: 20000, label: 'B sees A key' });
    ok('A held key lands on B as remote player', true);
    await A.eval(`__lit.game.release('w')`, true);

    // And the other way, b's key lands on A.
    await B.eval(`__lit.game.hold('x')`, true);
    await A.waitFor(remoteHeld(1), { timeout: 20000, label: 'A sees B key' });
    ok('B held key lands on A as remote player', true);
    await B.eval(`__lit.game.release('x')`, true);

    // Released state also crosses, the remote surface goes quiet.
    await A.waitFor(
        `(__lit.game.rep()?.prims ?? []).every(p => !p.text || !(p.text.includes('h=1') && p.text.includes('l=false')))`,
        { timeout: 20000, label: 'B release lands on A' },
    );
    ok('release propagates', true);
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]]) {
        try {
            const st = await d.eval(
                `JSON.stringify({on: __lit.game.on(), frames: __lit.game.frames(), netId: (__lit.net().id ?? '').slice(0,8), peers: __lit.net().peers, texts: (__lit.game.rep()?.prims ?? []).filter(p=>p.text).map(p=>p.text)})`,
                true,
            );
            console.log(`  [${n} state] ${st}`);
        } catch {}
        for (const err of (d.consoleErrors ?? []).slice(0, 5))
            console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
