// node test/chunkrep.test.ts. Authenticated chunked replication and the
// hashcache keymap measured against instrumented in-memory peers.
// r[verify page.cache.replicate]
import { blake3 } from '../public/vmedia/b3stream.js';
import { CHUNKREP_CHUNK, chunkrepEncode, chunkrepFetch, chunkrepParse, chunkrepPut, chunkrepRepair } from '../src/chunkrep.ts';
import { CACHE_REP_CHUNK_MIN, getCacheReplica, openCacheKeymap, putCacheReplica, repairCacheReplica, sealCacheKeymap } from '../src/cacherep.ts';

let failed = 0;
const eq = (name: string, got: unknown, want: unknown) => {
    if (JSON.stringify(got) !== JSON.stringify(want)) {
        failed++;
        console.log(`❌ ${name}\n  want ${JSON.stringify(want)}\n  got  ${JSON.stringify(got)}`);
    } else console.log(`ok   ${name}`);
};
const ok = (name: string, yes: boolean) => eq(name, yes, true);

class MemIo {
    blobs = new Map<string, Uint8Array>();
    sealed = new Map<string, Uint8Array>();
    gets = 0;
    getBytes = 0;
    puts = 0;
    putBytes = 0;
    resetCounts() {
        this.gets = 0;
        this.getBytes = 0;
        this.puts = 0;
        this.putBytes = 0;
    }
    async get(hash: string) {
        this.gets++;
        const b = this.blobs.get(hash);
        if (b) this.getBytes += b.byteLength;
        return b ? b.slice() : null;
    }
    async put(hash: string, bytes: Uint8Array) {
        this.puts++;
        this.putBytes += bytes.byteLength;
        this.blobs.set(hash, bytes.slice());
    }
    async getSealed(id: string) {
        this.gets++;
        const b = this.sealed.get(id);
        if (b) this.getBytes += b.byteLength;
        return b ? b.slice() : null;
    }
    async putSealed(id: string, bytes: Uint8Array) {
        this.puts++;
        this.putBytes += bytes.byteLength;
        this.sealed.set(id, bytes.slice());
    }
}

const pattern = (n: number) => Uint8Array.from({ length: n }, (_, i) => (i * 17 + (i >> 8)) % 251);

const small = pattern(CHUNKREP_CHUNK + 123);
const enc = chunkrepEncode(small);
eq('manifest parses its own shape', chunkrepParse(enc.manifest), {
    size: small.byteLength,
    chunkSize: CHUNKREP_CHUNK,
    hashes: enc.chunks.map((c) => c.hash),
});
eq('the root is the manifest hash', enc.root, blake3(enc.manifest));

const remote = new MemIo();
await chunkrepPut(small, remote);
remote.resetCounts();
const whole = await chunkrepFetch(enc.root, remote);
ok('a whole object round-trips', !!whole && blake3(whole.bytes) === blake3(small));
eq('whole fetch moved every chunk', whole?.moved.chunks, 2);
eq('whole fetch moved every content byte', whole?.moved.bytes, small.byteLength);

remote.resetCounts();
const range = await chunkrepFetch(enc.root, remote, { start: CHUNKREP_CHUNK - 10, end: CHUNKREP_CHUNK + 10 });
ok('a two-chunk range round-trips', !!range && blake3(range.bytes) === blake3(small.slice(CHUNKREP_CHUNK - 10, CHUNKREP_CHUNK + 10)));
eq('a crossing range fetches exactly two chunks', range?.moved.chunks, 2);
eq('a crossing range moves chunk bytes, not the object', range?.moved.bytes, small.byteLength);

remote.resetCounts();
const tail = await chunkrepFetch(enc.root, remote, { start: CHUNKREP_CHUNK + 20, end: small.byteLength });
eq('a tail range fetches only the tail chunk', tail?.moved.chunks, 1);
eq('a tail range moves only the tail bytes', tail?.moved.bytes, 123);

