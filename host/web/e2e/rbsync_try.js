// Rollback pacing and checks, two browsers: inputs ride a 2-frame delay,
// peers compare state hashes every 30 confirmed frames and agree; a
// program that folds in `game::player()` (each side's own rank)
// diverges, and the check says so; a peer that stops sending holds the
// other within the prediction cap, until it leaves rollback and plays on.
//
//     node e2e/rbsync_try.js

import { startNet, livePair } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

// Holding `q` anywhere makes the world fold in game::player(). A
// program bug that splits the sims.
const gameSrc = `use game;

fn init() -> int { 0 }

fn tick(w: int, inp: Input, evs: [Ev]) -> int {
    let h = 0;
    let q = false;
    let i = 0;
    while i < inp.players.len() {
        h = h + inp.players[i].held.len() * (i + 1);
        for k in inp.players[i].held {
            if k == "q" { q = true; }
        }
        i = i + 1;
    }
    let d = 0;
    if q { d = game::player() + 1; }
    (w * 31 + h + d + 1) mod 1000003
}

fn draw(w: int) {
    game::text(10.0px, 10.0px, f"me={game::player()} w={w}", 14.0px, "#fff");
}
`;
const rb = (d) => d.eval(`JSON.stringify(__lit.game.rb())`, true).then((s) => JSON.parse(s));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try {
    await livePair(net, A, B, 'mp-rbsync', { prep: (d) => d.eval(`__lit.doc.addCard(40, 40, 800, 'code', ${JSON.stringify(gameSrc)}); __lit.syncCards()`, true) });
    await B.waitFor(`__lit.cards.some(c => c.text && c.text.includes('use game'))`, { timeout: 30000, label: 'B has the game' });
    for (const d of [A, B]) await d.eval(`__lit.game.on() || __lit.game.start()`, true);
    for (const d of [A, B]) await d.waitFor(`(() => { const r = __lit.game.rb(); return r && !r.boot && r.n === 2; })()`, { timeout: 60000, label: 'rollback on' });

    // Clean play: checks run and agree.
    await A.eval(`__lit.game.hold('w')`, true);
    for (const d of [A, B]) await d.waitFor(`(__lit.game.rb()?.checks ?? 0) >= 3`, { timeout: 30000, label: 'checks ran' });
    const clean = await Promise.all([A, B].map(rb));
    ok('state checks run on both sides', clean.every((r) => r.checks >= 3), JSON.stringify(clean));
    ok('and agree', clean.every((r) => r.desync === null), JSON.stringify(clean));
    ok('time sync settles near zero', clean.every((r) => Math.abs(r.skew) < 3), JSON.stringify(clean.map((r) => r.skew)));
    await A.eval(`__lit.game.release('w')`, true);

    // A program bug splits the sims: the check catches it.
    await A.eval(`__lit.game.hold('q')`, true);
    await A.poll(`!!(__lit.game.rb()?.desync)`, Boolean, { timeout: 30000 }).catch(() => {});
    await B.poll(`!!(__lit.game.rb()?.desync)`, Boolean, { timeout: 5000 }).catch(() => {});
    const split = await Promise.all([A, B].map(rb));
    ok('a desync is reported', split.some((r) => r.desync), JSON.stringify(split.map((r) => r.desync)));
    ok('and says so on screen', /out of sync/.test(await A.eval(`__lit.status`)) || /out of sync/.test(await B.eval(`__lit.status`)));
    await A.eval(`__lit.game.release('q')`, true);

    // B stops: A predicts at most the cap past B's last input, then
    // holds; once B is gone A leaves rollback and plays on.
    await B.eval(`__lit.game.stop()`, true);
    await sleep(1500);
    const f0 = (await rb(A))?.frame;
    await sleep(1000);
    const f1 = (await rb(A))?.frame;
    ok('A holds within the prediction cap', f0 != null && f1 === f0, `frame ${f0} → ${f1}`);
    await A.waitFor(`__lit.game.rb() === null`, { timeout: 20000, label: 'A leaves rollback' });
    const g0 = await A.eval(`__lit.game.frames()`, true);
    await sleep(500);
    ok('and plays on alone', (await A.eval(`__lit.game.frames()`, true)) > g0);
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]]) {
        try {
            console.log(`  [${n}] ${JSON.stringify(await rb(d))}`);
        } catch {}
        for (const err of (d.consoleErrors ?? []).slice(0, 5)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
