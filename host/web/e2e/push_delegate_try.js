// Delegated client-mediated push, end to end: a person authorizes a
// separate courier bot with a narrowed capability. The courier holds no
// page key, no roster membership, and no plaintext write authority; it
// carries pre-signed write envelopes and pre-sealed blobs. Negative
// runs prove the remote keeper itself rejects amplification attempts.
//
// r[verify remote.client-mediated]
// r[verify push.cap]
// r[verify cap.attenuate.kinds]
// r[verify cap.expiry]
//
// Needs the keeper debug build and current wasm packages.
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeperA = await startKeeper(relay.url, { name: 'keeper-a' });
const keeperB = await startKeeper(relay.url, { name: 'keeper-b' });
const { base: BASE, close: closeVite } = await serve();
const hostTicket = (keeper) => /keeper: visit\s+#t=(\S+)/.exec(keeper.log())?.[1] ?? '';
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};
const browsers = [];
const launch = async (label) => {
    const b = await Driver.launch();
    b.label = label;
    browsers.push(b);
    return b;
};
const net = (expr) => `__lit.network()${expr}`;
const capId = (wire) => createHash('sha256').update(Buffer.concat([Buffer.from('lit/cap/1/id\0', 'utf8'), Buffer.from(wire, 'utf8')])).digest('hex');
const PROSE = 'delegated push carries this signed sentence';
const MARK = 'delegated-blob-marker-7d2e';

