// Identity, encryption and venture bookkeeping end to end: three real
// browsers become people on a real keeper, publish WebCrypto public keys
// under their handles, and exchange a sealed message through the keeper
// inbox. The keeper's sqlite rows are inspected for the plaintext. Then
// a 70/20/10 venture order settles as signed jacks payments, and the
// ledger rows are read back per participant.
// r[verify webkey.roundtrip] r[verify venture.ledger-settlement]
// r[verify sec.suite] r[verify sec.suite.unknown] r[verify sec.suite.negotiate]
// r[verify sec.keys.transparency]
// r[verify sec.keys.transparency.compare]
// Two people also compare the key log the way a person does: each opens
// the account panel from the menu (Space, then the "keys" command) and
// reads the key log string on screen. The strings match, and each one is
// the public log's head at its count. Copy is pressed for real; the test
// reads the screen, never the clipboard (headless Chrome refuses reads).
//
//     node e2e/webkey_venture_try.js
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const token = `idpay-e2e-${Math.random().toString(36).slice(2)}`;
process.env.KEEPER_ADMIN_TOKEN = token;
const relay = await startRelay();
const httpPort = await freePort();
const keeper = await startKeeper(relay.url, { http: `127.0.0.1:${httpPort}` });
const { base, close } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const browsers = [];
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
let A, B, C;

const sql = (query) => execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), query], { encoding: 'utf8' });
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The account panel's key log row (PeoplePanel.svelte → WebKeyCard.svelte).
const LOG = `document.querySelector('.people .webkey code.compare')`;
const CMD_KEYS = `[...document.querySelectorAll('.cmdrow')].find((r) => r.textContent.includes('the key log to compare'))`;

/** Open the account panel the way a person does: Space opens the menu,
 *  type "key log", press the command. Resolves to the string on screen. */
async function readKeyLog(d, who) {
    if (!(await d.eval(`!!document.querySelector('.people')`, true))) {
        await d.key(' ');
        await until(d, `!!document.querySelector('.cmdmenu') && document.activeElement === document.querySelector('.cmdmenu input')`, `${who}: the menu is open`, 10000);
        await d.typeKeys('key log');
        await until(d, `!!(${CMD_KEYS})`, `${who}: the keys command is listed`, 10000);
        await d.clickQuery(CMD_KEYS);
        await until(d, `!!document.querySelector('.people .webkey')`, `${who}: the account panel shows the keys`, 15000);
    } else {
        // Already open: press "check again" and wait for the read to end
        // (the button is disabled while it runs).
        await d.clickQuery(`document.querySelector('.people .webkey .checklog')`);
    }
    await until(d, `!document.querySelector('.people .webkey .checklog')?.disabled`, `${who}: the key log read ended`, 30000);
    await until(d, `/^[0-9a-z]+:\\d+:[0-9a-f]{64}$/.test((${LOG})?.textContent?.trim() ?? '')`, `${who}: the key log string is on screen`, 30000);
    return d.eval(`(() => { const c = ${LOG}; const r = c.getBoundingClientRect(); return { text: c.textContent.trim(), w: r.width, h: r.height }; })()`, true);
}

async function bootPerson(d, name) {
    await d.boot(url);
    await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    await d.eval(`__lit.network().create(${js(name)})`, true);
    const err = await d.eval(`__lit.network().claim(${js(name)})`, true);
    if (err) throw new Error(`claim ${name}: ${err}`);
    await until(d, `__lit.channels && __lit.channels.live`, 'speaks channel objects', 60000);
    return d.eval(`__lit.network().person`, true);
}

