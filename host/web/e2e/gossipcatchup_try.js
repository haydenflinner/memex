// Peer-assisted sealed-envelope catch-up evidence
// (docs/devlog/gossipcatchup-2026-12-03.md): real browsers, a real
// keeper, no mocked sync channel.
//
// A writes a multi-chunk, multi-part sealed history. B catches up with gossip
// disabled (the keeper-only control). C then catches the same history
// while A and B are online as cache peers. The comparison is wall time,
// ciphertext bytes the keeper served the joiner, and confirmed peer
// ciphertext beside it.
//
//     node e2e/gossipcatchup_try.js
// r[verify sync.gossip.keeper-authority]
// r[verify sync.gossip.sealed-cache]
//
// Needs the keeper debug build and current wasm packages, as network_try.
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { createConnection } from 'node:net';
import { join } from 'node:path';

// Catch-up convergence is document state, not GPU paint. The shell
// browser and reduced DOM keep three concurrent browsers small enough
// for this lane's evidence machine.
process.env.LITERATE_E2E_SHELL ??= '1';

const relay = await startRelay();
const httpPort = await freePort();
const keeper = await startKeeper(relay.url, { http: `127.0.0.1:${httpPort}` });
process.env.LIT_DEV_KEEPER_HTTP = `http://127.0.0.1:${httpPort}`;
console.log(`[gossip] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
// Encoded sealed chunk bytes the keeper has emitted since boot. The
// counter lives in the keeper itself (`admin stats`), so re-serves a
// rejected or superseded claim still count as keeper egress.
const keeperStats = () =>
    new Promise((res, rej) => {
        const sock = createConnection(join(keeper.dir, 'admin.sock'));
        let out = '';
        sock.on('data', (d) => (out += d));
        sock.on('error', rej);
        sock.on('close', () => {
            try {
                res(JSON.parse(out.trim().split('\n').at(-1)));
            } catch {
                rej(new Error(`bad keeper stats answer: ${out.slice(-200)}`));
            }
        });
        sock.on('connect', () => sock.end(JSON.stringify({ cmd: { op: 'stats' } }) + '\n'));
    });
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const browsers = [];
const launch = async (label) => {
    const b = await Driver.launch();
    browsers.push(b);
    b.label = label;
    return b;
};
const net = (expr) => `__lit.network()${expr}`;
const connected = (b) => b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked` });
const lastMarker = 'catchup-last';
const cardOn = (b, text, timeout = 180000) =>
    b.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify(text)}))`, { timeout, label: `${b.label}: ${text}` });
const addBigCard = (b, i) =>
    b.eval(`__lit.doc.addCard(40, ${40000 + i * 120}, 400, 'audio', 'bulk' + String.fromCharCode(10) + 'x'.repeat(800000) + ${JSON.stringify('-mark-')} + ${i})`, true, 120000);
const gossip = (b) => b.eval(`JSON.parse(JSON.stringify(__lit.net().gossip))`);
const resetGossip = async (b) => {
    await b.eval(`__lit.net().gossipReset()`);
};
// rosterMlsAdd consumes one transparency-bound key package for the
// invitee. Publish B/C's packages exactly as the MLS roster evidence does;
// the UI share wrapper otherwise swallows this failure into status text.
const publishMlsPackage = (b, name) =>
    b.eval(`(async () => {
        const wk = await __lit.mod('webkey');
        await wk.ensureWebKey();
        await wk.publishWebKey(__lit.channels, __lit.network().hub, ${JSON.stringify(name)});
        const mls = await __lit.mod('mls');
        window.mc = await mls.newMlsClient(__lit.network().person + ':' + ${JSON.stringify(name)} + '-browser');
        await mls.publishMlsKeyPackage(__lit.network().hub, ${JSON.stringify(name)}, window.mc.keyPackage());
    })()`, true, 60000);
// Open the roster's deterministic library mirror directly. Share grants
// are still real roster ops, but inbox filing is not under test here.
const openShared = async (b, roster) => {
    const entry = `library-${keeper.id.slice(0, 12)}-${roster}`;
    await b.eval(`__lit.openPageId(${JSON.stringify(entry)})`, true, 180000);
};
const settleWrites = async (b) => {
    let last = -1;
    let same = 0;
    for (let i = 0; i < 90; i++) {
        const g = await gossip(b);
        const n = g.keeperBytes ?? 0;
        if (n > 0 && n === last) {
            same++;
            if (same >= 3) return g;
        } else same = 0;
        last = n;
        await new Promise((r) => setTimeout(r, 700));
    }
    throw new Error('writes never settled at the keeper');
};

try {
    const A = await launch('A');
    const B = await launch('B');
    const C = await launch('C');
    for (const b of [A, B, C]) await b.boot(url);
    for (const b of [A, B, C]) await connected(b);

    await A.eval(net(`.create('alice')`), true);
    ok('A becomes a person', !!(await A.eval(net('.person'))));
    ok('A claims @alice', (await A.eval(net(`.claim('alice')`), true)) === null);
    await B.eval(net(`.create('bob')`), true);
    ok('B claims @bob', (await B.eval(net(`.claim('bob')`), true)) === null);
    await C.eval(net(`.create('carol')`), true);
    ok('C claims @carol', (await C.eval(net(`.claim('carol')`), true)) === null);
    for (const b of [A, B, C]) await b.waitFor(`__lit.channels && __lit.channels.live`, { timeout: 60000, label: `${b.label}: channels` });
    await publishMlsPackage(B, 'bob');
    await publishMlsPackage(C, 'carol');

    await A.openPage('garden');
    await A.waitFor(`!!__lit.doc`, { timeout: 30000, label: 'garden open' });
    for (let g = 0; g < 16; g += 4) {
        for (let i = g; i < g + 4; i++) await addBigCard(A, i);
        await A.eval(`__lit.syncCards()`, true, 120000);
    }
    await A.eval(`__lit.doc.addCard(40, 1400, 400, 'code', ${JSON.stringify(lastMarker)}); __lit.syncCards()`, true, 120000);
    const seeded = await settleWrites(A);
    ok('A wrote a multi-chunk sealed history', (seeded.keeperBytes ?? 0) > 11_000_000, JSON.stringify(seeded));
    const beforeOnly = await keeperStats();
    const gardenA = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${net(`.rosterOf(${JSON.stringify(gardenA)})`)}`, { timeout: 60000, label: 'garden roster' });
    const garden = await A.eval(net(`.rosterOf(${JSON.stringify(gardenA)})`));
    for (const b of [A, B, C]) await b.eval(`window.__garden = ${JSON.stringify(garden)}`);

    // Put the three bodies on one tiny warm-up page first. This is not a
    // gossip shortcut: it only removes one-time live-link setup from the
    // cold measurement, the multi-peer situation a real collaborating
    // group is usually in. The garden itself stays unopened on B/C.
    await A.openPage('warmgossip');
    await A.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'warm-live'); __lit.syncCards()`, true);
    const warmLocal = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${net(`.rosterOf(${JSON.stringify(warmLocal)})`)}`, { timeout: 30000, label: 'warm roster' });
    const warmRoster = await A.eval(net(`.rosterOf(${JSON.stringify(warmLocal)})`));
    await publishMlsPackage(B, 'bob');
    await publishMlsPackage(C, 'carol');
    await A.eval(net(`.shareDirect('@bob', 'write')`), true);
    await A.eval(net(`.shareDirect('@carol', 'write')`), true);
    for (const b of [B, C]) { await b.eval(`__lit.network().hub.roster(${JSON.stringify(warmRoster)})`, true); await b.waitFor(`__lit.network().hub.role(${JSON.stringify(warmRoster)}, __lit.network().hub.person) === 'write'`, { timeout: 30000, label: `${b.label}: warm write role` }); }
    await openShared(B, warmRoster);
    await openShared(C, warmRoster);
    await cardOn(B, 'warm-live', 60000);
    await cardOn(C, 'warm-live', 60000);
    for (const b of [A, B, C]) await b.waitFor(`[...__lit.network().hub.live.values()].filter((lv) => lv.person && lv.link.alive).length >= 2`, { timeout: 30000, label: `${b.label}: warm full live mesh` });
    await A.openPage('garden');

    await publishMlsPackage(B, 'bob');
    await publishMlsPackage(C, 'carol');
    await A.eval(net(`.shareDirect('@bob', 'write')`), true);
    await A.eval(net(`.shareDirect('@carol', 'write')`), true);
    for (const b of [B, C]) { await b.eval(`__lit.network().hub.roster(${JSON.stringify(garden)})`, true); await b.waitFor(`__lit.network().hub.role(${JSON.stringify(garden)}, __lit.network().hub.person) === 'write'`, { timeout: 30000, label: `${b.label}: garden write role` }); }
    const people = {
        A: await A.eval(net('.person')),
        B: await B.eval(net('.person')),
        C: await C.eval(net('.person')),
    };
    for (const b of [A, B, C]) await b.waitFor(`${JSON.stringify(Object.values(people))}.every((p) => !!__lit.network().hub.role(${JSON.stringify(garden)}, p))`, { timeout: 30000, label: `${b.label}: garden roster visible for every peer` });

    // Keeper-only control: B deliberately refuses peer assist before it
    // opens the page. A stays online, so this is not a no-network control.
    await B.eval(`__lit.net().gossipOff(true); __lit.net().gossipReset()`);
    let t0 = Date.now();
    await openShared(B, garden);
    await cardOn(B, lastMarker);
    const keeperOnlyMs = Date.now() - t0;
    const bG = await gossip(B);
    ok('keeper-only catch-up converges', true);
    console.log(`[measure] keeper-only ${keeperOnlyMs}ms ${JSON.stringify(bG)}`);
    await B.eval(`__lit.net().gossipOff(false)`);

    // A and B both hold the confirmed ciphertext now. Reset counters and
    // measure C's cold catch-up with both cache peers available. Wrap each
    // serving keyring too: the gossip serving path must move ciphertext
    // without one decrypt call. (Other envelope traffic would count too;
    // this scenario writes nothing during the measured catch-up.)
    for (const b of [A, B]) await b.eval(`(() => {
        const h = __lit.network().hub;
        window.__gossipOpenCalls = 0;
        const open = h.kr.open.bind(h.kr);
        h.kr.open = (...args) => {
            window.__gossipOpenCalls++;
            return open(...args);
        };
        window.__gossipServeOpenCalls = 0;
        const serve = h.serveGossipWant.bind(h);
        h.serveGossipWant = (...args) => {
            const before = window.__gossipOpenCalls;
            serve(...args);
            if (window.__gossipOpenCalls !== before) window.__gossipServeOpenCalls++;
        };
    })()`);
    for (const b of [A, B, C]) await resetGossip(b);
    const beforeAssist = await keeperStats();
    t0 = Date.now();
    await openShared(C, garden);
    await cardOn(C, lastMarker);
    const assistedMs = Date.now() - t0;
    const afterAssist = await keeperStats();
    const onlyKeeperEgress = (beforeAssist.sealed_chunk_out_bytes ?? 0) - (beforeOnly.sealed_chunk_out_bytes ?? 0);
    const assistedKeeperEgress = (afterAssist.sealed_chunk_out_bytes ?? 0) - (beforeAssist.sealed_chunk_out_bytes ?? 0);
    const cG = await gossip(C);
    const aServe = await gossip(A);
    const bServe = await gossip(B);
    ok('peer-assisted catch-up converges', true);
    console.log(`[measure] peer-assisted ${assistedMs}ms keeperEgress=${assistedKeeperEgress}B (control ${onlyKeeperEgress}B) joiner=${JSON.stringify(cG)} A=${JSON.stringify(aServe)} B=${JSON.stringify(bServe)}`);

    ok('peer ciphertext was confirmed by the keeper', (cG.confirmedEnvs ?? 0) > 0, JSON.stringify(cG));
    ok('the keeper shipped less ciphertext with peer assist', assistedKeeperEgress < onlyKeeperEgress, `keeper-only ${onlyKeeperEgress}B vs assisted ${assistedKeeperEgress}B (client-accepted ${bG.keeperBytes}/${cG.keeperBytes})`);
    ok('cache peers served ciphertext', ((aServe.servedEnvs ?? 0) + (bServe.servedEnvs ?? 0)) > 0, `A ${aServe.servedEnvs}, B ${bServe.servedEnvs}`);
    const openCalls = (await A.eval('window.__gossipServeOpenCalls')) + (await B.eval('window.__gossipServeOpenCalls'));
    const allOpens = (await A.eval('window.__gossipOpenCalls')) + (await B.eval('window.__gossipOpenCalls'));
    ok('serving peers never decrypted what they served', openCalls === 0, `serve-opens ${openCalls}, all keyring opens in the window ${allOpens}`);
    console.log(`[measure] wall-clock comparison: peer-assisted ${assistedMs}ms vs keeper-only ${keeperOnlyMs}ms (loopback; not a pass/fail gate)`);

    const aCards = await A.eval(`__lit.cards.length`);
    const cCards = await C.eval(`__lit.cards.length`);
    ok('the converged copies hold the same card count', aCards === cCards && aCards >= 17, `${aCards} vs ${cCards}`);

    // Negative control on a small page: feed C valid ciphertext in the
    // wrong order through the real gossip answer path. The keeper hash
    // must reject it. This direct injection pairs the answer with a real
    // in-flight request key, so the negative result does not depend on
    // whether a small keeper serve finishes before live discovery.
    await A.eval(`__lit.openPage('smallgossip')`, true, 120000);
    await A.waitForPage('smallgossip', { timeout: 60000 });
    await A.eval(`(async () => { __lit.doc.addCard(40, 40, 400, 'code', 'neg-zero' + String.fromCharCode(10) + 'x'.repeat(1000)); __lit.doc.dirty(); __lit.syncCards(); await __lit.network().flush() })()`, true, 120000);
    await new Promise((r) => setTimeout(r, 1200));
    const smallLocal = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${net(`.rosterOf(${JSON.stringify(smallLocal)})`)}`, { timeout: 30000, label: 'small roster' });
    const smallRoster = await A.eval(net(`.rosterOf(${JSON.stringify(smallLocal)})`));
    const smallWrites = await A.eval(`(async () => {
        const out = [];
        for (let i = 1; i <= 5; i++) {
            const c0 = __lit.network().hub.gossipCache.get(${JSON.stringify(smallRoster)});
            if ((c0?.envs.size ?? 0) >= 2) break;
            __lit.doc.addCard(40, 40 + i * 50, 400, 'code', 'neg-small-' + i);
            __lit.doc.dirty();
            __lit.syncCards();
            await __lit.network().flush();
            const c = __lit.network().hub.gossipCache.get(${JSON.stringify(smallRoster)});
            out.push({ i, n: c?.envs.size ?? 0, pos: c ? [...c.envs.keys()] : [] });
        }
        return JSON.stringify(out);
    })()`, true, 120000);
    console.log(`[gossip] small-write positions ${smallWrites}`);
    // Key packages are one-use directory entries: publish a second pair
    // for the small negative-control share.
    await publishMlsPackage(B, 'bob');
    await publishMlsPackage(C, 'carol');
    await A.eval(net(`.shareDirect('@bob', 'write')`), true);
    await A.eval(net(`.shareDirect('@carol', 'write')`), true);
    for (const b of [B, C]) { await b.eval(`__lit.network().hub.roster(${JSON.stringify(smallRoster)})`, true); await b.waitFor(`__lit.network().hub.role(${JSON.stringify(smallRoster)}, __lit.network().hub.person) === 'write'`, { timeout: 30000, label: `${b.label}: small write role` }); }
    await openShared(B, smallRoster);
    await cardOn(B, 'neg-zero', 60000);
    await A.eval(`(async () => { __lit.doc.addCard(40, 140, 400, 'code', 'neg-last'); __lit.doc.dirty(); __lit.syncCards(); await __lit.network().flush() })()`, true, 120000);
    await cardOn(B, 'neg-last', 60000);
    // Inject into the roster binding B really mounted: that is the copy
    // whose ciphertext the control reorders.
    const smallCacheKey = await B.eval(net('.rosterOf(__lit.doc.id)'));
    const inj = await B.eval(`(() => {
        const h = __lit.network().hub;
        const c = h.gossipCache.get(${JSON.stringify(smallCacheKey)});
        const enc = (u) => {
            let x = '';
            for (let i = 0; i < u.length; i += 32768) x += String.fromCharCode(...u.subarray(i, i + 32768));
            return btoa(x);
        };
        const envs = c ? [...c.envs.entries()].sort((a, b) => a[0] - b[0]).map(([, e]) => enc(e)) : [];
        return {
            gen: c?.gen ?? 0,
            envs,
            dev: __lit.net().id,
            caches: [...h.gossipCache.entries()].map(([key, x]) => ({
                key,
                match: key === ${JSON.stringify(smallCacheKey)},
                gen: x.gen,
                n: x.envs.size,
                bytes: x.bytes,
                positions: [...x.envs.keys()].slice(0, 12),
            })),
        };
    })()`);
    ok('the negative-control peer cache holds ordered ciphertext', inj.envs.length >= 2, `len ${inj.envs.length}, smallRoster ${smallRoster}, cacheKey ${smallCacheKey}, caches ${JSON.stringify(inj.caches)}`);
    for (const b of [A, B, C]) await resetGossip(b);
    // Keep the small page keeper-only in the live mesh: the injected
    // reordered answer is then the only peer answer C can see.
    for (const b of [A, B]) await b.eval(`__lit.net().gossipOff(true)`);
    await openShared(C, smallCacheKey);
    const reordered = [inj.envs[1], inj.envs[0], ...inj.envs.slice(2)];
    await C.eval(`(async () => {
        const h = __lit.network().hub;
        const page = ${JSON.stringify(smallCacheKey)};
        const dev = ${JSON.stringify(inj.dev)};
        const gen = ${JSON.stringify(inj.gen)};
        const key = page + '|' + gen + '|0';
        h.gossipInflight.set(key, Date.now());
        await h.confirmGossipSpan(dev, page, gen, 0, ${JSON.stringify(reordered)});
    })()`, true);
    await cardOn(C, 'neg-last', 60000);
    const neg = await gossip(C);
    console.log(`[measure] reordered-peer control ${JSON.stringify(neg)}`);
    ok('a reordering peer was rejected', (neg.rejected ?? 0) > 0, JSON.stringify(neg));
    ok('no reordered span became authoritative', (neg.confirmedEnvs ?? 0) === 0 && (neg.adopted ?? 0) === 0, JSON.stringify(neg));
    ok('the keeper still completed the negative-control catch-up', (neg.keeperBytes ?? 0) > 0, JSON.stringify(neg));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            console.log(`[${b.label}] ` + (await b.eval(`JSON.stringify({ person: __lit.network().person, page: __lit.doc?.id, cards: __lit.cards.length, gossip: __lit.net().gossip, debug: __lit.network().debug(), status: __lit.status })`)));
            for (const l of (b.consoleErrors ?? []).slice(-8)) console.log(`[${b.label}] ! ${l}`);
        } catch (e) {
            console.log(`[${b.label}] dump failed: ${e}`);
        }
    }
    console.log('[keeper] ' + keeper.log().slice(-3000));
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