try {
    ok('keeper B prints a host ticket', !!hostTicket(keeperB), keeperB.log().slice(-200));

    // The author.
    const A = await launch('A');
    await A.boot(`${BASE}?relay=${relay.url}&library=${keeperA.id}&home`);
    await A.waitFor(net('.connected'), { timeout: 120000, label: 'A linked' });
    await A.eval(net(`.create('author')`), true);
    const person = await A.eval(net('.person'));

    await A.openPage('delegatepush');
    const tok = await A.eval(`(async () => {
        const { storeBytes } = await __lit.mod('media');
        const rnd = crypto.getRandomValues(new Uint8Array(30000));
        const head = new TextEncoder().encode('${MARK}');
        const bytes = new Uint8Array(head.length + rnd.length);
        bytes.set(head);
        bytes.set(rnd, head.length);
        const token = storeBytes(__lit.doc.page, bytes);
        __lit.doc.addCard(100, 100, 400, 'prose', '${PROSE}\\n');
        __lit.doc.addCard(100, 400, 300, 'image', 'pic\\nimage image/png ' + token + '\\n');
        __lit.doc.dirty();
        __lit.syncCards();
        return token;
    })()`, true);
    await A.eval('__lit.doc.flush()');
    await A.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'roster binding' });
    await A.eval(net(`.access('read')`), true);
    await new Promise((r) => setTimeout(r, 1500));

    // The courier: its own person/device, on the same local keeper. It
    // never opens the page and is never added to its roster.
    const B = await launch('B');
    await B.boot(`${BASE}?relay=${relay.url}&library=${keeperA.id}&home`);
    await B.waitFor(net('.connected'), { timeout: 120000, label: 'B linked' });
    await B.eval(net(`.create('courier')`), true);
    const botPerson = await B.eval(net('.person'));
    const botDevice = await B.eval(`__lit.network().hub.kr.device_id()`, true);
    ok('the courier has its own device key', /^[0-9a-f]{64}$/.test(botDevice ?? ''), String(botDevice));

    const ticket = hostTicket(keeperB);
    const bundle = await A.eval(net(`.pushDelegate(${JSON.stringify(ticket)}, ${JSON.stringify({ holder: botDevice, name: 'botpush', timeoutMs: 180000 })})`), true);
    ok('delegation prepares a courier bundle', bundle?.v === 1 && bundle.holder === botDevice && bundle.frames >= 5, JSON.stringify(bundle && { frames: bundle.frames, writes: bundle.writes?.length, blobs: bundle.sealedBlobs?.length }));
    ok('the bundle carries pre-signed opaque artifacts', (bundle?.writes ?? []).length >= 1 && bundle.writes.every((w) => typeof w === 'string' && !w.includes(PROSE)) && (bundle?.sealedBlobs ?? []).length === 1, 'writes are base64 envelopes and blobs are sealed');
    ok('the bundle records exact uses and chain id', bundle?.frames > 0 && /^[0-9a-f]{64}$/.test(bundle?.capabilityId ?? ''), JSON.stringify({ frames: bundle?.frames, capabilityId: bundle?.capabilityId }));
    ok('the courier has no role on the page', (await B.eval(net(`.role(${JSON.stringify(bundle.roster)})`))) === '', 'role should be empty');
    await B.eval(`window.__delegation = ${JSON.stringify(bundle)}`);

    // Mint replacement capabilities in the author's browser for fault
    // injection. The artifacts stay the same; only the authority changes.
    const mintCap2 = async (page, exp, uses) =>
        A.eval(`(() => {
            const kr = __lit.network().hub.kr;
            const root = kr.cap_mint(JSON.stringify({ page: ${JSON.stringify(page)} }), JSON.stringify(['read', 'write']), Date.now());
            return kr.cap_attenuate(root, JSON.stringify([
                { rights: ['write'] },
                { scope: { remote: ${JSON.stringify(keeperB.id)}, holder: ${JSON.stringify(botDevice)} } },
                { exp: ${JSON.stringify(exp)} },
                { uses: ${JSON.stringify(uses)} },
            ]));
        })()`, true);

    const wrongPageCap = await mintCap2('cd'.repeat(32), Date.now() + 120000, bundle.frames);
    const wrongPageId = capId(wrongPageCap);
    await B.eval(`window.__wrongPage = { ...window.__delegation, capability: ${JSON.stringify(wrongPageCap)}, capabilityId: ${JSON.stringify(wrongPageId)} }`);
    const wrongPage = await B.eval(net(`.pushDelegated(window.__wrongPage)`), true).catch((e) => String(e));
    ok('keeper rejects a different-page capability', String(wrongPage).includes('scoped to another page'), String(wrongPage).slice(0, 180));


    const expiredCap = await mintCap2(bundle.roster, Date.now() - 1000, bundle.frames);
    const expiredId = capId(expiredCap);
    await B.eval(`window.__expired = { ...window.__delegation, capability: ${JSON.stringify(expiredCap)}, capabilityId: ${JSON.stringify(expiredId)} }`);
    const expired = await B.eval(net(`.pushDelegated(window.__expired)`), true).catch((e) => String(e));
    ok('keeper rejects an expired capability', String(expired).includes('expired'), String(expired).slice(0, 180));



    const personEvidence = bundle.rosterOps.filter((op) => op.id === person).length;
    const remainingFrames = bundle.frames - personEvidence;
    const overuseCap = await mintCap2(bundle.roster, Date.now() + 120000, remainingFrames - 1);
    const overuseId = capId(overuseCap);
    await B.eval(`window.__overuse = { ...window.__delegation, capability: ${JSON.stringify(overuseCap)}, capabilityId: ${JSON.stringify(overuseId)} }`);
    const overuse = await B.eval(net(`.pushDelegated(window.__overuse)`), true).catch((e) => String(e));
    ok('keeper rejects the frame past the use count', String(overuse).includes('use count exhausted'), String(overuse).slice(0, 180));


    // In-scope success. Most artifacts are replays after the over-use
    // probe; the missing final artifact completes. Replay does not spend
    // uses, while the fresh artifact still runs the keeper's cap check.
    const manifest = await B.eval(net(`.pushDelegated(window.__delegation)`), true).catch((e) => String(e));
    console.log('  delegated manifest:', JSON.stringify(manifest));
    ok('the courier push succeeds within scope', !!manifest && typeof manifest === 'object' && manifest.capabilityId === bundle.capabilityId, String(manifest).slice(0, 200));
    ok('the courier never becomes a page member', (await B.eval(net(`.role(${JSON.stringify(bundle.roster)})`))) === '', 'role should still be empty');

    // A recipient reads the mirror. Because the write envelope is the
    // author's pre-signed artifact, ordinary reader verification applies.
    const C = await launch('C');
    await C.boot(`${BASE}?relay=${relay.url}&library=${keeperB.id}&yard`);
    await C.waitFor(net('.connected'), { timeout: 120000, label: 'C linked' });
    const qn = `${person}/botpush`;
    let key = null;
    for (let i = 0; i < 15 && !key; i++) {
        await new Promise((r) => setTimeout(r, 2000));
        const probe = await C.eval(`JSON.stringify(__lit.wireProbe(${JSON.stringify(qn)}))`, true);
        const m = /"key":"([0-9a-f]{64})"/.exec(probe ?? '');
        if (m) key = m[1];
    }
    ok('the delegated publish name resolves', key === bundle.roster, `${key} vs ${bundle.roster}`);

    let opened = false;
    for (let i = 0; i < 8 && !opened; i++) {
        await C.eval(`__lit.openPage(${JSON.stringify(qn)})`, true);
        try {
            await C.waitFor(`__lit.doc.cards().some((c) => (c.text ?? '').includes('${PROSE}'))`, { timeout: 20000, label: 'prose on C' });
            opened = true;
        } catch {
            /* still serving — open again */
        }
    }
    ok('recipient reads the author-signed page', opened);
    ok('the image card crossed', await C.eval(`__lit.doc.cards().some((c) => c.kind === 'image')`));
    await C.waitFor(
        `(async () => { const { fetchBlob } = await __lit.mod('media'); const b = await fetchBlob(${JSON.stringify(tok)}.slice('blob:'.length)); return !!b && new TextDecoder().decode(b.slice(0, ${MARK.length})) === '${MARK}'; })()`,
        { timeout: 90000, label: 'C fetches the delegated blob' },
    );
    ok('recipient reads the pre-sealed blob', true);

    const db = join(keeperB.dir, 'keeper.db');
    const rows = execFileSync('sqlite3', [db, 'SELECT hash FROM vfs_blobs'], { encoding: 'utf8' }).trim().split('\n').filter(Boolean);
    ok('keeper B holds only sealed blob ids', rows.length > 0 && rows.every((h) => /^s[0-9a-f]{64}$/.test(h)), rows.join(' '));
    ok('the courier person differs from the author person', botPerson !== person, `${botPerson} vs ${person}`);
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    failed = true;
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeperA.stop();
    keeperB.stop();
    relay.stop?.();
    process.exit(failed ? 1 : 0);
}