try {
    [A, B, C] = await Promise.all([Driver.launch(), Driver.launch(), Driver.launch()]);
    browsers.push(A, B, C);
    // Chrome starts in parallel, but person creation is serialized enough
    // here that keeper rate limits and roster fetches stay easy to read.
    const ids = {};
    for (const [d, name] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) ids[name] = await bootPerson(d, name);
    const [pa2, pb2, pc2] = [ids.alice, ids.bob, ids.carol];
    ok('three browsers became people', [pa2, pb2, pc2].every((p) => /^[0-9a-f]{64}$/.test(p)));

    // Generate browser-held keys and publish only the public records.
    for (const [d, name] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) {
        const rec = await d.eval(
            `(async () => {
                const wk = await __lit.mod('webkey');
                window.wk = wk;
                await wk.ensureWebKey();
                const rec = await wk.publishWebKey(__lit.channels, __lit.network().hub, ${js(name)});
                const pair = await wk.loadWebKey();
                const pubs = await wk.publicWebKey(pair);
                return { rec, fp: await wk.webKeyFingerprint(__lit.network().person, pubs.signPub, pubs.agreePub) };
            })()`,
            true,
            60000,
        );
        ok(`${name} publishes public WebCrypto key under @${name}`, rec?.rec?.handle === name && Array.isArray(rec?.rec?.suites) && rec.rec.suites.length > 0 && !('privateKey' in (rec?.rec ?? {})), js(rec).slice(0, 180));
    }

    // A second publish is a new version of the same object id. The
    // resolver must accept the newest logged version, not merely any
    // version that appears somewhere in the chain.
    const repub = await B.eval(`(async () => await window.wk.publishWebKey(__lit.channels, __lit.network().hub, 'bob'))()`, true, 30000);
    ok('bob can publish a newer version of his key object', repub?.handle === 'bob' && typeof repub?.signPub === 'string', js(repub).slice(0, 180));

    // Discovery resolves the other person's record and the fingerprint
    // two parties can compare out of band.
    const resolved = await A.eval(
        `(async () => {
            const rec = await window.wk.resolveWebKey(__lit.channels, __lit.network().hub, 'bob');
            return { rec, fp: await window.wk.webKeyFingerprint(rec.person, rec.signPub, rec.agreePub) };
        })()`,
        true,
        60000,
    );
    ok('alice resolves bob’s published key record', resolved?.rec?.handle === 'bob' && typeof resolved?.fp === 'string' && resolved.fp.length >= 30, js(resolved).slice(0, 180));

    // The serving object is accounted for in the keeper's public chain;
    // the view string is the comparison primitive two clients can read
    // out of band. HTTP exposes the same audit evidence to anyone.
    const view = await A.eval(
        `(async () => await window.wk.webKeyLogView(__lit.network().hub))()`,
        true,
        60000,
    );
    ok('the key-transparency head verifies over the logged registrations', view?.entryCount >= 3 && typeof view?.head?.sig === 'string' && view?.compare?.includes(`:${view.entryCount}:`), js(view).slice(0, 220));
    const httpHead = await fetch(`http://127.0.0.1:${httpPort}/__keytrans/head`).then((r) => r.json());
    const httpTail = await fetch(`http://127.0.0.1:${httpPort}/__keytrans/log?since=0`).then((r) => r.json());
    ok('the public key-transparency endpoints serve head and tail', httpHead?.ok === true && httpTail?.ok === true && httpTail.entries?.length >= 3 && httpTail.entries.every((e) => e.seq && e.prev && e.payload && e.at && e.hash), js({ head: httpHead?.head?.seq, entries: httpTail?.entries?.length }));

    // ── the key log on screen: two people compare it. The log grows
    // whenever someone registers a key (an MLS key package enters it
    // too), so wait until the public head stops moving, then read both
    // screens. Equal counts must give equal strings. A later count only
    // means that a registration landed between the reads, so both read
    // again.
    const headNow = async () => (await fetch(`http://127.0.0.1:${httpPort}/__keytrans/head`).then((r) => r.json())).head;
    let quiet = await headNow();
    for (let i = 0; i < 20; i++) {
        await sleep(1000);
        const next = await headNow();
        if (next.seq === quiet.seq) break;
        quiet = next;
    }
    const countOf = (s) => Number(s.split(':')[1]);
    let seenA = await readKeyLog(A, 'alice');
    let seenB = await readKeyLog(B, 'bob');
    for (let i = 0; i < 3 && countOf(seenA.text) !== countOf(seenB.text); i++) {
        seenA = await readKeyLog(A, 'alice');
        seenB = await readKeyLog(B, 'bob');
    }
    ok('the key log string is on screen in both browsers', seenA.w > 50 && seenA.h > 8 && seenB.w > 50 && seenB.h > 8, js({ seenA, seenB }));
    ok('two people read the same key log string', seenA.text === seenB.text, js({ alice: seenA.text, bob: seenB.text }));
    const [shownKeeper, shownCount, shownChain] = seenA.text.split(':');
    const logEntries = [];
    for (let since = 0; ; ) {
        const page = await fetch(`http://127.0.0.1:${httpPort}/__keytrans/log?since=${since}`).then((r) => r.json());
        logEntries.push(...(page.entries ?? []));
        if (!page.more || !page.entries?.length) break;
        since = page.entries.at(-1).seq;
    }
    const pubHead = await headNow();
    const atCount = logEntries.find((e) => e.seq === Number(shownCount));
    ok(
        'the string on screen is the public log at its count',
        shownKeeper === pubHead?.keeper && atCount?.hash === shownChain,
        js({ shown: seenA.text, keeper: pubHead?.keeper, hashAtCount: atCount?.hash }),
    );
    // Copy, pressed for real. Headless Chrome may refuse the clipboard;
    // then the card selects the text for a copy by hand. Either way the
    // button answers on screen.
    await A.clickQuery(`document.querySelector('.people .webkey .copylog')`);
    const copyNote = await until(A, `document.querySelector('.people .webkey .copynote')?.textContent?.trim() || false`, 'alice: copy answered', 5000);
    ok('copy answers on screen', copyNote === 'copied' || copyNote === 'select it and copy', js(copyNote));

    const plaintext = `meet at the co-op door — ${Date.now()} — plaintext must never rest on the keeper`;
    const sent = await A.eval(
        `(async () => {
            const rec = await window.wk.resolveWebKey(__lit.channels, __lit.network().hub, 'bob');
            const pair = await window.wk.ensureWebKey();
            const both = [window.wk.WEBKEY_SUITE_ECDSA, window.wk.WEBKEY_SUITE_ED25519];
            const strongest = window.wk.negotiateWebKeySuite(both, both);
            const explicit = window.wk.negotiateWebKeySuite(both, both, window.wk.WEBKEY_SUITE_ECDSA);
            const env = await window.wk.sendWebKeyMessage(__lit.network().hub, pair, 'alice', rec, ${js(plaintext)});
            return { env, strongest, explicit, recSuites: rec.suites, iv: env.iv, ctLen: env.ct.length, sigLen: env.sig.length };
        })()`,
        true,
        60000,
    );
    ok('alice sends a signed ECDH/AES-GCM envelope', !!sent?.iv && sent.ctLen > 20 && sent.sigLen > 20, js({ iv: sent?.iv, ctLen: sent?.ctLen, sigLen: sent?.sigLen }));
    ok(
        'the key record and envelope negotiate a known suite',
        sent?.env?.suite?.startsWith('lit/suite/1/') && sent.recSuites?.includes(sent.env.suite),
        js({ suite: sent?.env?.suite, recSuites: sent?.recSuites }),
    );
    ok('negotiation picks the strongest common suite', sent?.strongest === 'lit/suite/1/ecdh-p256+ed25519+aes-256-gcm', js(sent?.strongest));
    ok('a weaker common suite is only an explicit choice', sent?.explicit === 'lit/suite/1/ecdh-p256+ecdsa-p256-sha256+aes-256-gcm', js(sent?.explicit));
    await until(B, `window.wk && window.wk.webKeyInbox().some((m) => m.text === ${js(plaintext)})`, 'bob decrypts the keeper post', 60000);
    const got = await B.eval(`window.wk.webKeyInbox().find((m) => m.text === ${js(plaintext)})`, true);
    ok('bob reads the exact plaintext after the keeper round-trip', got?.text === plaintext, js(got).slice(0, 240));
    ok('the message key matches the published #keys record', got?.published === true, js(got).slice(0, 240));

    const refusal = await B.eval(
        `(async () => {
            const pair = await window.wk.ensureWebKey();
            const badSuite = 'lit/suite/9/x25519+ed25519+chacha20poly1305';
            const bad = { ...${js({})}, ...${js(sent?.env ?? {})} };
            bad.suite = badSuite;
            let unknown = '';
            try { await window.wk.openWebKey(pair, bad); unknown = 'opened'; } catch (e) { unknown = String(e?.message ?? e); }
            const mine = ${js(sent?.env?.signAlg ?? '')};
            const rec = await window.wk.resolveWebKey(__lit.channels, __lit.network().hub, 'bob');
            const other = mine === 'ed25519' ? window.wk.WEBKEY_SUITE_ECDSA : window.wk.WEBKEY_SUITE_ED25519;
            let noCommon = '';
            try {
                await window.wk.sealWebKey(pair, 'bob', __lit.network().person, { ...rec, suites: [other] }, 'x');
                noCommon = 'sent';
            } catch (e) { noCommon = String(e?.message ?? e); }
            return { unknown, badSuite, noCommon };
        })()`,
        true,
        60000,
    );
    ok(
        'an unknown suite is refused by name',
        refusal?.unknown?.includes(`unknown WebCrypto cipher suite: ${refusal?.badSuite}`),
        js(refusal),
    );
    ok('no common suite fails instead of silently downgrading', refusal?.noCommon?.includes('no common WebCrypto cipher suite'), js(refusal));

    const postedBadSuite = 'lit/suite/8/unknown+unknown+unknown';
    await A.eval(
        `(async () => {
            const rec = await window.wk.resolveWebKey(__lit.channels, __lit.network().hub, 'bob');
            const bad = { ...${js(sent?.env ?? {})}, suite: ${js(postedBadSuite)} };
            await __lit.network().hub.postUnsealed(rec.person, new TextEncoder().encode(JSON.stringify(bad)));
        })()`,
        true,
        60000,
    );
    await until(B, `window.wk.webKeyErrors().some((e) => e.error.includes(${js(postedBadSuite)}))`, 'bob sees the unknown-suite refusal', 30000);
    ok('a keeper-delivered unknown suite is refused by name', true);

    // The keeper is a ciphertext mailbox: inspect its durable rows, not
    // a browser-side transcript. Plaintext must occur neither in inbox
    // bodies nor in channel key objects (which should be public keys).
    const posts = sql(`select coalesce(group_concat(body, char(10)), '') from posts`);
    const objects = sql(`select coalesce(group_concat(rec, char(10)), '') from objects`);
    ok('keeper-stored inbox bytes do not contain the plaintext', !posts.includes(plaintext));
    ok('the ciphertext suite id is plaintext on the keeper', posts.includes(sent?.env?.suite ?? 'no-suite'), js(sent?.env?.suite));
    ok('keeper-stored key objects carry no plaintext either', !objects.includes(plaintext));
    ok('keeper-stored key objects carry no private key material', !objects.includes('privateKey') && !objects.includes('pkcs8'));

    // ── venture: 70/20/10 in jacks, no money rail ──
    // Alice starts with the keeper's five welcome jacks; the test mints
    // five more through the keeper's explicit admin-only development
    // endpoint so the order can be ten and every share is nonzero.
    const mint = await fetch(`http://127.0.0.1:${httpPort}/__admin/mint`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-admin-token': token },
        body: JSON.stringify({ person: ids.alice, amount: 5, memo: 'venture e2e capital' }),
    }).then((r) => r.ok);
    ok('test funds the customer through the admin-only mint endpoint', mint === true);

    const keeperPerson = await A.eval(`__lit.network().hostPerson`, true);
    const order = await A.eval(
        `(async () => {
            const vk = await __lit.mod('venturekit');
            const v = {
                id: 'rooftop-meals',
                title: 'Rooftop meals',
                prose: 'Courier 70%, kitchen 20%, platform 10%.',
                shares: [
                    { role: 'courier', person: ${js(ids.bob)}, percent: 70 },
                    { role: 'kitchen', person: ${js(ids.carol)}, percent: 20 },
                    { role: 'platform', person: ${js(keeperPerson)}, percent: 10 },
                ],
                orders: [],
            };
            return await vk.payVentureOrder(__lit.network().hub, v, 'order-e2e', 10);
        })()`,
        true,
        60000,
    );
    ok('the venture order settles as three ledger payments', order?.txs?.length === 3, js(order));

    const rows = sql(`select tx from ledger where tx like '%lit/venture/1/rooftop-meals/order-e2e%'`)
        .split('\n')
        .filter(Boolean)
        .map((line) => JSON.parse(line));
    const browserReadback = await A.eval(
        `(async () => {
            const vk = await __lit.mod('venturekit');
            const v = {
                id: 'rooftop-meals', title: 'Rooftop meals', prose: '',
                shares: [
                    { role: 'courier', person: ${js(ids.bob)}, percent: 70 },
                    { role: 'kitchen', person: ${js(ids.carol)}, percent: 20 },
                    { role: 'platform', person: ${js(keeperPerson)}, percent: 10 },
                ],
                orders: [],
            };
            return vk.ventureSettlement(${js(rows)}, v, 'order-e2e', ${js(ids.alice)});
        })()`,
        true,
    );
    ok(
        'browser settlement readback matches the arrangement',
        JSON.stringify(browserReadback?.map((s) => [s.role, s.amount, s.txs.length])) === JSON.stringify([['courier', 7, 1], ['kitchen', 2, 1], ['platform', 1, 1]]),
        js(browserReadback),
    );
    const byRole = Object.fromEntries(rows.map((tx) => [tx.memo.split('/').pop(), tx]));
    const legs = ['courier', 'kitchen', 'platform'].map((role) => [role, byRole[role]?.amount, byRole[role]?.to]);
    const wantTo = { courier: ids.bob, kitchen: ids.carol, platform: keeperPerson };
    ok(
        'ledger readback gives courier 7, kitchen 2, platform 1',
        JSON.stringify(legs.map(([r, a]) => [r, a])) === JSON.stringify([['courier', 7], ['kitchen', 2], ['platform', 1]]),
        js(legs),
    );
    ok(
        'each settlement leg names the venture participant',
        legs.every(([role, , to]) => to === wantTo[role]),
        js(legs),
    );
    ok(
        'the order tx ids are the ledger rows read back',
        rows.every((tx) => order.txs.includes(tx.id)) && rows.length === 3,
        js({ rows: rows.map((tx) => tx.id), order: order?.txs }),
    );

    const [balA, balB, balC] = await Promise.all([A, B, C].map((d) => d.eval(`__lit.network().account()`, true)));
    ok('participant balances reflect the split', balA?.posted === 0 && balB?.posted === 12 && balC?.posted === 7, js({ balA, balB, balC }));

    // A keeper that hands out an unlogged key is caught by the client.
    // Delete Bob's registration row only from the disposable test db:
    // the object store still serves his signed key object, but its
    // inclusion metadata is gone and the mirrored chain cannot account
    // for it. Carol has not tuned #keys before this probe.
    const victim = sql(`select person || '|' || objid || '|' || objseq from keytrans where objid = 'bob' limit 1`).trim();
    sql(`delete from keytrans where objid = 'bob'`);
    const attack = await C.eval(
        `(async () => {
            try {
                await window.wk.resolveWebKey(__lit.channels, __lit.network().hub, 'bob', 6000);
                return 'accepted';
            } catch (e) {
                return String(e?.message ?? e);
            }
        })()`,
        true,
        30000,
    );
    ok('a key served without its transparency entry is refused', attack !== 'accepted' && attack.includes('key-transparency check failed'), js({ victim, attack }).slice(0, 300));

    const ktrows = sql(`select coalesce(group_concat(payload, char(10)), '') from keytrans`);
    ok('the public transparency log stores no plaintext message', !ktrows.includes(plaintext));
    ok('the public transparency log stores no private key material', !ktrows.includes('privateKey') && !ktrows.includes('pkcs8'));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 700));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        if (!d) continue;
        const st = await d.eval(`JSON.stringify({ status: __lit.status, person: __lit.network().person, inbox: window.wk?.webKeyInbox?.() })`, true).catch((x) => String(x));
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
// The admin mint's undici keep-alive socket otherwise holds the node
// event loop open after every browser and service is closed.
process.exit(failed ? 1 : 0);