const corrupt = new MemIo();
await chunkrepPut(small, corrupt);
const first = corrupt.blobs.get(enc.chunks[0].hash)!;
first[10] ^= 1;
eq('a tampered chunk is refused', await chunkrepFetch(enc.root, corrupt), null);

const source = new MemIo();
await chunkrepPut(small, source);
const local = new MemIo();
// A partial local copy: manifest plus the first chunk. Repair must move only
// the tail chunk, not the whole object.
local.blobs.set(enc.root, enc.manifest.slice());
local.blobs.set(enc.chunks[0].hash, enc.chunks[0].bytes.slice());
source.resetCounts();
const fixed = await chunkrepRepair(enc.root, local, source);
eq('repair reports the one missing chunk', fixed?.missing, 1);
eq('repair moved only the missing tail bytes', fixed?.moved.bytes, 123);
eq('repair read only the missing tail chunk from the peer', source.gets, 1);

const key = 'ab'.repeat(32);
const wrongKey = 'cd'.repeat(32);
const keymap = await sealCacheKeymap(key, enc.root, blake3(small), small.byteLength, true);
const opened = await openCacheKeymap(key, keymap.id, keymap.sealed);
eq('a keymap round-trips', opened && { root: opened.root, hash: opened.hash, size: opened.size, chunked: opened.chunked }, {
    root: enc.root,
    hash: blake3(small),
    size: small.byteLength,
    chunked: true,
});
// Pin the exact wire format. HKDF and AES-GCM are deterministic, so any
// accidental formula/domain change fails here even when round-trip still passes.
const vector = await sealCacheKeymap('01'.repeat(32), '23'.repeat(32), '45'.repeat(32), 123456, true);
eq('keymap id vector', vector.id, 'scc35e09d8bf6715e6051236999d6037aeb1ad00472bcf7ac5c928a40649707a7');
eq(
    'keymap ciphertext vector',
    Buffer.from(vector.sealed).toString('hex'),
    'fe1fbb5d6514715ba6ace60643250e21b5fdb5c9699a2d0ee63dcf3d8f91c0f3b566cf17c82a00b476779e652d1495231c2d5489cba135222f86746ee5e4ff9ad56cf2126999e9c73e2dab997cad33ae169be0e79cc7dc1f7b447217628a2c6e',
);
eq('the wrong key cannot open a keymap', await openCacheKeymap(wrongKey, keymap.id, keymap.sealed), null);
const badSeal = keymap.sealed.slice();
badSeal[3] ^= 1;
eq('a tampered keymap is refused', await openCacheKeymap(key, keymap.id, badSeal), null);

const smallRepHost = new MemIo();
const smallRepKey = '12'.repeat(32);
const smallRepBytes = pattern(1000);
const smallPublished = await putCacheReplica(smallRepKey, smallRepBytes, smallRepHost);
eq('a small replica stays whole-object', smallPublished.chunked, false);
const smallGot = await getCacheReplica(smallRepKey, smallRepHost);
ok('a small replicated artifact round-trips', !!smallGot && blake3(smallGot.bytes) === blake3(smallRepBytes));

