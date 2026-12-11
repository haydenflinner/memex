// BLAKE3 verified streaming, in plain JavaScript so the media service
// worker can load it (the app's BLAKE3 lives in its 57 MB wasm).
//
// BLAKE3 is a Merkle tree over 1 KiB chunks. Group the chunks in 64 KiB
// groups: each group's chaining value (its subtree's hash, before the
// root step) can be checked against the file's hash using the other
// groups' chaining values. An "outboard" holds them all, 32 bytes per
// 64 KiB, so a reader checks the outboard once against the pinned hash,
// then each group's bytes as they arrive: playback starts after the
// first group, and a seek fetches and checks just the groups it needs.
//
// The tree above the groups is the same left-balanced tree BLAKE3 builds
// over chunks, because its splits fall on powers of two at least one
// group wide. A file of one group or less has no outboard to check: its
// reader hashes it whole.
//
// Outboard file (`<file>.b3o`):
//   "B3O1" | groupLog u8 (6: 2^6 chunks = 64 KiB) | 3 zero bytes |
//   length u64 LE | groupCount × 32-byte chaining values.
// r[impl medium.verified-stream]

const IV = new Uint32Array([0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]);
const PERM = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const CHUNK_START = 1, CHUNK_END = 2, PARENT = 4, ROOT = 8;
export const CHUNK = 1024;
export const GROUP_LOG = 6;
export const GROUP = CHUNK << GROUP_LOG; // 64 KiB
const HEADER = 16;

const st = new Uint32Array(16);
const m = new Uint32Array(16);
const t = new Uint32Array(16);

function g(a, b, c, d, x, y) {
    st[a] = (st[a] + st[b] + x) | 0;
    st[d] ^= st[a];
    st[d] = (st[d] >>> 16) | (st[d] << 16);
    st[c] = (st[c] + st[d]) | 0;
    st[b] ^= st[c];
    st[b] = (st[b] >>> 12) | (st[b] << 20);
    st[a] = (st[a] + st[b] + y) | 0;
    st[d] ^= st[a];
    st[d] = (st[d] >>> 8) | (st[d] << 24);
    st[c] = (st[c] + st[d]) | 0;
    st[b] ^= st[c];
    st[b] = (st[b] >>> 7) | (st[b] << 25);
}

/** The compression function: `cv` (8 words) and a 64-byte block (in `m`)
 *  into `out` (8 words). `counter` is a chunk index, up to 2^53. */
function compress(cv, counter, blockLen, flags, out) {
    st.set(cv, 0);
    st[8] = IV[0]; st[9] = IV[1]; st[10] = IV[2]; st[11] = IV[3];
    st[12] = counter >>> 0;
    st[13] = Math.floor(counter / 0x100000000) >>> 0;
    st[14] = blockLen;
    st[15] = flags;
    for (let r = 0; r < 7; r++) {
        g(0, 4, 8, 12, m[0], m[1]);
        g(1, 5, 9, 13, m[2], m[3]);
        g(2, 6, 10, 14, m[4], m[5]);
        g(3, 7, 11, 15, m[6], m[7]);
        g(0, 5, 10, 15, m[8], m[9]);
        g(1, 6, 11, 12, m[10], m[11]);
        g(2, 7, 8, 13, m[12], m[13]);
        g(3, 4, 9, 14, m[14], m[15]);
        if (r < 6) {
            for (let i = 0; i < 16; i++) t[i] = m[PERM[i]];
            m.set(t);
        }
    }
    for (let i = 0; i < 8; i++) out[i] = st[i] ^ st[i + 8];
}

function loadBlock(bytes, at, len) {
    m.fill(0);
    if (len === 64 && (bytes.byteOffset + at) % 4 === 0) {
        m.set(new Uint32Array(bytes.buffer, bytes.byteOffset + at, 16));
        return;
    }
    for (let i = 0; i < len; i++) m[i >> 2] |= bytes[at + i] << ((i & 3) * 8);
}

/** One chunk's chaining value: `bytes[at, at+len)`, len ≤ 1024, chunk
 *  index `counter`. `root` when the whole input is this one chunk. */
function chunkCv(bytes, at, len, counter, root) {
    const cv = new Uint32Array(IV);
    const blocks = Math.max(1, Math.ceil(len / 64));
    for (let b = 0; b < blocks; b++) {
        const bl = Math.min(64, len - b * 64);
        loadBlock(bytes, at + b * 64, bl);
        let flags = 0;
        if (b === 0) flags |= CHUNK_START;
        if (b === blocks - 1) flags |= CHUNK_END | (root ? ROOT : 0);
        compress(cv, counter, bl, flags, cv);
    }
    return cv;
}

