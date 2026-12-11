// A person who reloads keeps a working host link. The reloaded tab
// dials again under the same device key, and the keeper holds two conns
// of one device for a moment: the new one registering, the displaced
// one tearing down, each on its own tasks. Before the fix the displaced
// conn's teardown could decide it still owned the device's slot, then
// run its leave after the new conn's `hi`. The world dropped the live
// peer, and every frame the tab sent after that came back as `deny
// "not connected"`, while the tab still showed connected (chaos run 23,
// devlog-durability-2026-12-09).
//
// `KEEPER_TEST_RACE_MS` widens the keeper's two windows so that one
// reload replays that interleaving every time: the new conn waits
// between its conn slot and its link slot, the displaced conn waits
// before its leave. The keeper fix makes the leave a no-op (the world
// keeps the conn number that said `hi`); the client fix drops a link the
// host has no session for and dials again.
//
//   LIT_BASE=http://127.0.0.1:5199/ node e2e/collab_redial_race.js
//
// r[verify keeper.link.generation]
// r[verify sync.host.deny-redial]
import { startCollab, converged, ops, N } from './collab_kit.js';
import { checker, appErrors, reload } from './durability_kit.js';

const { check, done } = checker('collab_redial_race');
const js = JSON.stringify;
const net = await startCollab({ keeperEnv: { KEEPER_TEST_RACE_MS: '300' } });

/// The keeper's log lines that name a re-dial over a live conn.
const redials = () => (net.keeper.log?.() ?? '').split('\n').filter((l) => l.includes('re-dialed — closing displaced conn')).length;

/// Frames the tab's host link read since `since`, by type (a deny with
/// its hint, `deny:not connected`).
const rxSince = (d, since) =>
    d.eval(`JSON.stringify((globalThis.__wireTrace ?? []).filter(([at, ev, link]) => at >= ${since} && ev === 'rx' && link === ${js(host())}).map((e) => e[4]))`, true).then(JSON.parse);

/// The host link's id as the trace writes it (its first 8 hex digits).
const host = () => net.keeper.id.slice(0, 8);

try {
    const [alice, bob] = await net.people(['alice', 'bob']);
    await net.share(alice, [bob], 'redial-room');
    const page = await bob.eval('__lit.doc.id');
    await ops.add(bob, 40, 300, 'code', '// bob, first tab\n');
    await converged([alice, bob], 'first edit');
    for (let i = 1; i <= 2; i++) {
        const before = redials();
        await reload(bob);
        await bob.waitFor(`__lit.doc?.id === ${js(page)}`, { timeout: 60000, label: `bob back on the page (${i})` });
        await bob.waitFor(N('.connected'), { timeout: 60000, label: `bob linked again (${i})` });
        const t = await bob.eval(`(globalThis.__wireTrace ?? []).filter((e) => e[1] === 'up' && e[2] === ${js(host())}).at(-1)?.[0] ?? Date.now()`);
        // past the displaced conn's widened leave (3 × 300 ms)
        await new Promise((r) => setTimeout(r, 2000));
        await ops.add(bob, 40, 300 + 120 * i, 'code', `// bob, tab ${i + 1}\n`);
        await ops.add(alice, 500, 300 + 120 * i, 'code', `// alice, after bob's reload ${i}\n`);
        await converged([alice, bob], `after bob's reload ${i}`, { timeout: 45000 });
        check(`reload ${i}: the keeper saw bob re-dial over his live conn`, redials() > before, { before, after: redials() });
        const rx = await rxSince(bob, t);
        const denied = rx.filter((f) => f === 'deny:not connected').length;
        check(`reload ${i}: bob's edits reach alice and hers reach him`, true);
        const ups = await bob.eval(`(globalThis.__wireTrace ?? []).filter(([at, ev, link]) => at >= ${t} && ev === 'up' && link === ${js(host())}).length`);
        // which layer held: 0 denies = the keeper kept the entry; 1 or 2
        // and a second link = the client dropped the ghosted link
        console.log(`  info reload ${i}: ${denied} "not connected" denies, ${ups} host link(s) since the reload`);
        check(`reload ${i}: bob's new link is not refused frame by frame`, denied < 3, { denied, rx: rx.slice(0, 20) });
    }
    for (const d of [alice, bob]) {
        const errs = await appErrors(d);
        check(`${d.label}: no app errors or exceptions`, errs.length === 0, errs.slice(0, 3));
    }
} catch (e) {
    check('threw', false, e.stack ?? String(e));
} finally {
    await net.stop();
}
done();