// The hashcache-shaped measurement: a four MiB artifact crosses the chunking
// threshold. Sparse use moves the keymap, manifest, and only intersecting
// chunks; full use moves the keymap, manifest, and every chunk.
const big = pattern(4 * 1024 * 1024 + 17);
const host = new MemIo();
const cacheKey = 'ef'.repeat(32);
const t0 = performance.now();
const published = await putCacheReplica(cacheKey, big, host);
const publishMs = performance.now() - t0;
eq('the large artifact is chunked', published.chunked, true);
eq('the large artifact crosses the intended threshold', big.byteLength >= CACHE_REP_CHUNK_MIN, true);
host.resetCounts();
const sparse = await getCacheReplica(cacheKey, host, { start: 3 * CHUNKREP_CHUNK + 100, end: 3 * CHUNKREP_CHUNK + 1000 });
ok('the replicated sparse range is correct', !!sparse && blake3(sparse.bytes) === blake3(big.slice(3 * CHUNKREP_CHUNK + 100, 3 * CHUNKREP_CHUNK + 1000)));
host.resetCounts();
const full = await getCacheReplica(cacheKey, host);
ok('the replicated full artifact is correct', !!full && blake3(full.bytes) === blake3(big));
const sparseWire = (sparse?.moved.keymapBytes ?? 0) + (sparse?.moved.manifestBytes ?? 0) + (sparse?.moved.bytes ?? 0);
const fullWire = (full?.moved.keymapBytes ?? 0) + (full?.moved.manifestBytes ?? 0) + (full?.moved.bytes ?? 0);
// The first pair warms the js BLAKE3 and WebCrypto paths. Report medians of
// five later pairs because a shared dev machine otherwise turns one scheduler
// pause into a fake protocol result.
const median = (xs: number[]) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const sparseTimes: number[] = [];
const fullTimes: number[] = [];
for (let i = 0; i < 5; i++) {
    let t = performance.now();
    await getCacheReplica(cacheKey, host, { start: 3 * CHUNKREP_CHUNK + 100, end: 3 * CHUNKREP_CHUNK + 1000 });
    sparseTimes.push(performance.now() - t);
    t = performance.now();
    await getCacheReplica(cacheKey, host);
    fullTimes.push(performance.now() - t);
}
const sparseMed = median(sparseTimes);
const fullMed = median(fullTimes);
console.log(
    `MEASURE artifact=${big.byteLength} chunks=${Math.ceil(big.byteLength / CHUNKREP_CHUNK)} ` +
        `sparseChunks=${sparse?.moved.chunks} sparseWire=${sparseWire} sparseMs=${sparseMed.toFixed(3)} ` +
        `fullChunks=${full?.moved.chunks} fullWire=${fullWire} fullMs=${fullMed.toFixed(3)} ` +
        `wireRatio=${(sparseWire / fullWire).toFixed(5)} publishMs=${publishMs.toFixed(3)}`,
);
eq('sparse replication fetches one chunk for a one-chunk range', sparse?.moved.chunks, 1);
eq('sparse replication moves a small fraction of full bytes', sparseWire < fullWire / 32, true);

// The consumer's own sparse case: the local cache has the manifest and most
// chunks, three chunks were swept, and repair moves only those chunks. The
// keymap still crosses because it is how a device learns the root by cache key.
const bigEncoded = chunkrepEncode(big);
eq('the published root is deterministic for the same bytes', published.root, bigEncoded.root);
const partial = new MemIo();
partial.blobs.set(bigEncoded.root, bigEncoded.manifest.slice());
const missingIndexes = [7, 20, 63];
for (let i = 0; i < bigEncoded.chunks.length; i++) {
    if (!missingIndexes.includes(i)) partial.blobs.set(bigEncoded.chunks[i].hash, bigEncoded.chunks[i].bytes.slice());
}
host.resetCounts();
const repaired = await repairCacheReplica(cacheKey, partial, host);
const repairWire = (repaired?.moved.keymapBytes ?? 0) + (repaired?.moved.manifestBytes ?? 0) + (repaired?.moved.bytes ?? 0);
console.log(
    `REPAIR missing=${repaired?.missing} repairChunks=${repaired?.moved.chunks} repairWire=${repairWire} ` +
        `fullWire=${fullWire} wireRatio=${(repairWire / fullWire).toFixed(5)} hostGets=${host.gets}`,
);
eq('cache repair fetches exactly the swept chunks', repaired?.missing, missingIndexes.length);
eq('cache repair moves only the swept chunks plus the keymap', repairWire, 96 + missingIndexes.reduce((n, i) => n + bigEncoded.chunks[i].bytes.byteLength, 0));

if (failed) {
    console.log(`${failed} failed`);
    process.exit(1);
}
