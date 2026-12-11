// blobseal.test.ts. Convergent sealing for keeper blobs (src/blobseal.ts):
// ids and ciphertext are deterministic from the plaintext hash, the id
// lives in the `s`-prefixed namespace, opening authenticates and
// re-hashes, and tampering or a wrong hash fails.
//
// Parity: src/blobseal.ts takes the scheme from the Rust
// (host/seal/src/blob.rs) through seal-wasm and runs only AES-GCM in
// WebCrypto. Both sides read test/fixtures/blobseal-vectors.json, which
// the Rust test `blob_vectors_match_the_shared_fixture` writes. This file
// checks the wasm against it, and checks a WebCrypto reference of the
// formulas (the browser's implementation until 2026-11-24) against it, so
// blobs that older clients sealed keep opening. Needs `npm run wasm:seal`.
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { blobAskIds, blobScope, openBlob, openBlobV2, padBlob, padme, sealBlob, sealBlobV2, sealedId, sealedIdV2, touchIds, unpadBlob, useBlobWasm, type BlobWasm } from '../src/blobseal.ts';

let pass = 0,
    fail = 0;
const ok = (cond: boolean, label: string, detail = '') => {
    if (cond) pass++;
    else {
        fail++;
        console.log(`❌ ${label} ${detail}`);
    }
};

const here = dirname(fileURLToPath(import.meta.url));
const pkgJs = join(here, '../../seal-wasm/pkg/literate_seal_wasm.js');
const pkgBin = pkgJs.replace(/\.js$/, '_bg.wasm');
if (!existsSync(pkgJs) || !existsSync(pkgBin)) {
    console.log('blobseal: seal-wasm pkg not built, skipping (npm run wasm:seal)');
    process.exit(0);
}
const wasm = await import(pkgJs);
wasm.initSync({ module: readFileSync(pkgBin) });
if (typeof wasm.blob_keys !== 'function') {
    console.log('❌ blobseal: seal-wasm pkg predates the blob exports (npm run wasm:seal)');
    process.exit(1);
}
useBlobWasm(wasm as BlobWasm);
const h = (b: Uint8Array): string => wasm.blake3_hex(b);
const hex = (b: Uint8Array) => Buffer.from(b).toString('hex');
const unhex = (s: string) => new Uint8Array(Buffer.from(s, 'hex'));

// ── the WebCrypto reference: the formulas in blobseal.ts's header ──
const ENC = new TextEncoder();
const SALT = ENC.encode('nina-blob');
async function hkdf(ikm: Uint8Array, salt: Uint8Array, info: Uint8Array, n: number): Promise<Uint8Array> {
    const base = await crypto.subtle.importKey('raw', ikm as BufferSource, 'HKDF', false, ['deriveBits']);
    return new Uint8Array(await crypto.subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: salt as BufferSource, info: info as BufferSource }, base, n * 8));
}
const ref = {
    async scope(roster: string, genesis: Uint8Array) {
        return hkdf(genesis, SALT, new Uint8Array([...ENC.encode('nina blob scope v2'), 0, ...ENC.encode(roster)]), 32);
    },
    padme(n: number) {
        if (n < 2) return n;
        const e = Math.floor(Math.log2(n));
        const s = Math.floor(Math.log2(e)) + 1;
        const mask = 2 ** (e - s) - 1;
        return Math.floor((n + mask) / (mask + 1)) * (mask + 1);
    },
    pad(b: Uint8Array) {
        const out = new Uint8Array(ref.padme(b.length + 1));
        out.set(b);
        out[b.length] = 0x80;
        return out;
    },
    /// v1 when `scope` is null, else v2 (salted by the scope, padded).
    async seal(hash: string, pt: Uint8Array, scope: Uint8Array | null) {
        const v = scope ? 'v2' : 'v1';
        const salt = scope ?? SALT;
        const ikm = unhex(hash);
        const id = 's' + hex(await hkdf(ikm, salt, ENC.encode(`nina blob id ${v}`), 32));
        const raw = await hkdf(ikm, salt, ENC.encode(`nina blob key ${v}`), 32);
        const iv = await hkdf(ikm, salt, ENC.encode(`nina blob nonce ${v}`), 12);
        const key = await crypto.subtle.importKey('raw', raw as BufferSource, 'AES-GCM', false, ['encrypt']);
        const body = scope ? ref.pad(pt) : pt;
        const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv: iv as BufferSource, additionalData: ENC.encode(id) }, key, body as BufferSource));
        return { id, ct };
    },
};

