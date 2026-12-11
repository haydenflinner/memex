// The offline and budget layer end to end (spec chapter "Offline and
// budgets"): a real keeper and relay, two persons.
//
//   Part 1, the outbox. Alice's page syncs, then the keeper process
//   stops (a real link loss, not an emulation). She takes a "photo" (a 30 KB
//   blob in an image card): it lands at once, and the outbox pill says
//   it waits. A reload while the host is gone keeps it, the pill says
//   offline, and the list names the page, its state and the file. The keeper comes back from its
//   own state directory: the outbox drains by itself and the keeper
//   holds the blob.
//
//   Part 2, the space envelope, is e2e/spacebudget_try.js.
//
// r[verify outbox.queue] r[verify outbox.contents] r[verify outbox.durable]
// r[verify outbox.drain] r[verify outbox.visible] r[verify outbox.visible.list]
// r[verify outbox.visible.quiet]
//
//     node e2e/outbox_try.js        (needs host/target/debug/literate-keeper)
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const SHOTS = process.env.OUTBOX_SHOTS ?? '';
const relay = await startRelay();
// Our own state dir: a harness-made one is deleted when its keeper stops,
// and this keeper must come back from it.
const keeperDir = mkdtempSync(join(tmpdir(), 'lit-keeper-outbox-'));
let keeper = await startKeeper(relay.url, { dir: keeperDir });
const { base, close: closeVite } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    const line = `${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
    results.push(line);
    console.log(line);
};
const js = JSON.stringify;
const N = (expr) => `__lit.network()${expr}`;
const browsers = [];
const launch = async (label) => {
    const d = await Driver.launch({ args: ['--window-size=1200,900'] });
    d.label = label;
    browsers.push(d);
    return d;
};
const device = (d) => d.eval(`__lit.agentOp('self', { op: 'device' })`, true, 60000);
const shot = async (d, name) => {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (s?.data) writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(s.data, 'base64'));
};
const addPhoto = (d, size, mark) =>
    d.eval(
        `(async () => {
            const t0 = performance.now();
            const { storeBytes } = await __lit.mod('media');
            const rnd = crypto.getRandomValues(new Uint8Array(${size}));
            const head = new TextEncoder().encode(${js(mark)});
            const bytes = new Uint8Array(head.length + rnd.length);
            bytes.set(head);
            bytes.set(rnd, head.length);
            const token = storeBytes(__lit.doc.page, bytes);
            __lit.doc.addCard(100, 300, 300, 'image', 'photo\\nimage image/png ' + token + '\\n');
            __lit.doc.dirty();
            __lit.syncCards();
            return { token, ms: performance.now() - t0 };
        })()`,
        true,
    );
const pill = `document.querySelector('[data-testid="outbox-pill"]')`;

try {
    const A = await launch('A');
    await A.boot(url);
    await A.waitFor(N('.connected'), { timeout: 120000, label: 'A linked' });
    for (const [d, name] of [[A, 'alicefl']]) {
        await d.eval(N(`.create(${js(name)})`), true);
        const err = await d.eval(N(`.claim(${js(name)})`), true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }

    // ── part 1: the outbox ────────────────────────────────────────
    await A.openPage('flaky-trail');
    await A.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn trail() { 1 }'); __lit.syncCards()`, true);
    const aLocal = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${N(`.rosterOf(${js(aLocal)})`)}`, { timeout: 60000, label: 'flaky-trail gets a roster' });
    await A.eval('__lit.doc.flush()');
    await A.poll(`__lit.agentOp('self', { op: 'device' }).then((r) => r.outbox && r.outbox.count === 0)`, Boolean, { timeout: 60000, interval: 500 });
    const synced = await device(A);
    ok('online and synced, the outbox is empty', synced.outbox?.count === 0, js(synced.outbox));
    await elapse(3000, 'the pill polls');
    ok('an empty outbox draws no pill', !(await A.eval(`!!${pill}`)));

    // The network host goes away for real: its process stops.
    const keeperId = keeper.id;
    keeper.stop();
    // The browser calls the link down only after the conn's idle
    // timeout (150 s, host/net CONN_MAX_IDLE). Until then a send fails
    // or hangs, and the outbox says sending or retrying, not offline.

    const photo = await addPhoto(A, 30000, 'offline-photo-1');
    ok('a photo taken offline lands at once', photo.ms < 1000, `${photo.ms} ms`);
    await A.eval(`__lit.doc.addCard(40, 600, 400, 'code', 'fn written_offline() { 2 }'); __lit.syncCards()`, true);
    await A.waitFor(`!!${pill} && /waiting/.test(${pill}.textContent)`, { timeout: 20000, label: 'the pill shows the wait' });
    const pillText = (await A.eval(`${pill}.textContent.trim().replace(/\\s+/g, ' ')`)) ?? '';
    ok('the pill counts what waits', /^\d+ waiting/.test(pillText), pillText);
    const off = await device(A);
    const row = off.outbox?.pages?.find((p) => p.local === aLocal);
    ok('the outbox holds the page with its unsent photo', !!row && row.blobs >= 1 && row.bytes >= 30000, js(off.outbox));

    // durable: a reload while the host is gone boots with no link
    await A.eval('__lit.doc.flush()');
    await elapse(1500, 'the save lands');
    await A.navigate(url);
    await A.waitForApp();
    await A.waitFor(`!!${pill} && /waiting · offline/.test(${pill}.textContent)`, { timeout: 60000, label: 'the pill after a reload' });
    const again = await device(A);
    const row2 = again.outbox?.pages?.find((p) => p.local === aLocal);
    ok('after a reload with no host the outbox still holds the page and its photo', row2?.state === 'offline' && row2.blobs >= 1 && row2.bytes >= 30000, js(again.outbox));
    const pill2 = (await A.eval(`${pill}.textContent.trim().replace(/\\s+/g, ' ')`)) ?? '';
    ok('the pill says offline', /^\d+ waiting · offline$/.test(pill2), pill2);

    await A.clickEl('[data-testid="outbox-pill"]');
    await A.waitForEl('[data-testid="device-panel"]', { visible: true });
    await A.waitFor(`document.querySelectorAll('[data-testid="outbox-row"][data-state="offline"]').length >= 1`, { timeout: 15000, label: 'the outbox list' });
    const listText = await A.eval(`document.querySelector('[data-testid="outbox-list"]').textContent.replace(/\\s+/g, ' ')`);
    ok('the list names the page, its state and its file', /flaky-trail/.test(listText) && /waits for the network/.test(listText) && /1 file, (29|30)\.\d KB/.test(listText), listText);
    await shot(A, '1-offline-outbox');

    // back online: the same host, from its own state directory
    keeper = await startKeeper(relay.url, { dir: keeperDir });
    ok('the host comes back under the same id', keeper.id === keeperId, `${keeperId} → ${keeper.id}`);
    await A.waitFor(N('.connected'), { timeout: 120000, label: 'A relinks' });
    await A.poll(`__lit.agentOp('self', { op: 'device' }).then((r) => r.outbox && r.outbox.count === 0)`, Boolean, { timeout: 120000, interval: 1000 });
    ok('back online, the outbox drains with no action', (await device(A)).outbox?.count === 0);
    await A.waitFor(`!${pill}`, { timeout: 15000, label: 'the pill goes' });
    ok('the pill goes when the outbox is empty', !(await A.eval(`!!${pill}`)));
    const rows = execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), 'SELECT count(*) FROM vfs_blobs WHERE length(bytes) > 30000'], { encoding: 'utf8' }).trim();
    ok('the keeper holds the photo', Number(rows) >= 1, rows);
    await shot(A, '2-drained');

} catch (e) {
    ok('threw', false, e instanceof Error ? e.stack : String(e));
} finally {
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop?.();
    rmSync(keeperDir, { recursive: true, force: true });
    console.log(fails ? 'FAIL outbox' : 'PASS outbox');
    process.exit(fails ? 1 : 0);
}
