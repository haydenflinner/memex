// zarr-want e2e. A zarr card's pulled bytes serve a live peer through
// the `want` frame, and sharded-array range reads name fragments in
// the card manifest, all in real browsers. r[verify blob.want]
// r[verify zarr.range]
//
//   A pulls a sharding_indexed v3 array off a fixture origin. The
//   index rides a suffix Range, cells ride offset Ranges, and the card
//   carries `zarr /sh/c/0/0@off+len blob:<hash> <size> <total>` lines.
//   B joins the page over the live link; the card's `data blob:`
//   payload is pointer media (>4KB), so B's store misses it, its
//   `liveWant` asks the page's peers, and A's blobFor answers. B's
//   `getblob` to the keeper never fires.
//
// Needs the keeper debug build and current wasm packages; run:
//   node e2e/zarrwant_try.js            (two headed windows)
//   HEADLESS=1 node e2e/zarrwant_try.js (headless)
import { createServer } from 'node:http';
import { Driver } from './drive.js';
import { startNet, livePair } from './livenet.js';

// ── fixture origin: a sharded v3 array over a Range-capable server ──
// One shard covers a 640x1024 f32 array (8 inner [80,1024] chunks + a
// u64 index at the end). The ~7MB rows JSON tops the 4KB pointer line
// AND the 4MiB proactive liveBlob push, so B can only get the payload
// by asking its live peer with `want`.
const cells = [];
for (let ci = 0; ci < 8; ci++) {
    const c = new Float32Array(80 * 1024);
    for (let r = 0; r < 80; r++) for (let j = 0; j < 1024; j++) c[r * 1024 + j] = (80 * ci + r) * 1024 + j + 1;
    cells.push(Buffer.from(c.buffer));
}
const shardBody = Buffer.concat(cells); // 8 x 327680 = 2621440
const shardIndex = Buffer.alloc(8 * 16);
for (let i = 0; i < 8; i++) {
    shardIndex.writeBigUInt64LE(BigInt(i * 327680), i * 16);
    shardIndex.writeBigUInt64LE(327680n, i * 16 + 8);
}
const SHARD = Buffer.concat([shardBody, shardIndex]); // 2621440 + 128 = 2621568
const META = Buffer.from(
    JSON.stringify({
        zarr_format: 3,
        node_type: 'array',
        shape: [640, 1024],
        data_type: 'float32',
        chunk_grid: { name: 'regular', configuration: { chunk_shape: [640, 1024] } },
        chunk_key_encoding: { name: 'default', configuration: { separator: '/' } },
        fill_value: 0,
        codecs: [
            {
                name: 'sharding_indexed',
                configuration: {
                    chunk_shape: [80, 1024],
                    codecs: [{ name: 'bytes', configuration: { endian: 'little' } }],
                    index_codecs: [{ name: 'bytes', configuration: { endian: 'little' } }],
                    index_location: 'end',
                },
            },
        ],
        attributes: {},
    }),
);
const FILES = { '/sh/zarr.json': META, '/sh/c/0/0': SHARD };
const hits = [];
const fixture = createServer((req, res) => {
    const buf = FILES[(req.url ?? '/').split('?')[0]];
    hits.push(`${req.method === 'OPTIONS' ? 'o' : req.headers.range ? `r:${req.headers.range}` : 'w'} ${req.url ?? '/'}`);
    const cors = {
        'access-control-allow-origin': '*',
        'access-control-expose-headers': 'content-range',
        'access-control-allow-methods': 'GET, OPTIONS',
        'access-control-allow-headers': 'range',
    };
    // Suffix byte-ranges trip a CORS preflight on Chrome, a zarr host
    // without an OPTIONS answer makes every range pull fail silently.
    if (req.method === 'OPTIONS') {
        res.writeHead(204, cors).end();
        return;
    }
    if (!buf) {
        res.writeHead(404).end();
        return;
    }
    const rm = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
    if (rm && (rm[1] !== '' || rm[2] !== '')) {
        const s = rm[1] === '' ? Math.max(0, buf.length - +rm[2]) : +rm[1];
        const e = rm[2] === '' || rm[1] === '' ? buf.length - 1 : Math.min(buf.length - 1, +rm[2]);
        res.writeHead(206, { ...cors, 'content-type': 'application/octet-stream', 'content-range': `bytes ${s}-${e}/${buf.length}` });
        res.end(buf.subarray(s, e + 1));
        return;
    }
    res.writeHead(200, { ...cors, 'content-type': 'application/octet-stream' });
    res.end(buf);
});
await new Promise((r) => fixture.listen(0, '127.0.0.1', r));
const ORIGIN = `http://127.0.0.1:${fixture.address().port}`;

