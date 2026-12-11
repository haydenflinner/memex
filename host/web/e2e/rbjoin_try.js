// Rollback across a change of players: A and B play under rollback, C
// joins, every side restarts at the new author set's shared genesis
// (a new epoch) and their sims match frame for frame; C leaves, A and
// B restart into their pair's epoch and still match. Proof is
// `gameRbSig(0, f)` per side at a frame all have confirmed.
//
//     node e2e/rbjoin_try.js

import { startNet, livePair } from './livenet.js';

const net = await startNet();
const [A, B, C] = await net.browsers(3);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

const gameSrc = `use game;

fn init() -> int { 0 }

fn tick(w: int, inp: Input, evs: [Ev]) -> int {
    let h = 0;
    let i = 0;
    while i < inp.players.len() {
        h = h + inp.players[i].held.len() * (i + 1);
        i = i + 1;
    }
    (w * 31 + h + 1) mod 1000003
}

fn draw(w: int) {
    game::text(10.0px, 10.0px, f"me={game::player()} w={w}", 14.0px, "#fff");
}
`;

const rb = (d) => d.eval(`JSON.stringify(__lit.game.rb())`, true).then((s) => JSON.parse(s));
/// Every side in rollback on the same epoch with `n` players, past
/// frame `past`.
async function settled(ds, n, past, label) {
    for (const d of ds)
        await d.waitFor(`(() => { const r = __lit.game.rb(); return r && !r.boot && r.n === ${n} && r.frame > ${past}; })()`, { timeout: 60000, label });
    const rs = await Promise.all(ds.map(rb));
    return rs;
}
/// Sigs at a frame every side confirmed long ago.
async function sigs(ds) {
    const fs = await Promise.all(ds.map(async (d) => (await rb(d)).frame));
    const probe = Math.min(...fs) - 60;
    await new Promise((r) => setTimeout(r, 1200)); // stragglers' packets land
    const out = await Promise.all(ds.map((d) => d.eval(`__lit.game.simCall('gameRbSig', 0, ${probe})`, true)));
    return { probe, out };
}

try {
    const roster = await livePair(net, A, B, 'mp-rbjoin', { prep: (d) => d.eval(`__lit.doc.addCard(40, 40, 800, 'code', ${JSON.stringify(gameSrc)}); __lit.syncCards()`, true) });
    await B.waitFor(`__lit.cards.some(c => c.text && c.text.includes('use game'))`, { timeout: 30000, label: 'B has the game' });
    for (const d of [A, B]) await d.eval(`__lit.game.on() || __lit.game.start()`, true);
    const two = await settled([A, B], 2, 90, 'A and B in rollback');
    ok('A and B share an epoch', two[0].epoch === two[1].epoch, JSON.stringify(two));
    await A.eval(`__lit.game.hold('w')`, true);
    let s = await sigs([A, B]);
    ok('A and B match', s.out[0] != null && s.out[0] === s.out[1], JSON.stringify(s));

    // C joins the page and the game.
    await C.boot(net.url);
    await C.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'C linked to the host' });
    await C.eval(`__lit.network().create('c')`, true);
    const link = await A.eval(`__lit.network().link('write')`, true);
    await C.eval(`__lit.network().openTicket(${JSON.stringify(link)})`, true);
    await C.waitFor(`__lit.network().role(${JSON.stringify(roster)}) === 'write' && __lit.doc?.name() === 'mp-rbjoin'`, { timeout: 60000, label: 'C on the page' });
    await C.waitFor(`__lit.cards.some(c => c.text && c.text.includes('use game'))`, { timeout: 30000, label: 'C has the game' });
    await C.waitFor(`__lit.net().peers === 2`, { timeout: 60000, label: 'C linked live to both' });
    await C.eval(`__lit.game.on() || __lit.game.start()`, true);
    const three = await settled([A, B, C], 3, 90, 'all three in rollback');
    ok('all three share a new epoch', three.every((r) => r.epoch === three[0].epoch) && three[0].epoch !== two[0].epoch, JSON.stringify(three));
    ok('ranks are 0, 1, 2', [...three.map((r) => r.me)].sort().join() === '0,1,2', JSON.stringify(three));
    await C.eval(`__lit.game.hold('x')`, true);
    s = await sigs([A, B, C]);
    ok('all three match', s.out[0] != null && s.out.every((x) => x === s.out[0]), JSON.stringify(s));

    // C leaves: A and B fall back to their pair.
    await C.eval(`__lit.game.stop()`, true);
    const back = await settled([A, B], 2, 90, 'A and B back to two');
    ok('A and B share the pair epoch again', back[0].epoch === back[1].epoch && back[0].epoch === two[0].epoch, JSON.stringify(back));
    s = await sigs([A, B]);
    ok('A and B still match', s.out[0] != null && s.out[0] === s.out[1], JSON.stringify(s));
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        try {
            console.log(`  [${n}] ${JSON.stringify({ rb: await rb(d), peers: await d.eval('__lit.net().peers') })}`);
        } catch {}
        for (const err of (d.consoleErrors ?? []).slice(0, 5)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