// ── the shared vectors: Rust, wasm and the WebCrypto reference agree ──
{
    const fx = JSON.parse(readFileSync(join(here, 'fixtures/blobseal-vectors.json'), 'utf8'));
    const genesis = unhex(fx.genesis);
    const scope = await blobScope(fx.roster, genesis);
    ok(hex(scope) === fx.scope, 'vectors: wasm scope');
    ok(hex(await ref.scope(fx.roster, genesis)) === fx.scope, 'vectors: WebCrypto scope');
    for (const c of fx.cases) {
        const pt = new Uint8Array(c.n).map((_, i) => (31 * i + 7) & 0xff);
        const at = `n=${c.n}`;
        ok(h(pt) === c.hash, `vectors ${at}: blake3`);
        const w1 = await sealBlob(c.hash, pt);
        const w2 = await sealBlobV2(c.hash, pt, scope);
        ok(w1.id === c.v1.id && hex(w1.ct) === c.v1.ct, `vectors ${at}: wasm v1`);
        ok(w2.id === c.v2.id && hex(w2.ct) === c.v2.ct, `vectors ${at}: wasm v2`);
        const r1 = await ref.seal(c.hash, pt, null);
        const r2 = await ref.seal(c.hash, pt, scope);
        ok(r1.id === c.v1.id && hex(r1.ct) === c.v1.ct, `vectors ${at}: WebCrypto v1`);
        ok(r2.id === c.v2.id && hex(r2.ct) === c.v2.ct, `vectors ${at}: WebCrypto v2`);
        const o1 = await openBlob(c.hash, unhex(c.v1.ct));
        const o2 = await openBlobV2(c.hash, unhex(c.v2.ct), scope);
        ok(!!o1 && hex(o1) === hex(pt) && !!o2 && hex(o2) === hex(pt), `vectors ${at}: wasm opens the fixture`);
    }
    for (const [n, want] of fx.padme) {
        ok((await padme(n)) === want && ref.padme(n) === want, `vectors: padme(${n})`, `${await padme(n)} ${ref.padme(n)} ${want}`);
    }
}

const pt = new TextEncoder().encode('a photo, honestly');
const hash = h(pt);

const a = await sealBlob(hash, pt);
const b = await sealBlob(hash, pt);
ok(/^s[0-9a-f]{64}$/.test(a.id), 'sealed id shape', a.id);
ok(a.id === b.id && Buffer.compare(a.ct, b.ct) === 0, 'convergent: same bytes, same id + ciphertext');
ok(a.id === (await sealedId(hash)), 'id derives from the hash alone');
ok(a.id.slice(1) !== hash, 'id is not the plaintext hash');
ok(Buffer.from(a.ct).indexOf(Buffer.from('photo')) < 0 && a.ct.byteLength === pt.byteLength + 16, 'ciphertext hides the bytes (+16 tag)');
const back = await openBlob(hash, a.ct);
ok(!!back && Buffer.compare(back, pt) === 0, 'opens back');
const bad = a.ct.slice();
bad[3] ^= 1;
ok((await openBlob(hash, bad)) === null, 'tampered ciphertext fails');
const other = h(new TextEncoder().encode('something else'));
ok((await openBlob(other, a.ct)) === null, 'wrong hash fails');
ok((await openBlob('not-hex', a.ct)) === null, 'a non-hash opens nothing');
let threw = false;
try {
    await sealedId('not-hex');
} catch {
    threw = true;
}
ok(threw, 'rejects a non-hash');