const net = await startNet();
const headed = !process.env.HEADLESS;
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};
const launched = [];
const launch = async (label) => {
    const d = await Driver.launch({ headless: !headed });
    d.label = label;
    launched.push(d);
    return d;
};

try {
    const A = await launch('A');
    const B = await launch('B');
    await livePair(net, A, B, 'sharr'); // persons, write link, live link

    // A plants the zarr card and pulls (own page → the private fixture
    // is reachable on the card's user refetch).
    await A.eval(`(() => { const id = __lit.doc.addCard(200, 200, 760, 'data', 'sharr\\nzarr-url ${ORIGIN} /sh :,:\\n'); __lit.doc.dirty(); __lit.syncCards(); return id; })()`);
    await A.eval(`__lit.refetchData(__lit.doc.cards().find((c) => c.kind === 'data').id)`, true);
    const pulled = await A.poll(`/data blob:[0-9a-f]{64}/.test(__lit.doc.cards().find((c) => c.kind === 'data')?.text ?? '')`, Boolean, { timeout: 60000 });
    if (!pulled.ok) {
        console.log('A status:', await A.eval('__lit.status'));
        console.log('A card:', await A.eval(`__lit.doc.cards().find((c) => c.kind === 'data')?.text`));
        console.log('A console:', JSON.stringify(A.consoleErrors?.slice(-10)));
        console.log('origin hits:', hits.join(','));
    }
    const atext = await A.eval(`__lit.doc.cards().find((c) => c.kind === 'data').text`);
    ok('manifest names the index fragment', /zarr \/sh\/c\/0\/0@\d+\+\d+ blob:[0-9a-f]{64} \d+ 2621568/.test(atext), atext.slice(-600));
    ok('manifest names cell fragments', (atext.match(/zarr \/sh\/c\/0\/0@\d+\+\d+ blob:/g) ?? []).length >= 9, atext.slice(-600));
    ok('A only range-read the shard', hits.filter((h) => h.endsWith(' /sh/c/0/0')).every((h) => h.startsWith('r:') || h.startsWith('o ')), hits.join(','));

    // B: the card syncs; its >4KB `data blob:` payload is a pointer
    // blob, so B's store misses → liveWant → A's blobFor answers.
    await B.waitFor(`__lit.doc.cards().some((c) => c.kind === 'data' && /data blob:[0-9a-f]{64}/.test(c.text))`, { timeout: 90000, label: 'the card reaches B' });
    const bw0 = await B.eval('__lit.net().wants');
    const bgot = await B.poll(`__lit.net().wants.got`, (v) => v >= 1, { timeout: 45000 });
    if (!bgot.ok) {
        console.log('B wants:', JSON.stringify(await B.eval('__lit.net().wants')), 'peers:', await B.eval('__lit.net().peers'), 'liveRx:', await B.eval('__lit.net().liveRx'));
        console.log('B roster:', await B.eval(`__lit.network().rosterOf(__lit.doc.id)`));
        console.log('B view:', JSON.stringify(await B.eval(`__lit.network().view(__lit.doc.id)`)));
        console.log('A wants:', JSON.stringify(await A.eval('__lit.net().wants')));
        console.log('B card:', (await B.eval(`__lit.doc.cards().find((c) => c.kind === 'data')?.text`))?.slice(-200));
        console.log('B console:', JSON.stringify(B.consoleErrors?.slice(-10)));
        console.log('B dataPayload:', (await B.eval(`(async () => (await __lit.mod('datakit')).dataPayload(__lit.doc.cards().find((c) => c.kind === 'data').text))()`, true))?.slice(0, 100));
    }
    const bw = await B.eval('__lit.net().wants');
    ok('B asked a live peer for the payload', bw.asked >= 1 && bw.got >= 1, JSON.stringify(bw));
    ok('B never getblobbed the keeper', bw.hostGets === bw0.hostGets, `${JSON.stringify(bw0)} → ${JSON.stringify(bw)}`);
    const aw = await A.eval('__lit.net().wants');
    ok('A served the want from its stores', aw.served >= 1, JSON.stringify(aw));

    // And the rows actually arrived: last row's last column is 655360.
    const payload = await B.eval(`(async () => (await __lit.mod('datakit')).dataPayload(__lit.doc.cards().find((c) => c.kind === 'data').text))()`, true);
    const rows = JSON.parse(payload || '[]');
    ok('B sees the pulled table', rows.length === 640 && rows[639]?.['1023'] === 655360, payload.slice(-120));
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    failed = true;
} finally {
    for (const d of launched) await d.close().catch(() => {});
    await net.stop();
    fixture.close();
}
console.log(failed ? 'FAIL zarrwant' : 'PASS zarrwant');
process.exit(failed ? 1 : 0);
