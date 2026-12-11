// The client-mediated remote push (spec ch11 `remote.push`), end to
// end: two keepers on one dev relay, one device of one person.
//
//   A links to keeper A, creates a person, writes a page with a prose
//   card and a pointer-media image, opens read access, then `push`es
//   it to keeper B's host ticket. A fresh browser C visits keeper B:
//   the qualified name `<person-id>/pushtest` resolves on the wire
//   (spec `name.qualified`), the mirror opens, the prose and the blob
//   are there. Keeper B never talked to keeper A — the client carried
//   every byte. A second push of the same page is a no-op-safe replay
//   (`wire.replay-safe`).
//
// r[verify remote.client-mediated]
// r[verify remote.push]
// r[verify push.name]
// r[verify name.qualified]
// r[verify push.review]
// r[verify push.cap]
// r[verify push.scope.page]
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (wasm, wasm:lite:dev, wasm:net, wasm:seal).
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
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
const PROSE = 'push carries this sentence across keepers';
const MARK = 'push-blob-marker-3c1a';
try {
    ok('keeper B prints a host ticket', !!hostTicket(keeperB), keeperB.log().slice(-200));

    const A = await launch('A');
    await A.boot(`${BASE}?relay=${relay.url}&library=${keeperA.id}&home`);
    await A.waitFor(net('.connected'), { timeout: 120000, label: 'A linked' });
    await A.eval(net(`.create('pusher')`), true);
    const person = await A.eval(net('.person'));

    await A.openPage('pushtest');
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
        __lit.doc.addCard(100, 700, 300, 'prose', 'see [[elsewhere-notes]] for the rest\\n');
        __lit.doc.dirty();
        __lit.syncCards();
        return token;
    })()`, true);
    ok('the blob is pointer media (token, no in-doc bytes)', !(await A.eval(`!!__lit.doc.page.blob(${JSON.stringify(tok)})`)));
    await A.eval('__lit.doc.flush()');
    // The binding lands in the birth sync — access and push both want it.
    await A.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'roster binding' });
    // Public-read is a roster-chain op (`share.access`): it crosses in
    // the replay like everything else, so a recipient can read.
    await A.eval(net(`.access('read')`), true);
    await new Promise((r) => setTimeout(r, 1500));

    const ticket = hostTicket(keeperB);
    // The review half of the gate: dryRun answers what WOULD cross —
    // scope and authority in one act — without moving a byte.
    const dry = await A.eval(net(`.push(${JSON.stringify(ticket)}, ${JSON.stringify({ name: 'pushtest', dryRun: true })})`), true);
    console.log('  dry run:', JSON.stringify(dry));
    ok('the dry run answers the review manifest', dry?.dryRun === true && dry.rosterOps >= 3 && dry.bytes > 200, JSON.stringify(dry));
    ok('the dry run lists the blob that would cross', (dry?.blobs ?? []).length === 1 && dry.blobBytes > 30000, JSON.stringify(dry?.blobs));
    ok('the dry run names the dangling outbound ref', (dry?.dangling ?? []).includes('elsewhere-notes'), JSON.stringify(dry?.dangling));
    ok('the dry run counts the exact wire frames', Number.isInteger(dry?.frames) && dry.frames >= dry.rosterOps + 2, JSON.stringify(dry?.frames));

    const manifest = await A.eval(net(`.push(${JSON.stringify(ticket)}, ${JSON.stringify({ name: 'pushtest' })})`), true);
    console.log('  manifest:', JSON.stringify(manifest));
    ok('push answers a manifest', !!manifest && typeof manifest === 'object', String(manifest));
    ok('roster ops crossed (person + page + access)', (manifest?.rosterOps ?? 0) >= 3, JSON.stringify(manifest));
    ok('the doc crossed', (manifest?.bytes ?? 0) > 200, String(manifest?.bytes));
    ok('the blob crossed', (manifest?.blobs ?? []).length === 1, JSON.stringify(manifest?.blobs));
    ok('the name was published', manifest?.name === 'pushtest', JSON.stringify(manifest));
    ok('the run uses the review\'s exact frame count', manifest?.frames === dry?.frames, `${manifest?.frames} vs ${dry?.frames}`);
    ok('the manifest records the capability chain id', /^[0-9a-f]{64}$/.test(manifest?.capabilityId ?? ''), String(manifest?.capabilityId));

    // Negative integration proof: the explicit push label without its
    // capability is rejected by keeper B, not trusted as a direct write.
    const stripped = await A.eval(net(`.push(${JSON.stringify(ticket)}, ${JSON.stringify({ name: 'pushtest', omitCapability: true })})`), true).catch((e) => String(e));
    ok('a capless push frame is rejected', String(stripped).includes('push capability required'), String(stripped).slice(0, 180));

    // Same frames, but the bearer chain names another page: keeper B
    // rejects at the page scope intersection.
    const badPage = 'ab'.repeat(32);
    const wrongCap = await A.eval(`(() => {
        const kr = __lit.network().hub.kr;
        const root = kr.cap_mint(JSON.stringify({ page: ${JSON.stringify(badPage)} }), JSON.stringify(['read', 'write']), Date.now());
        return kr.cap_attenuate(root, JSON.stringify([
            { rights: ['write'] },
            { scope: { remote: ${JSON.stringify(keeperB.id)}, holder: __lit.network().hub.kr.device_id() } },
            { exp: Date.now() + 60000 },
            { uses: ${manifest.frames} },
        ]));
    })()`, true);
    const wrongOpts = { name: 'pushtest', capability: wrongCap };
    const wrongScope = await A.eval(net(`.push(${JSON.stringify(ticket)}, ${JSON.stringify(wrongOpts)})`), true).catch((e) => String(e));
    ok('a wrong-page capability is rejected', String(wrongScope).includes('scoped to another page'), String(wrongScope).slice(0, 180));

    // A re-push is safe: the keeper dedups the replayed ops, the
    // doc write is the same bytes, the blob idempotent by id.
    const again = await A.eval(net(`.push(${JSON.stringify(ticket)}, ${JSON.stringify({ name: 'pushtest' })})`), true).catch((e) => String(e));
    ok('a second push of the same page is a clean replay', !!again && typeof again === 'object' && again.name === 'pushtest', String(again).slice(0, 160));

    // The agent op is the review gate itself: dry answers the manifest
    // with no consent asked; a run pends on the consent toast, and the
    // human's click is the confirm in dryRun → show → confirm → run.
    const opDry = await A.eval(`__lit.agentOp('push', { to: ${JSON.stringify(ticket)}, dry: true })`, true).catch((e) => String(e));
    ok('the op dry run answers the manifest', opDry?.dryRun === true && opDry.rosterOps >= 3, JSON.stringify(opDry).slice(0, 140));
    await A.eval(`window.__pushOp = __lit.agentOp('push', { to: ${JSON.stringify(ticket)}, name: 'pushtest' })`);
    let clicked = false;
    for (let i = 0; i < 20 && !clicked; i++) {
        await new Promise((r) => setTimeout(r, 500));
        clicked = await A.eval(`(() => { const b = [...document.querySelectorAll('button')].find((x) => x.textContent.trim() === 'allow once'); if (b) { b.click(); return true; } return false; })()`, true);
    }
    ok('the consent toast shows the review and confirms', clicked);
    const opRun = await A.eval(`window.__pushOp`, true).catch((e) => String(e));
    ok('the op push carries the page once allowed', opRun?.name === 'pushtest' && opRun?.rosterOps >= 3, JSON.stringify(opRun).slice(0, 140));

    // A fresh browser visits keeper B — the recipient flow. The
    // catalog ask answers the publisher's names…
    const C = await launch('C');
    await C.boot(`${BASE}?relay=${relay.url}&library=${keeperB.id}&yard`);
    await C.waitFor(net('.connected'), { timeout: 120000, label: 'C linked' });
    const found = await C.eval(`(async () => (await ${net(`.names(${JSON.stringify(person)})`)}).map((n) => n.name))()`, true);
    ok('pushtest publishes on keeper B', Array.isArray(found) && found.includes('pushtest'), JSON.stringify(found));

    // …and the canonical qualified name `<person-id>/pushtest`
    // resolves on the wire (handles are host-local, the id is not).
    const qn = `${person}/pushtest`;
    let key = null;
    for (let i = 0; i < 15 && !key; i++) {
        await new Promise((r) => setTimeout(r, 2000));
        const probe = await C.eval(`JSON.stringify(__lit.wireProbe(${JSON.stringify(qn)}))`, true);
        const m = /"key":"([0-9a-f]{64})"/.exec(probe ?? '');
        if (m) key = m[1];
    }
    ok('the qualified name resolves on the wire', key === manifest.roster, `${key} vs ${manifest.roster}`);

    // Open it: the first open can land while the wire answer is still
    // pending (the status line says "try again in a moment") — retry
    // like a reader would.
    let opened = false;
    for (let i = 0; i < 8 && !opened; i++) {
        await C.eval(`__lit.openPage(${JSON.stringify(qn)})`, true);
        try {
            await C.waitFor(`__lit.doc.cards().some((c) => (c.text ?? '').includes('${PROSE}'))`, { timeout: 20000, label: 'prose on C' });
            opened = true;
        } catch {
            /* pending or still serving — open again */
        }
    }
    ok('the prose crossed', opened);
    const libDoc = await C.eval('__lit.doc?.id', true);
    ok('the page is a library mirror of the pushed roster', typeof libDoc === 'string' && libDoc.includes(manifest.roster), String(libDoc));
    ok('the image card crossed', await C.eval(`__lit.doc.cards().some((c) => c.kind === 'image')`));
    await C.waitFor(
        `(async () => { const { fetchBlob } = await __lit.mod('media'); const b = await fetchBlob(${JSON.stringify(tok)}.slice('blob:'.length)); return !!b && new TextDecoder().decode(b.slice(0, ${MARK.length})) === '${MARK}'; })()`,
        { timeout: 90000, label: 'C fetches the blob from keeper B' },
    );
    ok('C reads the blob bytes from keeper B', true);

    // Keeper B's store: sealed ids only, the bytes never in clear.
    const db = join(keeperB.dir, 'keeper.db');
    const rows = execFileSync('sqlite3', [db, 'SELECT hash FROM vfs_blobs'], { encoding: 'utf8' }).trim().split('\n').filter(Boolean);
    ok('keeper B holds the blob sealed', rows.length > 0 && rows.every((h) => /^s[0-9a-f]{64}$/.test(h)), rows.join(' '));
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
