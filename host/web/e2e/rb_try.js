// Rollback netplay: two persons on one page, linked live (e2e/livenet.js), real wasm
// transport. A shares a `use game` page with B. The first author set
// of ≥2 restarts session 0 at a shared genesis (seed = fnv1a of the
// sorted endpoint ids) and steps it through the rollback controller:
// every frame rides a game-input datagram (ginput.ts: each carries the
// frames the peer hasn't acked), missing remote frames predict as
// repeated surfaces, late confirms rewind and resim. Proof is `gameRbSig(0, f)`: the same frame index hashes
// identically on both peers once its inputs confirm.
//
//     node e2e/rb_try.js

import { startNet, livePair } from './livenet.js';

const net = await startNet();

const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

// Deterministic shared world: held-key counts accumulate into `w` so
// a remote surface visibly lands; `game::player()` reports this peer's
// sorted-id rank; the draw text proves the merged players[] reached
// the program.
const gameSrc = `use game;

fn init() -> int { 0 }

fn tick(w: int, inp: Input, evs: [Ev]) -> int {
    let h = 0;
    let i = 0;
    while i < inp.players.len() {
        h = h + inp.players[i].held.len();
        i = i + 1;
    }
    (w + h) mod 100000
}

fn draw(w: int) {
    let inp = game::input();
    game::text(10.0px, 10.0px,
        f"me={game::player()} w={w}", 14.0px, "#fff");
    let i = 0;
    while i < inp.players.len() {
        let p = inp.players[i];
        game::text(10.0px, 40.0px + i * 30.0px,
            f"pc={inp.players.len()} p{i} h={p.held.len()} d={p.mouse_down} l={p.local}",
            14.0px, "#fff");
        i = i + 1;
    }
}
`;

const rbUp = `(() => { const r = __lit.game.rb?.(); return r && !r.boot && r.n === 2; })()`;
const remoteHeld = (n) =>
    `(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.includes('h=${n}') && p.text.includes('l=false'))`;

try {
    await livePair(net, A, B, 'mp-rb', { prep: (d) => d.eval(`__lit.doc.addCard(40, 40, 800, 'code', ${JSON.stringify(gameSrc)}); __lit.syncCards()`, true) });
    await B.waitFor(`__lit.cards.some(c => c.text && c.text.includes('use game'))`, { timeout: 30000, label: 'game source synced' });
    ok('peers linked live on mp-rb', true);

    await A.eval(`__lit.game.on() || __lit.game.start()`, true);
    await B.eval(`__lit.game.on() || __lit.game.start()`, true);

    // The first ginput packet from the peer (or the peer's presence in
    // the author set) triggers the shared-genesis restart. `rb()`
    // lands once the controller is enabled and past boot.
    const rbA = await A.waitFor(rbUp, { timeout: 30000, label: 'A rollback session' });
    const rbB = await B.waitFor(rbUp, { timeout: 30000, label: 'B rollback session' });
    ok('rollback enabled both sides', true);

    // Sorted ranks: each side's `me` is its own sorted position, and
    // `game::player()` on the Mimas side must agree with it.
    const idA = await A.eval(`__lit.net().id`, true);
    const idB = await B.eval(`__lit.net().id`, true);
    const iA = [idA, idB].sort().indexOf(idA);
    const iB = 1 - iA;
    const stA = await A.eval(`JSON.stringify(__lit.game.rb())`, true);
    const stB = await B.eval(`JSON.stringify(__lit.game.rb())`, true);
    ok('A rank', JSON.parse(stA).me === iA, `A me=${stA} want ${iA}`);
    ok('B rank', JSON.parse(stB).me === iB, `B me=${stB} want ${iB}`);
    ok(
        'game::player() on A',
        await A.eval(
            `(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.startsWith('me=${iA} '))`,
            true,
        ),
    );
    ok(
        'game::player() on B',
        await B.eval(
            `(__lit.game.rep()?.prims ?? []).some(p => p.text && p.text.startsWith('me=${iB} '))`,
            true,
        ),
    );

    // Frames advance on both sides.
    await A.waitFor(`(__lit.game.rb()?.frame ?? 0) > 90`, { timeout: 30000, label: 'A frames' });
    await B.waitFor(`(__lit.game.rb()?.frame ?? 0) > 90`, { timeout: 30000, label: 'B frames' });
    ok('frames advancing', true);

    // Input crosses under rollback, a's held key lands on B as a
    // remote surface once its frame confirms.
    await A.eval(`__lit.game.hold('w')`, true);
    await B.waitFor(remoteHeld(1), { timeout: 20000, label: 'B sees A key (rb)' });
    ok('A held key lands on B under rollback', true);

    // Determinism: pick a frame comfortably behind both counters so
    // every packet for it has long landed, give stragglers a beat,
    // then compare state sigs, equal hashes mean identical sims.
    const fA = await A.eval(`__lit.game.rb().frame`, true);
    const fB = await B.eval(`__lit.game.rb().frame`, true);
    const probe = Math.min(fA, fB) - 60;
    await new Promise((r) => setTimeout(r, 1200));
    const sigA = await A.eval(`__lit.game.simCall('gameRbSig', 0, ${probe})`, true);
    const sigB = await B.eval(`__lit.game.simCall('gameRbSig', 0, ${probe})`, true);
    ok('sigs present', sigA != null && sigB != null, `f=${probe} A=${sigA} B=${sigB}`);
    ok('sigs converge', sigA === sigB, `f=${probe} A=${sigA} B=${sigB}`);

    await A.eval(`__lit.game.release('w')`, true);
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]]) {
        try {
            const st = await d.eval(
                `JSON.stringify({on: __lit.game.on(), frames: __lit.game.frames(), rb: __lit.game.rb?.(), netId: (__lit.net().id ?? '').slice(0,8), peers: __lit.net().peers, texts: (__lit.game.rep()?.prims ?? []).filter(p=>p.text).map(p=>p.text)})`,
                true,
            );
            console.log(`  [${n} state] ${st}`);
        } catch {}
        for (const err of (d.consoleErrors ?? []).slice(0, 8))
            console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
