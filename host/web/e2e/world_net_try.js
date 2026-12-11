// The world between two people, over a real keeper and relay
// (docs/world.md M3, M4 presence, M6): Alice gives a page a spot and
// opens its eye; Bob walks the same street and finds her poster through
// the `spot:<geohash>` cells, opens it by roster; Alice raises a
// building and Bob's copy of the town rebuilds from the `edit:<cell>`
// object; and each sees the other as a figure through `walk:<cell>`.
// r[verify spot.index.geohash] r[verify spot.near] r[verify spot.index.truth]
// r[verify spot.edit.share] r[verify spot.world.presence]
//
//     node e2e/world_net_try.js
import { startNet } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const until = (d, expr, label, timeout = 60000) => d.waitFor(expr, { timeout, label });
const state = (d) => d.eval(`__lit.worldMode && __lit.worldMode.state()`, true);
// Sayulita, a quiet corner: both arrive on the same street facing the same way
const LAT = 20.8698, LON = -105.4409;

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    await A.eval(`__lit.network().create('alice')`, true);
    await B.eval(`__lit.network().create('bob')`, true);
    for (const d of [A, B]) await until(d, `__lit.channels && __lit.channels.live`, 'speaks channel objects');
    const [pa, pb] = await Promise.all([A, B].map((d) => d.eval(`__lit.network().person`)));
    ok('two persons on the net', !!pa && !!pb && pa !== pb);

    // Alice: a page with its eye open, then into the world with it in hand
    await A.openPage('beacon');
    await A.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn beacon() { 1 }'); __lit.syncCards()`, true);
    await A.eval(`__lit.network().access('read')`, true);
    const local = await A.eval('__lit.doc.id');
    await until(A, `!!__lit.network().rosterOf(${js(local)})`, 'beacon gets a roster');
    const roster = await A.eval(`__lit.network().rosterOf(${js(local)})`);
    await A.eval(`location.hash = '#/@${LAT},${LON}?place=beacon'`, true);
    await until(A, `__lit.worldMode && !__lit.worldMode.state().frozen`, 'alice on the ground', 150000);
    await until(A, `__lit.worldMode.state().posing === 'beacon'`, 'beacon in hand', 30000);
    await A.eval(`__lit.worldMode.look(0, -12)`, true);
    await new Promise((r) => setTimeout(r, 500));
    const placed = await A.eval(`__lit.worldMode.commit()`, true);
    ok('alice set beacon down', placed && placed.page === 'beacon', js(placed));

    // Bob walks the same street and hears the poster through the cells
    await B.eval(`location.hash = '#/@${LAT},${LON}'`, true);
    await until(B, `__lit.worldMode && !__lit.worldMode.state().frozen`, 'bob on the ground', 150000);
    await until(B, `__lit.worldMode.state().posters.some((p) => !p.mine && p.page === 'beacon')`, "bob hears alice's beacon", 60000);
    const heard = await B.eval(`__lit.worldMode.state().posters.find((p) => !p.mine && p.page === 'beacon')`, true);
    ok("bob sees alice's poster, hers not his", heard && heard.mine === false && heard.owner === 'alice', js(heard));
    ok('…standing where she put it', heard && Math.abs(heard.spot.lat - placed.spot.lat) < 1e-6 && Math.abs(heard.spot.lon - placed.spot.lon) < 1e-6);

    // presence: each is a figure to the other
    await until(B, `__lit.worldMode.state().walkers.some((w) => w.person === ${js(pa)})`, 'bob sees alice walking', 60000);
    await until(A, `__lit.worldMode.state().walkers.some((w) => w.person === ${js(pb)})`, 'alice sees bob walking', 60000);
    ok('both see each other as walkers', true);
    ok('…and as figures in the scene', (await state(B)).figures >= 1);

    // the town is a draft: alice raises a building, bob's copy rebuilds
    const bld = await A.eval(`(async () => { for (const yaw of [0, 60, 120, 180, 240, 300]) { __lit.worldMode.look(yaw, 4); await new Promise((r) => setTimeout(r, 120)); const b = __lit.worldMode.building(); if (b) return { ...b, yaw }; } return null; })()`, true);
    ok('a building near alice', !!bld, js(bld));
    if (bld) {
        await A.eval(`__lit.worldMode.edit('select'); __lit.worldMode.edit('height', ${(bld.h + 15).toFixed(1)}); __lit.worldMode.edit('done')`, true);
        await until(B, `__lit.worldMode.state().heardEdits >= 1`, "bob hears alice's edit", 60000);
        ok("bob's town heard the edit", true);
        // bob looks the same way from the same street: the same building, taller
        await B.eval(`__lit.worldMode.look(${bld.yaw}, 4)`, true);
        const seen = await B.eval(`new Promise((r) => setTimeout(() => r(__lit.worldMode.building()), 1500))`, true);
        ok('…and the building stands taller for him', seen && seen.key === bld.key && Math.abs(seen.h - (bld.h + 15)) < 0.01, js(seen));
    }

    // bob opens the poster: by roster, as a visitor of alice's page
    const yaw = placed.spot.yaw ?? 0;
    const k = Math.cos((placed.spot.lat * Math.PI) / 180);
    const inFront = { lat: placed.spot.lat + (2.5 * Math.cos((yaw * Math.PI) / 180)) / 111320, lon: placed.spot.lon + (2.5 * Math.sin((yaw * Math.PI) / 180)) / (111320 * k) };
    // the poster stands on the ground (centre ~0.4 m up): from 2.5 m, look down at it
    await B.eval(`__lit.worldMode.tp(${inFront.lat}, ${inFront.lon}, 0, true); __lit.worldMode.look(${(yaw + 180) % 360}, -28)`, true);
    await B.eval(`document.querySelector('.worldmode').focus()`, true);
    await new Promise((r) => setTimeout(r, 800));
    await B.key('e');
    await until(B, `!__lit.worldMode`, "e leaves the world for alice's page", 30000);
    await until(B, `__lit.cards.some((c) => c.text && c.text.includes('fn beacon() { 1 }'))`, "bob reads alice's beacon", 90000);
    ok("bob opened alice's page from its poster", true);
    ok('…back on a page URL', !(await B.eval(`location.hash.startsWith('#/@')`)), await B.eval(`location.hash`));
} catch (e) {
    results.push(`FAIL threw — ${e?.stack ?? e}`);
} finally {
    console.log(results.join('\n'));
    await net.stop().catch(() => {});
}
process.exit(results.every((r) => r.startsWith('ok')) ? 0 : 1);
