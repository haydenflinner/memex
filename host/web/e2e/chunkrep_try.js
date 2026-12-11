// Authenticated chunked replication over a real keeper: one browser writes a
// large hashcache artifact through `recordCacheWrites`, a fresh browser reads
// a sparse range and then the full artifact by cache key. The byte counts come
// from the primitive; `wantStats.hostGets` is the real wire evidence.
// r[verify page.cache.replicate]
//
//   node e2e/chunkrep_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base, close: closeVite } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const browsers = [];
const launch = async () => {
    const d = await Driver.launch();
    browsers.push(d);
    return d;
};
const connected = (d, label) => d.waitFor('__lit.network().connected', { timeout: 120000, label: `${label} linked` });

try {
    const A = await launch();
    await A.boot(url);
    await connected(A, 'A');
    await A.eval(`__lit.network().create('chunka')`, true);

    const key = 'ab'.repeat(32);
    const artifactBytes = 1024 * 1024 + 913;
    const published = await A.eval(`(async () => {
        const cs = await __lit.mod('cachestore');
        const json = JSON.stringify({ artifact: 'x'.repeat(${artifactBytes}) });
        cs.recordCacheWrites([[${JSON.stringify(key)}, json]]);
        await cs.hashCacheIdle();
        await cs.cacheReplicationIdle();
        return { len: json.length, stats: { ...cs.cacheRepStats }, keys: await cs.hashCacheKeys() };
    })()`, true);
    console.log('  published:', JSON.stringify(published));
    check('the artifact write entered the local cache', published.keys.includes(key), JSON.stringify(published.keys));
    check('the artifact uploaded through cache replication', published.stats.uploadedArtifacts >= 1 && published.stats.uploadedBytes >= artifactBytes, JSON.stringify(published.stats));

    const B = await launch();
    await B.boot(url);
    await connected(B, 'B');
    await B.eval(`__lit.network().create('chunkb')`, true);
    // Let the front-door prefetch settle, then compare host getblob counts
    // around exactly one sparse fetch and exactly one full fetch.
    await new Promise((r) => setTimeout(r, 1000));
    const measured = await B.eval(`(async () => {
        const cr = await __lit.mod('cacherep');
        const hub = __lit.network().hub;
        const io = {
            getSealed: (id) => hub.getSealedBlob(id),
            putSealed: async () => false,
            get: (h) => hub.getBlob(h, undefined, null),
            put: async () => false,
        };
        const key = ${JSON.stringify(key)};
        const start = 3 * 65536 + 100;
        const end = start + 900;
        const sparse0 = { ...hub.wantStats };
        const sparse = await cr.getCacheReplica(key, io, { start, end });
        const sparse1 = { ...hub.wantStats };
        // The keeper drops a repeated getblob for two seconds as an
        // anti-amplification rule. This measurement intentionally cold-reads
        // the same keymap twice, so wait out that window instead of measuring
        // the keeper's repeat-drop as a missing chunk.
        await new Promise((r) => setTimeout(r, 2100));
        const full0 = { ...hub.wantStats };
        const full = await cr.getCacheReplica(key, io);
        const full1 = { ...hub.wantStats };
        let diag = null;
        if (!full && sparse?.keymap) {
            const cp = await __lit.mod('chunkrep');
            const mb = await hub.getBlob(sparse.keymap.root, undefined, null);
            const m = mb && cp.chunkrepParse(mb);
            const chunks = [];
            if (m) {
                for (const h of m.hashes) {
                    const b = await hub.getBlob(h, undefined, null);
                    chunks.push(b ? b.byteLength : -1);
                }
            }
            diag = { manifest: !!m, chunks, alive: !!hub.host?.alive, hostGets: hub.wantStats.hostGets };
        }
        return {
            sparseLen: sparse?.bytes.byteLength ?? -1,
            sparseText: sparse ? new TextDecoder().decode(sparse.bytes).slice(0, 20) : '',
            sparseMoved: sparse?.moved ?? null,
            keymap: sparse?.keymap ?? null,
            fullLen: full?.bytes.byteLength ?? -1,
            fullMoved: full?.moved ?? null,
            sparseGets: sparse1.hostGets - sparse0.hostGets,
            fullGets: full1.hostGets - full0.hostGets,
            correct: !!full && new TextDecoder().decode(full.bytes) === JSON.stringify({ artifact: 'x'.repeat(${artifactBytes}) }),
            diag,
        };
    })()`, true);
    console.log('  measured:', JSON.stringify(measured));
    check('the sparse range round-trips', measured.sparseLen === 900 && measured.sparseText === 'xxxxxxxxxxxxxxxxxxxx', JSON.stringify(measured));
    check('the sparse fetch moves one chunk', measured.sparseMoved?.chunks === 1, JSON.stringify(measured.sparseMoved));
    check('the sparse fetch hits the keeper for keymap, manifest, and one chunk', measured.sparseGets === 3, String(measured.sparseGets));
    check('the full artifact round-trips byte for byte', measured.correct && measured.fullLen === measured.sparseLen - 900 + artifactBytes + 15, JSON.stringify(measured));
    check('the full fetch moves every chunk', measured.fullMoved?.chunks === Math.ceil((artifactBytes + 15) / 65536), JSON.stringify(measured.fullMoved));
    check('the full fetch hits the keeper once per part', measured.fullGets === measured.fullMoved.chunks + 2, `${measured.fullGets} vs ${measured.fullMoved.chunks + 2}`);

    // Best-effort cleanup of this throwaway person's immutable blobs. The
    // artifact is recomputed cache data; deleting it exercises exactly the
    // absence rule and keeps the dev keeper small. Wait out the same
    // repeat-read cooldown before reading the keymap and manifest again.
    await new Promise((r) => setTimeout(r, 2100));
    await B.eval(`(async () => {
        const cr = await __lit.mod('cacherep');
        const bs = await __lit.mod('blobseal');
        const hub = __lit.network().hub;
        const io = {
            getSealed: (id) => hub.getSealedBlob(id),
            putSealed: async () => false,
            get: (h) => hub.getBlob(h, undefined, null),
            put: async () => false,
        };
        const got = await cr.getCacheReplica(${JSON.stringify(key)}, io, { start: 0, end: 1 });
        if (!got) return 0;
        const manifestBytes = await hub.getBlob(got.keymap.root, undefined, null);
        if (!manifestBytes) return 0;
        const view = new DataView(manifestBytes.buffer, manifestBytes.byteOffset, manifestBytes.byteLength);
        const count = view.getUint32(16, true);
        const hex = (b) => [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
        const ids = [got.keymap.id, await bs.sealedId(got.keymap.root)];
        for (let i = 0; i < count; i++) ids.push(await bs.sealedId(hex(manifestBytes.subarray(20 + i * 32, 20 + (i + 1) * 32))));
        return (await hub.delBlobs(ids)).n;
    })()`, true).then((n) => console.log(`  cleanup deleted ${n} keeper blobs`)).catch(() => {});
} finally {
    for (const d of browsers) await d.close().catch(() => {});
    closeVite();
    keeper.stop();
    relay.stop();
}
process.exit(ok ? 0 : 1);
