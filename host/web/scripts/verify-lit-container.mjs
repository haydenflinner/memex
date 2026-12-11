// Verify a `.memex` container without Nina: grammar/manifest agreement,
// inline asset hashes, referenced-path presence and drift, and whether every
// card blob reference has an asset entry. Drift is reported, not failed.
import fs from 'node:fs';
import path from 'node:path';
import { parseLitContainer, parseLoroFrameStream, blobRefs } from '../src/litcontainer.ts';
import { blake3 } from '../src/blake3.ts';
import zstd from '@bokuweb/zstd-wasm';

const file = process.argv[2];
if (!file) {
    console.error('usage: verify-lit-container.mjs FILE.memex');
    process.exit(2);
}
const text = fs.readFileSync(file, 'utf8');
const c = parseLitContainer(text);
const root = path.dirname(path.resolve(file));
const errors = [];
const drift = [];
const missing = [];
let checked = 0;
const bytesOf = (a) => (a.encoding === 'utf8' ? Buffer.from(a.data ?? '', 'utf8') : Buffer.from((a.data ?? '').replace(/\s+/g, ''), 'base64'));
const storedBytes = new Map();
for (const a of c.assets) {
    if (a.mode === 'inline') {
        const bytes = bytesOf(a);
        storedBytes.set(a.id, bytes);
        checked++;
        if (blake3(new Uint8Array(bytes)) !== a.blake3) errors.push(`inline asset ${a.id}: hash mismatch`);
    } else {
        const p = path.resolve(root, a.path);
        if (!fs.existsSync(p)) {
            missing.push(`path asset ${a.id}: missing ${a.path}`);
            continue;
        }
        const bytes = fs.readFileSync(p);
        storedBytes.set(a.id, bytes);
        checked++;
        if (bytes.length !== a.bytes) drift.push(`path asset ${a.id}: ${a.path} is ${bytes.length} bytes, export pinned ${a.bytes}`);
        const got = blake3(new Uint8Array(bytes));
        if (got !== a.blake3) drift.push(`path asset ${a.id}: ${a.path} content drifted from export BLAKE3 ${a.blake3.slice(0, 16)}… to ${got.slice(0, 16)}…`);
    }
}
// History assets are opaque to a human reader, but their machine envelope is
// not opaque to the format: decompress when needed, pin the decoded frame
// stream, and validate the existing `[u32le len][loro blob]` framing. This
// stays a structural verification; rehydration/trust is the importer's job.
let zstdReady = null;
// Verification has to allocate the decoded payload somewhere. Cap the wasm
// simple decoder rather than let a hostile metadata field choose unbounded
// memory; larger honest histories need the streaming-verifier seam named in
// the design log. Override only in an operator session.
const HISTORY_DECODE_MAX = Number(process.env.LIT_HISTORY_DECODE_MAX || 256 * 1024 * 1024);
const loroMode = (bytes) => {
    const b = new Uint8Array(bytes);
    if (b.byteLength < 22 || Buffer.from(b.slice(0, 4)).toString() !== 'loro') return 0;
    return new DataView(b.buffer, b.byteOffset + 20, 2).getUint16(0, false);
};
const history = [];
for (const a of c.assets.filter((x) => x.history)) {
    const h = a.history;
    const row = { asset: a.id, compression: h.compression, frames: h.frames, shallow_base: h.shallow_base };
    const stored = storedBytes.get(a.id);
    if (!stored) {
        row.error = 'stored bytes unavailable';
        history.push(row);
        continue;
    }
    let decoded = new Uint8Array(stored);
    if (h.decoded_bytes > HISTORY_DECODE_MAX) {
        row.error = `decoded history is ${h.decoded_bytes} bytes, over the verifier's ${HISTORY_DECODE_MAX}-byte ceiling`;
        errors.push(`history asset ${a.id}: ${row.error}`);
        history.push(row);
        continue;
    }
    if (h.compression === 'zstd') {
        try {
            zstdReady ??= zstd.init();
            await zstdReady;
            decoded = zstd.decompress(new Uint8Array(stored), { defaultHeapSize: Math.max(1024 * 1024, h.decoded_bytes + 1024) });
        } catch (e) {
            row.error = `zstd decode failed: ${String((e && e.message) || e)}`;
            errors.push(`history asset ${a.id}: ${row.error}`);
            history.push(row);
            continue;
        }
    }
    row.decoded_bytes = decoded.byteLength;
    if (decoded.byteLength !== h.decoded_bytes) errors.push(`history asset ${a.id}: decoded to ${decoded.byteLength} bytes, metadata says ${h.decoded_bytes}`);
    const decodedHash = blake3(decoded);
    row.decoded_blake3 = decodedHash;
    if (decodedHash !== h.decoded_blake3) errors.push(`history asset ${a.id}: decoded BLAKE3 is ${decodedHash.slice(0, 16)}…, metadata says ${h.decoded_blake3.slice(0, 16)}…`);
    try {
        const parts = parseLoroFrameStream(decoded);
        row.frames_decoded = parts.length;
        if (parts.length !== h.frames) errors.push(`history asset ${a.id}: stream has ${parts.length} frames, metadata says ${h.frames}`);
        const modes = parts.map(loroMode);
        if (modes.some((m) => m !== 3 && m !== 4)) errors.push(`history asset ${a.id}: a frame is not a Loro snapshot/update blob`);
        if (h.shallow_base) {
            if (modes[0] !== 3) errors.push(`history asset ${a.id}: shallow base frame is mode ${modes[0]}, not snapshot mode 3`);
            if (modes.slice(1).some((m) => m !== 4)) errors.push(`history asset ${a.id}: post-base history frames must be update mode 4`);
        } else if (modes.some((m) => m !== 4)) errors.push(`history asset ${a.id}: non-shallow history frames must be update mode 4`);
        const baseBytes = h.shallow_base ? parts[0].byteLength : 0;
        const updateBytes = parts.slice(h.shallow_base ? 1 : 0).reduce((n, b) => n + b.byteLength, 0);
        if (baseBytes !== h.base_bytes) errors.push(`history asset ${a.id}: base is ${baseBytes} bytes, metadata says ${h.base_bytes}`);
        if (updateBytes !== h.update_bytes) errors.push(`history asset ${a.id}: updates are ${updateBytes} bytes, metadata says ${h.update_bytes}`);
    } catch (e) {
        row.error = `frame stream invalid: ${String((e && e.message) || e)}`;
        errors.push(`history asset ${a.id}: ${row.error}`);
    }
    history.push(row);
}