function parentCv(left, right, root) {
    m.set(left, 0);
    m.set(right, 8);
    const out = new Uint32Array(8);
    compress(IV, 0, 64, PARENT | (root ? ROOT : 0), out);
    return out;
}

/** Largest power of two ≤ n - 1 (n ≥ 2): the left subtree's size. */
function leftSize(n) {
    let p = 1;
    while (p * 2 <= n - 1) p *= 2;
    return p;
}

/** The chaining value of chunks [first, first+n) of `bytes` (which starts
 *  at chunk `base`), `root` for the whole input's top node. */
function subtreeCv(bytes, base, first, n, total, root) {
    if (n === 1) {
        const at = (first - base) * CHUNK;
        return chunkCv(bytes, at, Math.min(CHUNK, total - first * CHUNK), first, root);
    }
    const l = leftSize(n);
    return parentCv(subtreeCv(bytes, base, first, l, total, false), subtreeCv(bytes, base, first + l, n - l, total, false), root);
}

const chunksIn = (len) => Math.max(1, Math.ceil(len / CHUNK));

function hex(words) {
    let s = '';
    for (let i = 0; i < 8; i++) for (let k = 0; k < 4; k++) s += ((words[i] >>> (8 * k)) & 255).toString(16).padStart(2, '0');
    return s;
}

function words(bytes32) {
    const w = new Uint32Array(8);
    for (let i = 0; i < 32; i++) w[i >> 2] |= bytes32[i] << ((i & 3) * 8);
    return w;
}

/** BLAKE3 of `bytes`, as hex. */
export function blake3(bytes) {
    return hex(subtreeCv(bytes, 0, 0, chunksIn(bytes.length), bytes.length, true));
}

export const groupCount = (len) => Math.max(1, Math.ceil(len / GROUP));

/** Group `g`'s chaining value from its bytes (`groupBytes`, the bytes of
 *  that group only) in a file of `len` bytes. */
export function groupCv(groupBytes, g, len) {
    const first = g << GROUP_LOG;
    const n = chunksIn(Math.min(GROUP, len - g * GROUP));
    return subtreeCv(groupBytes, first, first, n, len, false);
}

/** The root hash (hex) from all groups' chaining values (`cvs[i]` 8 words). */
export function rootOf(cvs) {
    const up = (first, n, root) => (n === 1 ? cvs[first] : parentCv(up(first, leftSize(n), false), up(first + leftSize(n), n - leftSize(n), false), root));
    if (cvs.length < 2) throw new Error('one group: hash the file whole');
    return hex(up(0, cvs.length, true));
}

/** The outboard for a whole file. */
export function outboard(bytes) {
    const n = groupCount(bytes.length);
    const out = new Uint8Array(HEADER + 32 * n);
    out.set([0x42, 0x33, 0x4f, 0x31, GROUP_LOG], 0);
    new DataView(out.buffer).setBigUint64(8, BigInt(bytes.length), true);
    for (let gi = 0; gi < n; gi++) {
        const cv = groupCv(bytes.subarray(gi * GROUP, Math.min(bytes.length, (gi + 1) * GROUP)), gi, bytes.length);
        for (let i = 0; i < 32; i++) out[HEADER + gi * 32 + i] = (cv[i >> 2] >>> ((i & 3) * 8)) & 255;
    }
    return out;
}

/** Read an outboard and check it against the pinned hash. Returns
 *  `{ length, cvs }`, or throws when it doesn't match: then no byte of
 *  the file can be trusted through it. */
export function openOutboard(ob, pinned) {
    if (ob.length < HEADER || ob[0] !== 0x42 || ob[1] !== 0x33 || ob[2] !== 0x4f || ob[3] !== 0x31 || ob[4] !== GROUP_LOG)
        throw new Error('not a b3o outboard');
    const length = Number(new DataView(ob.buffer, ob.byteOffset).getBigUint64(8, true));
    const n = groupCount(length);
    if (ob.length !== HEADER + 32 * n) throw new Error('outboard size does not match its length');
    const cvs = [];
    for (let gi = 0; gi < n; gi++) cvs.push(words(ob.subarray(HEADER + gi * 32, HEADER + gi * 32 + 32)));
    if (n < 2) return { length, cvs, whole: true };
    if (rootOf(cvs) !== pinned.toLowerCase()) throw new Error('outboard does not match the pinned hash');
    return { length, cvs, whole: false };
}

/** Check group `g`'s bytes against an opened outboard. */
export function checkGroup(open, g, groupBytes) {
    const want = open.cvs[g];
    const got = groupCv(groupBytes, g, open.length);
    for (let i = 0; i < 8; i++) if (got[i] !== want[i]) return false;
    return true;
}
