// Browser-to-browser MLS through a real keeper: three browsers publish
// transparency-bound key packages, commits are admitted to the keeper's
// ordered per-group handshake log, a concurrent same-epoch fork loses, and
// application ciphertexts round-trip without plaintext in keeper storage.
// r[verify mls.group-protocol] r[verify mls.broadcast] r[verify mls.device-per-member]
// r[verify mls.delivery-order] r[verify mls.auth-service]
//
//     node e2e/mls_group_try.js
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const httpPort = await freePort();
const keeper = await startKeeper(relay.url, { http: `127.0.0.1:${httpPort}` });
process.env.LIT_DEV_KEEPER_HTTP = `http://127.0.0.1:${httpPort}`;
const { base, close } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const browsers = [];
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
let A, B, C;

const sql = (query) => execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), query], { encoding: 'utf8' });
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });

async function bootPerson(d, name) {
    await d.boot(url);
    await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    await d.eval(`__lit.network().create(${js(name)})`, true);
    const err = await d.eval(`__lit.network().claim(${js(name)})`, true);
    if (err) throw new Error(`claim ${name}: ${err}`);
    await until(d, `__lit.channels && __lit.channels.live`, 'speaks channel objects', 60000);
    return d.eval(`__lit.network().person`, true);
}

async function mlsPerson(d, name) {
    return d.eval(
        `(async () => {
            const wk = await __lit.mod('webkey');
            window.wk = wk;
            await wk.ensureWebKey();
            await wk.publishWebKey(__lit.channels, __lit.network().hub, ${js(name)});
            const mls = await __lit.mod('mls');
            window.mls = mls;
            window.mc = await mls.newMlsClient(__lit.network().person + ':' + ${js(name)});
            const kp = window.mc.keyPackage();
            const binding = await mls.publishMlsKeyPackage(__lit.network().hub, ${js(name)}, kp);
            return { api: mls.mlsApiVersion(), kpLen: kp.length, binding, person: __lit.network().person };
        })()`,
        true,
        60000,
    );
}

async function addVerified(d, memberPerson, memberName, notifyPeople = []) {
    return d.eval(
        `(async () => {
            const mls = window.mls;
            const hub = __lit.network().hub;
            const gid = window.groupId;
            const pkg = await mls.fetchVerifiedMlsKeyPackage(__lit.channels, hub, ${js(memberPerson)});
            if (!pkg) throw new Error('member key package missing');
            const out = JSON.parse(window.mc.addMember(gid, pkg));
            const commit = mls.b64ToBytes(out.commit);
            let accept;
            try {
                accept = await mls.publishMlsHandshake(window.mc, __lit.network().person, gid, commit);
            } catch (e) {
                mls.clearPendingMlsCommit(window.mc, gid);
                throw e;
            }
            mls.acceptOwnMlsCommit(window.mc, gid, accept);
            const welcome = mls.b64ToBytes(out.welcome);
            const empty = new Uint8Array();
            for (const p of ${js(notifyPeople)}) await mls.sendMlsMessage(hub, p, 'hs', gid, empty, accept.seq);
            await mls.sendMlsMessage(hub, ${js(memberPerson)}, 'welcome', gid, welcome, accept.seq);
            return { seq: accept.seq, epoch: accept.epoch, hash: accept.hash, welcome: welcome.length, member: ${js(memberName)} };
        })()`,
        true,
        60000,
    );
}

