// Sealed pointer media (docs/warc.md Stage 7 / D9), end to end: a real
// keeper (v3), a dev relay, two devices of one person.
//
//   A links to a v3 host, so pointer media is on. A stores a blob
//   (> 4 KB) as an image card: its bytes stay out of the doc, the page
//   carries only `blob:<hash>`, and the bytes go to the keeper sealed.
//   B (A's paired device) opens the page: its doc has no bytes, so it
//   fetches the sealed blob and opens it. The keeper's store holds only
//   `s`-ids, never the bytes in clear. (This test once used a `web`
//   card and ReplayWeb.page; see docs/devlog/removed.md.)
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (wasm, wasm:lite:dev, wasm:net, wasm:seal).
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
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
const MARK = 'sealed-archive-marker-7f3c';
try {
    const A = await launch('A');
    const B = await launch('B');
    for (const b of [A, B]) await b.boot(url);
    for (const b of [A, B]) await b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked` });
    ok('the host speaks v3 (sealed blobs, touch)', await A.eval(net('.sealed')));

    await A.eval(net(`.create('alice')`), true);
    const pair = await A.eval(net('.pairTicket()'), true);
    await B.eval(net(`.openTicket(${JSON.stringify(pair)})`), true);
    const alice = await A.eval(net('.person'));
    await B.waitFor(`${net('.person')} === ${JSON.stringify(alice)}`, { timeout: 60000, label: 'B joins A' });
    ok('B is a device of A', true);

    await A.openPage('archive');
    // ~40 KB with the marker up front, random after it so nothing
    // shrinks it under the 4 KB pointer line
    const tok = await A.eval(`(async () => {
        const { storeBytes } = await __lit.mod('media');
        const rnd = crypto.getRandomValues(new Uint8Array(30000));
        const head = new TextEncoder().encode('${MARK}');
        const bytes = new Uint8Array(head.length + rnd.length);
        bytes.set(head);
        bytes.set(rnd, head.length);
        const token = storeBytes(__lit.doc.page, bytes);
        __lit.doc.addCard(100, 100, 300, 'image', 'sealed\\nimage image/png ' + token + '\\n');
        __lit.doc.dirty();
        __lit.syncCards();
        return token;
    })()`, true);
    ok('the blob is pointer media: token in the doc, bytes not', !(await A.eval(`!!__lit.doc.page.blob(${JSON.stringify(tok)})`)));
    await A.eval('__lit.doc.flush()');

    await B.waitFor(`__lit.pages.some((p) => p.name === 'archive')`, { timeout: 90000, label: "the page reaches B's shelf" });
    await B.openPage('archive');
    await B.waitFor(`__lit.doc.cards().some((c) => c.kind === 'image')`, { timeout: 90000, label: 'image card on B' });
    ok("B's doc has the token but not the bytes", !(await B.eval(`!!__lit.doc.page.blob(${JSON.stringify(tok)})`)));
    await B.waitFor(
        `(async () => { const { fetchBlob } = await __lit.mod('media'); const b = await fetchBlob(${JSON.stringify(tok)}.slice('blob:'.length)); return !!b && new TextDecoder().decode(b.slice(0, ${MARK.length})) === '${MARK}'; })()`,
        { timeout: 90000, label: 'B fetches the sealed blob' },
    );
    ok('B fetches the sealed blob and opens it', true);

    // what the keeper actually holds
    const db = join(keeper.dir, 'keeper.db');
    const rows = execFileSync('sqlite3', [db, "SELECT hash, hex(substr(bytes, 1, 4096)) FROM vfs_blobs"], { encoding: 'utf8' })
        .trim()
        .split('\n')
        .filter(Boolean)
        .map((l) => l.split('|'));
    ok('the keeper holds blobs', rows.length > 0, String(rows.length));
    ok('every keeper blob is sealed (s-id)', rows.every(([h]) => /^s[0-9a-f]{64}$/.test(h)), rows.map(([h]) => h.slice(0, 8)).join(' '));
    const plainHex = Buffer.from(MARK).toString('hex').toUpperCase();
    const gzMagic = '1F8B';
    ok('no blob holds the bytes in clear', rows.every(([, hex]) => !hex.includes(plainHex) && !hex.startsWith('504B') && !hex.startsWith(gzMagic)));
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    failed = true;
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop?.();
}
console.log(failed ? 'FAIL blobptr' : 'PASS blobptr');
process.exit(failed ? 1 : 0);