const byHash = new Map(c.assets.map((a) => [a.blake3, a]));
const refs = [];
for (const p of c.pages) for (const card of p.cards) for (const h of blobRefs(card.text)) refs.push({ page: p.name, card: card.index, hash: h });
for (const r of refs) if (!byHash.has(r.hash)) errors.push(`${r.page} card ${r.card}: blob:${r.hash.slice(0, 16)}… has no asset entry`);
// A direct relative image path is legal partial onramp syntax, but the
// format's audit contract says it must be pinned in the asset table.
const IMAGE_PATH = /\.(png|jpe?g|gif|webp|avif|svg)$/i;
const norm = (p) => String(p ?? '').replace(/^\.\//, '');
for (const p of c.pages) {
    for (const card of p.cards) {
        if (card.kind !== 'image') continue;
        const first = (card.text.trim().split('\n')[0] ?? '').trim();
        if (!IMAGE_PATH.test(first) || /^[a-z][a-z0-9+.-]*:/i.test(first) || first.startsWith('/')) continue;
        if (!c.assets.some((a) => a.mode === 'path' && norm(a.path) === norm(first)))
            errors.push(`${p.name} card ${card.index}: relative image ${first} has no asset-table hash pin`);
    }
}
const out = {
    file,
    pages: c.pages.length,
    cards: c.pages.reduce((n, p) => n + p.cards.length, 0),
    assets: c.assets.length,
    inline: c.assets.filter((a) => a.mode === 'inline').length,
    referenced: c.assets.filter((a) => a.mode === 'path').length,
    checked,
    blobRefs: refs.length,
    historyAssets: history.length,
    history,
    missing,
    drift,
    errors,
    ok: !errors.length && !missing.length,
};
console.log(JSON.stringify(out, null, 1));
process.exit(out.ok ? 0 : 1);