try {
    [A, B, C] = await Promise.all([Driver.launch(), Driver.launch(), Driver.launch()]);
    browsers.push(A, B, C);
    const ids = {};
    for (const [d, name] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) ids[name] = await bootPerson(d, name);
    ok('three browsers became people', ['alice', 'bob', 'carol'].every((n) => /^[0-9a-f]{64}$/.test(ids[n])));

    const booted = [];
    for (const [d, name] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) booted.push(await mlsPerson(d, name));
    ok(
        'three browsers publish signed transparency-bound key packages',
        booted.every((b) => b.api.includes('openmls/0.9.2') && b.kpLen > 100 && b.binding?.kind === 'lit.mls-keypackage-binding' && b.binding.sig),
        js(booted).slice(0, 500),
    );

    const gid = await A.eval(
        `(async () => {
            window.groupId = window.mc.createGroup();
            return window.mls.bytesToB64(window.groupId);
        })()`,
        true,
    );
    ok('alice creates an MLS group', typeof gid === 'string' && gid.length > 10, String(gid));

    const addBob = await addVerified(A, ids.bob, 'bob');
    ok('alice adds bob through an authenticated package and ordered commit', addBob?.seq === 1 && addBob?.epoch === 0, js(addBob));
    await until(B, `window.mc.hasGroup(window.mls.b64ToBytes(${js(gid)}))`, 'bob joins from the welcome', 60000);
    ok('bob joins after the commit is sequenced', true);

    const first = `alice to the ordered MLS group — ${Date.now()} — keeper must not see this`;
    await A.eval(
        `(async () => {
            const ct = window.mc.encryptApplication(window.groupId, new TextEncoder().encode(${js(first)}));
            await window.mls.sendMlsMessage(__lit.network().hub, ${js(ids.bob)}, 'app', window.groupId, ct);
        })()`,
        true,
        60000,
    );
    await until(B, `window.mls.mlsInbox().some((m) => m.text === ${js(first)})`, 'bob decrypts alice', 60000);
    ok('bob reads alice through the keeper round-trip', true);

    const addCarol = await addVerified(A, ids.carol, 'carol', [ids.bob]);
    ok('alice adds carol and sequences the epoch-two commit', addCarol?.seq === 2 && addCarol?.epoch === 1, js(addCarol));
    await until(B, `Number(window.mc.epoch(window.mls.b64ToBytes(${js(gid)}))) === 2`, 'bob reaches epoch two through the log', 60000);
    await until(C, `window.mc.hasGroup(window.mls.b64ToBytes(${js(gid)}))`, 'carol joins from the welcome', 60000);
    ok('all three members reach epoch two in log order', true);

    const second = `carol to alice and bob — ${Date.now()} — one ciphertext`;
    const sent2 = await C.eval(
        `(async () => {
            const gid = window.mls.b64ToBytes(${js(gid)});
            const ct = window.mc.encryptApplication(gid, new TextEncoder().encode(${js(second)}));
            const body = window.mls.bytesToB64(ct);
            await window.mls.sendMlsMessage(__lit.network().hub, ${js(ids.alice)}, 'app', gid, ct);
            await window.mls.sendMlsMessage(__lit.network().hub, ${js(ids.bob)}, 'app', gid, ct);
            return { body, len: ct.length };
        })()`,
        true,
        60000,
    );
    await until(A, `window.mls.mlsInbox().some((m) => m.text === ${js(second)})`, 'alice decrypts carol', 60000);
    await until(B, `window.mls.mlsInbox().some((m) => m.text === ${js(second)})`, 'bob decrypts carol', 60000);
    ok('one carol ciphertext reaches both other group members', !!sent2?.body);

    // Prepare two real, mutually forking commits at epoch 2. Neither author
    // merges before the keeper chooses; exactly one upload can win.
    for (const [d, label] of [[A, 'dave'], [B, 'eve']]) {
        const prep = await d.eval(
            `(async () => {
                const gid = window.mls.b64ToBytes(${js(gid)});
                window.raceClient = await window.mls.newMlsClient(__lit.network().person + ':' + ${js(label)});
                window.racePkg = window.raceClient.keyPackage();
                window.raceAdd = JSON.parse(window.mc.addMember(gid, window.racePkg));
                return { epoch: Number(window.mc.epoch(gid)) };
            })()`,
            true,
            60000,
        );
        ok(`${label} fork commit is prepared at epoch two`, prep?.epoch === 2, js(prep));
    }
    const raceEval = `(async () => {
        const mls = window.mls;
        const gid = mls.b64ToBytes(${js(gid)});
        const commit = mls.b64ToBytes(window.raceAdd.commit);
        let accept;
        try {
            accept = await mls.publishMlsHandshake(window.mc, __lit.network().person, gid, commit);
        } catch (e) {
            mls.clearPendingMlsCommit(window.mc, gid);
            return { ok: false, error: e instanceof Error ? e.message : String(e) };
        }
        mls.acceptOwnMlsCommit(window.mc, gid, accept);
        return { ok: true, seq: accept.seq, epoch: accept.epoch, hash: accept.hash };
    })()`;
    const [ra, rb] = await Promise.all([A.eval(raceEval, true, 60000), B.eval(raceEval, true, 60000)]);
    const winners = [ra, rb].filter((r) => r?.ok);
    const losers = [ra, rb].filter((r) => r && !r.ok);
    ok('concurrent same-epoch commits have exactly one winner', winners.length === 1 && losers.length === 1, js({ ra, rb }));
    ok('the forked commit is rejected for not extending the current epoch', losers[0]?.error?.includes('does not extend current epoch'), losers[0]?.error ?? '');

    const winnerBrowser = ra?.ok ? A : B;
    const winnerName = ra?.ok ? 'alice' : 'bob';
    const otherPeople = [ids.alice, ids.bob, ids.carol].filter((p) => p !== ids[winnerName]);
    await winnerBrowser.eval(
        `(async () => {
            const gid = window.mls.b64ToBytes(${js(gid)});
            for (const p of ${js(otherPeople)}) await window.mls.sendMlsMessage(__lit.network().hub, p, 'hs', gid, new Uint8Array(), 3);
        })()`,
        true,
        60000,
    );
    for (const [d, name] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) {
        await until(d, `Number(window.mc.epoch(window.mls.b64ToBytes(${js(gid)}))) === 3`, `${name} reaches epoch three`, 60000);
    }
    const cursors = await Promise.all([A, B, C].map((d) => d.eval(`window.mls.mlsHandshakeCursor(window.mc, window.mls.b64ToBytes(${js(gid)}))`, true)));
    ok('every member consumes the concurrent handshakes in the same total order', js(cursors) === js([3, 3, 3]), js(cursors));

    const third = `after the race — ${Date.now()} — still end-to-end`;
    await A.eval(
        `(async () => {
            const gid = window.mls.b64ToBytes(${js(gid)});
            const ct = window.mc.encryptApplication(gid, new TextEncoder().encode(${js(third)}));
            await window.mls.sendMlsMessage(__lit.network().hub, ${js(ids.bob)}, 'app', gid, ct);
            await window.mls.sendMlsMessage(__lit.network().hub, ${js(ids.carol)}, 'app', gid, ct);
        })()`,
        true,
        60000,
    );
    await until(B, `window.mls.mlsInbox().some((m) => m.text === ${js(third)})`, 'bob decrypts post-race alice', 60000);
    await until(C, `window.mls.mlsInbox().some((m) => m.text === ${js(third)})`, 'carol decrypts post-race alice', 60000);
    ok('the group still round-trips after fork resolution', true);

    const logRows = sql(`select coalesce(group_concat(x, '|'), '') from (select seq || ':' || epoch || ':' || kind as x from mls_handshakes order by seq)`).trim();
    const logCount = parseInt(sql(`select count(*) from mls_handshakes`).trim() || '0', 10);
    ok('keeper handshake rows are contiguous and epoch-extending', logRows === '1:0:commit|2:1:commit|3:2:commit' && logCount === 3, `${logRows} count=${logCount}`);
    const head = await fetch(`http://127.0.0.1:${httpPort}/__mls/handshakes`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ group: gid, since: 0 }),
    }).then((r) => r.json());
    ok('the public handshake endpoint serves the total order and head', head?.ok === true && head.rows?.length === 3 && head.rows.every((r, i) => r.seq === i + 1) && head.state?.epoch === 3 && head.state?.seq === 3, js(head?.state));

    const posts = sql(`select coalesce(group_concat(body, char(10)), '') from posts`);
    const hsBodies = sql(`select coalesce(group_concat(hex(body), char(10)), '') from mls_handshakes`);
    ok('keeper stores no plaintext from alice', !posts.includes(first) && !hsBodies.includes(Buffer.from(first, 'utf8').toString('hex').toUpperCase()));
    ok('keeper stores no plaintext from carol', !posts.includes(second) && !hsBodies.includes(Buffer.from(second, 'utf8').toString('hex').toUpperCase()));
    ok('keeper stores no plaintext after fork resolution', !posts.includes(third) && !hsBodies.includes(Buffer.from(third, 'utf8').toString('hex').toUpperCase()));
    ok('one carol ciphertext is visible on the keeper, not plaintext', posts.includes(sent2.body), sent2.body.slice(0, 80));

    // Negative control for the auth composition: a consumed package whose
    // binding signature is flipped must not verify, even though it is the real
    // keeper row and carries real transparency evidence.
    await C.eval(
        `(async () => {
            const kp = window.mc.keyPackage();
            await window.mls.publishMlsKeyPackage(__lit.network().hub, 'carol', kp);
        })()`,
        true,
        60000,
    );
    const tampered = await A.eval(
        `(async () => {
            const served = await window.mls.fetchMlsKeyPackage(${js(ids.carol)});
            if (!served) return 'missing';
            served.binding.sig = (served.binding.sig[0] === 'A' ? 'B' : 'A') + served.binding.sig.slice(1);
            try {
                await window.mls.verifyMlsKeyPackage(__lit.channels, __lit.network().hub, ${js(ids.carol)}, served);
                return 'accepted';
            } catch {
                return 'rejected';
            }
        })()`,
        true,
        60000,
    );
    ok('a tampered key-package binding is rejected', tampered === 'rejected', String(tampered));

    const keytransPayloads = sql(`select coalesce(group_concat(payload, char(10)), '') from keytrans`);
    ok('MLS key-package bindings are committed in the transparency log', (keytransPayloads.match(/lit\/mls-keypackage\/1/g) ?? []).length >= 4);
    const errors = await Promise.all([A, B, C].map((d) => d.eval(`window.mls.mlsErrors()`, true)));
    ok('no browser records an MLS processing error', errors.every((e) => !e || e.length === 0), js(errors).slice(0, 500));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 700));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        if (!d) continue;
        const st = await d.eval(`JSON.stringify({ status: __lit.status, person: __lit.network().person, inbox: window.mls?.mlsInbox?.(), errors: window.mls?.mlsErrors?.() })`, true).catch((x) => String(x));
        console.log(`  [${n}] ${String(st).slice(0, 1200)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 8)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
for (const d of browsers) await d.close().catch(() => {});
await close();
keeper.stop();
relay.stop();
const failed = results.some((r) => r.startsWith('FAIL'));
if (!failed) console.log('all green');
process.exit(failed ? 1 : 0);