// ── v2: page blobs keyed under the page's blob scope (🔒/blob-scope) ──
// r[verify privacy.blob.scope]
{
    const key = new Uint8Array(32).map((_, i) => i);
    const scope = await blobScope('a'.repeat(64), key);
    const other = await blobScope('b'.repeat(64), key);
    ok(hex(scope) === '3d77c9708c9215d4650a19906c6132ead7460590e7563723685b73d5f7e130d0', 'scope matches the Rust vector');
    const v = await sealBlobV2(hash, pt, scope);
    ok(/^s[0-9a-f]{64}$/.test(v.id), 'v2 id has the v1 shape (the keeper needs no change)');
    ok(v.id === (await sealedIdV2(hash, scope)) && v.id === (await sealBlobV2(hash, pt, scope)).id, 'v2 is convergent inside one page');
    // The keeper's whole view: id, ciphertext, and at worst the hash.
    // Negative control: under v1 that view opens the blob.
    ok(!!(await openBlob(hash, a.ct)) && a.id === (await sealedId(hash)), 'control: v1 opens from the hash alone (the old leak)');
    ok(v.id !== (await sealedId(hash)), 'v2: the hash does not name the id');
    ok((await openBlob(hash, v.ct)) === null, 'v2: the hash alone opens nothing');
    ok((await openBlobV2(hash, v.ct, other)) === null, 'v2: another page’s scope opens nothing');
    ok(v.id !== (await sealedIdV2(hash, other)), 'v2: no dedup across pages, so the keeper cannot link them');
    const back2 = await openBlobV2(hash, v.ct, scope);
    ok(!!back2 && Buffer.compare(back2, pt) === 0, 'v2 opens back under its scope');
}

// ── what goes on the wire: sealed ids only (🔒/blob-scope) ──
// r[verify privacy.blob.no-hash]
{
    const scope = await blobScope('a'.repeat(64), new Uint8Array(32).fill(7));
    const asks = await blobAskIds(hash, scope);
    ok(asks.length === 2 && asks[0] === (await sealedIdV2(hash, scope)) && asks[1] === (await sealedId(hash)), 'getblob asks v2 then v1');
    ok(!asks.includes(hash) && !asks.some((x) => x.includes(hash)), 'getblob never names the plaintext hash');
    const other = h(new TextEncoder().encode('another file'));
    const touched = await touchIds([hash, other, hash, 'junk'], async (x) => (x === hash ? scope : null));
    ok(touched.length === 3, 'touch: v1+v2 for the page blob, v1 for the other', JSON.stringify(touched));
    ok(!touched.some((x) => x === hash || x === other || x.includes(hash) || x.includes(other)), 'touch never names a plaintext hash');
    // The negative control, the old frame: [hash, sealedId(hash)] side by
    // side handed the keeper everything v1 needs to open the blob.
    const oldFrame = [hash, await sealedId(hash)];
    ok(!!(await openBlob(oldFrame[0], a.ct)), 'control: the old touch frame opened the blob');
}

// ── v2 pads to a Padmé bucket ──
// r[verify privacy.blob.pad]
{
    const scope = await blobScope('a'.repeat(64), new Uint8Array(32).map((_, i) => i));
    const v = await sealBlobV2('fa7b84a052ea0a98e13969739a33cd1d673517092c096c8e1805438459e9a719', new TextEncoder().encode('nina blob vector'), scope);
    ok(hex(v.ct) === '440c0968be01d455e82ff6a43256634fede72fda9b4cfa33f966607393197c28904a', 'padded v2 ciphertext matches the Rust vector');
    const a4000 = new Uint8Array(4000).fill(7),
        a4090 = new Uint8Array(4090).fill(7);
    const [s1, s2] = await Promise.all([sealBlobV2(h(a4000), a4000, scope), sealBlobV2(h(a4090), a4090, scope)]);
    ok(s1.ct.length === s2.ct.length, 'two sizes in one bucket seal to one length');
    const back = await openBlobV2(h(a4090), s2.ct, scope);
    ok(!!back && back.length === 4090, 'and open back to the exact bytes');
    ok((await unpadBlob(await padBlob(new Uint8Array(0))))?.length === 0 && (await unpadBlob(new Uint8Array([1, 2, 0]))) === null, 'pad/unpad edges');
}

// ── cost: the largest blob a page writes (vfs MAX_BLOB_BYTES, 4 MiB) ──
{
    const big = new Uint8Array(4 << 20).map((_, i) => i & 0xff);
    const scope = await blobScope('a'.repeat(64), new Uint8Array(32).fill(1));
    const hb = h(big);
    const t0 = performance.now();
    const s = await sealBlobV2(hb, big, scope);
    const t1 = performance.now();
    const o = await openBlobV2(hb, s.ct, scope);
    const t2 = performance.now();
    ok(!!o && o.length === big.length, '4 MiB v2 round trip');
    console.log(`blobseal: 4 MiB v2 seal ${(t1 - t0).toFixed(0)} ms, open ${(t2 - t1).toFixed(0)} ms`);
}

console.log(`blobseal: ${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
