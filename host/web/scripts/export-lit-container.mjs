// Export one synced book's `.loro` pages as one multi-page `.memex` container.
// This reads the durable sync documents with the same wasm PageHandle the app
// uses; it does not scrape the static site's already-ejected text.
//
//   node host/web/scripts/export-lit-container.mjs \
//     --book vannevar --loro-dir host/web/src/assets/vannevar \
//     --out vannevar/export/vannevar.memex
//
// Media policy is deliberately explicit and per asset. `--asset-mode` is the
// default; `--inline-max`, `--path-mime`/`--inline-mime` and explicit
// `--path-asset`/`--inline-asset` lists override it. Path assets are written
// beside the container and record relative paths plus export-time BLAKE3s.
// `--history none|full|zstd` chooses whether each page also carries its
// surviving Loro history as one of those policy-controlled assets.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import {
    LIT_CONTAINER_FORMAT,
    LIT_CONTAINER_VERSION,
    LIT_HISTORY_MIME,
    LIT_HISTORY_ZSTD_MIME,
    blobRefs,
    serializeLitContainer,
    stableStringify,
    wrapBase64,
} from '../src/litcontainer.ts';
import { readingOrder } from '../src/a11y.ts';
import { frameAll } from '../src/pagetail.ts';
import zstd from '@bokuweb/zstd-wasm';

const here = path.dirname(fileURLToPath(import.meta.url));
const web = path.resolve(here, '..');
const root = path.resolve(web, '../..');

const args = process.argv.slice(2);
const opt = { book: '', loroDir: '', out: '', title: '', assetMode: 'inline', assetDir: '', order: '', inlineMax: '', pathMime: '', inlineMime: '', pathAsset: '', inlineAsset: '', history: 'none', zstdLevel: '3' };
const leaves = [];
for (let i = 0; i < args.length; i++) {
    if (args[i].startsWith('--')) {
        const k = args[i].slice(2).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        opt[k] = args[++i];
    } else leaves.push(args[i]);
}
if (!opt.book || !opt.loroDir || !opt.out || !['inline', 'path'].includes(opt.assetMode) || !['none', 'full', 'zstd'].includes(opt.history)) {
    console.error('usage: export-lit-container.mjs --book BOOK --loro-dir DIR --out FILE [--title TITLE] [--asset-mode inline|path] [--asset-dir DIR] [--inline-max BYTES] [--path-mime a,b] [--inline-mime a,b] [--path-asset id|hash,…] [--inline-asset id|hash,…] [--history none|full|zstd] [--zstd-level N] [--order a,b,c] [leaf…]');
    process.exit(2);
}
opt.loroDir = path.resolve(root, opt.loroDir);
opt.out = path.resolve(root, opt.out);
if (opt.assetDir) opt.assetDir = path.resolve(root, opt.assetDir);

const wasmDir = path.join(web, '../wasm/pkg');
const wasm = await import(pathToFileURL(path.join(wasmDir, 'literate_wasm.js')).href);
await wasm.default({ module_or_path: fs.readFileSync(path.join(wasmDir, 'literate_wasm_bg.wasm')) });

const hashBytes = (bytes) => {
    const bare = wasm.PageHandle.bare();
    try {
        return bare.putBlob(bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes)).slice('blob:'.length);
    } finally {
        bare.free();
    }
};
const utf8 = new TextEncoder();

// The page metadata regex mirrors exportkit's settings secret filter. Page
// metadata is not settings, but the same words mark material an export must
// not carry: keys, tickets, nonces, grants, credentials and sessions.
const SECRETISH = /(?:^|[:._|-])(?:device|person|keycard|keyring|secret|token|ticket|nonce|peern|caps?|grants?|seed|pass(?:word|phrase)?|priv(?:ate)?|auth|cred(?:ential)?s?|session|sig(?:nature)?|key)(?:[:._|-]|$)/i;
// Camera and tool state is where the exporter happened to look, not page
// content. Width/height arrive in canvas; name/kind/version are format or
// source bookkeeping. Custom metadata is exported unless it is secretish.
const VIEW_META = new Set(['height', 'origin_x', 'origin_y', 'pan_x', 'pan_y', 'pen', 'spot', 'version', 'width', 'zoom']);
const unowned = (name) => String(name ?? '').replace(/^nina\//, '');
const jsonMaybe = (s) => {
    try {
        return JSON.parse(s);
    } catch {
        return s;
    }
};

const zstdLevel = Number(opt.zstdLevel || '3');
if (!Number.isInteger(zstdLevel) || zstdLevel < 1 || zstdLevel > 22) throw new Error(`--zstd-level is not 1..22: ${opt.zstdLevel}`);
let zstdReady = null;
async function compressZstd(bytes) {
    zstdReady ??= zstd.init();
    await zstdReady;
    return zstd.compress(bytes, zstdLevel);
}

const loroMode = (bytes) => {
    const b = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    if (b.byteLength < 22 || new TextDecoder().decode(b.slice(0, 4)) !== 'loro') return 0;
    return new DataView(b.buffer, b.byteOffset + 20, 2).getUint16(0, false);
};

function assertSameHistory(h, framed, leaf) {
    const r = wasm.PageHandle.load(framed);
    try {
        for (const method of ['vvJson', 'cardsJson', 'strokesJson', 'layersJson', 'textsJson']) {
            if (h[method]() !== r[method]()) throw new Error(`${leaf}: history rehydration disagrees in ${method}`);
        }
    } finally {
        r.free();
    }
}

function extFor(mime, fallback = 'bin') {
    const table = {
        'image/png': 'png',
        'image/jpeg': 'jpg',
        'image/gif': 'gif',
        'image/svg+xml': 'svg',
        'audio/mpeg': 'mp3',
        'audio/wav': 'wav',
        'text/plain': 'txt',
        'application/json': 'json',
        'application/vnd.nina.ink+json': 'ink.json',
        'application/vnd.nina.loro-history': 'lorohist',
        'application/vnd.nina.loro-history+zstd': 'lorohist.zst',
    };
    return table[mime] ?? fallback;
}

const csv = (s) => String(s ?? '').split(',').map((x) => x.trim()).filter(Boolean);
const mimeHit = (mime, pats) => pats.some((p) => (p.endsWith('/*') ? mime.startsWith(p.slice(0, -1)) : mime === p));
const inlineMax = opt.inlineMax ? Number(opt.inlineMax) : Infinity;
if (opt.inlineMax && !(Number.isFinite(inlineMax) && inlineMax >= 0)) throw new Error(`--inline-max is not a byte count: ${opt.inlineMax}`);
const pathAssets = new Set(csv(opt.pathAsset));
const inlineAssets = new Set(csv(opt.inlineAsset));
const pathMimes = csv(opt.pathMime);
const inlineMimes = csv(opt.inlineMime);

/// The per-asset policy. Explicit asset ids/hashes win, then MIME rules,
/// then the inline byte ceiling, then the command's default mode.
function chooseMode(a) {
    if (inlineAssets.has(a.id) || inlineAssets.has(a.blake3)) return 'inline';
    if (pathAssets.has(a.id) || pathAssets.has(a.blake3)) return 'path';
    if (mimeHit(a.mime, inlineMimes)) return 'inline';
    if (mimeHit(a.mime, pathMimes)) return 'path';
    if (a.bytes > inlineMax) return 'path';
    return opt.assetMode;
}
function policyAsset(a) {
    return { ...a, mode: chooseMode(a) };
}

function addAsset(assets, asset) {
    const old = assets.find((a) => a.blake3 === asset.blake3 && a.mime === asset.mime);
    if (old) {
        old.usedBy.push(...asset.usedBy);
        return old;
    }
    assets.push(asset);
    return asset;
}

function mimeForBlob(text, hash) {
    const esc = hash;
    const re = new RegExp(`(?:^|\\s)((?:image|audio|video|font|model)/[\\w.+-]+)\\s+blob:${esc}`, 'm');
    return re.exec(text)?.[1] ?? 'application/octet-stream';
}

function cardOut(c, index) {
    const out = { kind: c.kind, index, id: c.id, x: c.x, y: c.y, w: c.w, h: c.h };
    if (c.rot) out.rot = c.rot;
    if (c.crop) out.crop = c.crop;
    if (c.m) out.m = c.m;
    if (c.hidden) out.hidden = true;
    if (c.opacity !== undefined && c.opacity !== 1) out.opacity = c.opacity;
    if (c.props && Object.keys(c.props).length) out.props = c.props;
    if (c.script) out.script = c.script;
    return { ...out, text: c.text ?? '' };
}

function orderedLeaves() {
    if (leaves.length) return leaves;
    const files = fs.readdirSync(opt.loroDir).filter((f) => f.endsWith('.loro')).map((f) => f.slice(0, -5));
    const explicit = String(opt.order ?? '').split(',').filter(Boolean);
    const siteOrder = [];
    try {
        const book = JSON.parse(fs.readFileSync(path.join(root, 'vannevar/src/data/book.json'), 'utf8'));
        if (opt.book === 'vannevar' && book.pages) siteOrder.push(...Object.keys(book.pages));
    } catch {}
    const preferred = ['vannevar', ...explicit, ...siteOrder];
    return [...new Set([...preferred.filter((l) => files.includes(l)), ...files.sort()])];
}

const pageList = [];
const assets = [];
const missing = [];
const skippedInternal = [];
for (const [pageIndex, leaf] of orderedLeaves().entries()) {
    const file = path.join(opt.loroDir, `${leaf}.loro`);
    if (!fs.existsSync(file)) throw new Error(`${leaf}: no ${file}`);
    const loroBytes = new Uint8Array(fs.readFileSync(file));
    const h = wasm.PageHandle.load(loroBytes);
    const cards = JSON.parse(h.cardsJson());
    const kept = readingOrder(cards.filter((c) => !c.internal));
    const internalCount = cards.length - kept.length;
    if (internalCount) skippedInternal.push({ page: leaf, cards: internalCount });

    const meta = {};
    for (const k of h.metaKeys().sort()) {
        if (VIEW_META.has(k) || SECRETISH.test(k) || /^(?:mimas|dep)_/.test(k)) continue;
        try {
            const v = h.metaGet(k);
            if (v !== undefined) meta[k] = jsonMaybe(v);
        } catch {
            // metaGet is string-typed; numeric camera/frame slots are not
            // readable through it. canvasRect below carries the frame.
        }
    }
    const sourceName = unowned(meta.name);
    // A container page is namespaced by the book and leaf, not by whichever
    // scratch name a --new draft happened to carry when it was synced.
    const name = leaf === opt.book ? `guide/${leaf}` : `${opt.book}/${leaf}`;
    if (sourceName && sourceName !== name) meta.source_name = sourceName;
    delete meta.name;
    if (meta.kind === 'literate.page') delete meta.kind;
    meta.canvas = Array.from(h.canvasRect());

    const strokes = JSON.parse(h.strokesJson());
    const losses = ['computed-values-not-baked', 'live-sync-identity-omitted', 'undo-manager-provenance-omitted', 'static-reader-not-live'];
    let ink = null;
    if (strokes.length) {
        const data = stableStringify(strokes);
        const bytes = utf8.encode(data);
        const asset = addAsset(assets, policyAsset({
            id: `ink-${leaf}`,
            mime: 'application/vnd.nina.ink+json',
            bytes: bytes.byteLength,
            blake3: hashBytes(bytes),
            encoding: 'utf8',
            data,
            usedBy: [{ page: name, role: 'ink' }],
        }));
        ink = { asset: asset.id, strokes: strokes.length };
        losses.push('ink-preserved-as-data-but-static-reader-does-not-draw-it');
    } else losses.push('ink-none-or-omitted');

    // Optional lossless history. The archive payload is the existing framed
    // Loro stream, not a new CRDT encoding: a shallow source gets its
    // state-at-root base first, then every surviving op as one FastUpdates
    // blob. The readable card export filters secrets and internal cards;
    // this machine layer deliberately does not pretend a lossless oplog can
    // be redacted, so positive modes are explicit exporter choices.
    let history = null;
    if (opt.history !== 'none') {
        const tape = Array.from(h.tapeChunks(300));
        if (!tape.length) throw new Error(`${leaf}: no exportable Loro history frames`);
        const first = new Uint8Array(tape[0][1]);
        const shallow = loroMode(first) === 3;
        const update = new Uint8Array(h.exportSince(new Uint8Array()));
        const parts = shallow ? [first, update] : [update];
        const framed = frameAll(parts);
        assertSameHistory(h, framed, leaf);
        const stored = opt.history === 'zstd' ? new Uint8Array(await compressZstd(framed)) : framed;
        const compressed = opt.history === 'zstd';
        const asset = addAsset(assets, policyAsset({
            id: `history-${leaf}`,
            mime: compressed ? LIT_HISTORY_ZSTD_MIME : LIT_HISTORY_MIME,
            bytes: stored.byteLength,
            blake3: hashBytes(stored),
            encoding: 'base64',
            data: wrapBase64(Buffer.from(stored).toString('base64')),
            history: {
                format: 'loro-frame-stream',
                compression: compressed ? 'zstd' : 'none',
                ...(compressed ? { zstd_level: zstdLevel } : {}),
                representation: shallow ? 'updates+shallow-state-base' : 'updates',
                frames: parts.length,
                shallow_base: shallow,
                base_bytes: shallow ? first.byteLength : 0,
                update_bytes: update.byteLength,
                decoded_bytes: framed.byteLength,
                decoded_blake3: hashBytes(framed),
                tape_chunks: tape.length,
                sensitivity: 'lossless-crdt-history-may-contain-deleted-internal-or-secret-content',
            },
            usedBy: [{ page: name, role: 'history' }],
        }));
        history = { asset: asset.id, shallow_base: shallow, tape_chunks: tape.length };
        if (shallow) losses.push('history-before-shallow-base-unavailable-in-source');
    } else losses.push('loro-history-omitted');

    const outCards = [];
    for (const [index, c] of kept.entries()) {
        outCards.push(cardOut(c, index));
        for (const hash of blobRefs(c.text ?? '')) {
            const bytes = h.blob(`blob:${hash}`);
            if (!bytes) {
                missing.push({ page: name, card: index, blake3: hash });
                continue;
            }
            const mime = mimeForBlob(c.text, hash);
            const copied = new Uint8Array(bytes);
            addAsset(assets, policyAsset({
                id: `blob-${hash.slice(0, 16)}`,
                mime,
                bytes: copied.byteLength,
                blake3: hash,
                encoding: mime.startsWith('text/') || mime.endsWith('+json') ? 'utf8' : 'base64',
                data: mime.startsWith('text/') || mime.endsWith('+json') ? new TextDecoder().decode(copied) : wrapBase64(Buffer.from(copied).toString('base64')),
                usedBy: [{ page: name, card: index, role: c.kind }],
            }));
        }
    }

    const exportHash = hashBytes(utf8.encode(stableStringify(outCards.map((c) => [c.kind, c.text]))));
    pageList.push({
        name,
        index: pageIndex,
        leaf,
        title: typeof meta.title === 'string' ? meta.title : leaf,
        fidelity: 'source',
        meta,
        losses,
        ...(ink ? { ink } : {}),
        ...(history ? { history } : {}),
        cards: outCards,
        loro: { bytes: loroBytes.byteLength, blake3: hashBytes(loroBytes) },
        exportHash,
    });
    h.free();
}

if (missing.length) {
    for (const m of missing) console.error(`missing blob:${m.blake3} used by ${m.page} card ${m.card}`);
    throw new Error(`${missing.length} referenced blob(s) are not in their page documents; refusing a silently incomplete export`);
}

// Path mode writes the bytes the entries reference. The recorded path is
// relative to the `.memex`, exactly as the reader contract resolves it.
if (assets.some((a) => a.mode === 'path')) {
    if (!opt.assetDir) throw new Error('the asset policy chose path mode but no --asset-dir was given');
    fs.mkdirSync(opt.assetDir, { recursive: true });
    for (const a of assets) {
        if (a.mode !== 'path') continue;
        const file = path.join(opt.assetDir, `${a.id}.${extFor(a.mime)}`);
        const bytes = a.encoding === 'utf8' ? utf8.encode(a.data ?? '') : Buffer.from((a.data ?? '').replace(/\s+/g, ''), 'base64');
        fs.writeFileSync(file, bytes);
        a.path = path.relative(path.dirname(opt.out), file).split(path.sep).join('/');
        delete a.data;
        delete a.encoding;
    }
}

const manifest = {
    format: LIT_CONTAINER_FORMAT,
    version: LIT_CONTAINER_VERSION,
    book: opt.book,
    title: opt.title || opt.book,
    exported_at: new Date().toISOString(),
    exported_by: 'host/web/scripts/export-lit-container.mjs',
    source: {
        kind: 'loro-sync-documents',
        directory: path.relative(root, opt.loroDir).split(path.sep).join('/'),
        pages: pageList.length,
    },
    fidelity: {
        level: 'source',
        cards: 'source-text+spatial-metadata',
        media: 'asset-map',
        ink: assets.some((a) => a.mime === 'application/vnd.nina.ink+json') ? 'preserved-as-json-assets' : 'none-present-or-omitted',
        computed: 'not-baked',
        history: opt.history === 'none' ? 'omitted' : opt.history === 'zstd' ? 'loro-frame-stream+zstd' : 'loro-frame-stream',
        liveness: 'not-live',
    },
    media_policy: {
        default_mode: opt.assetMode,
        inline_max: Number.isFinite(inlineMax) ? inlineMax : null,
        path_mime: pathMimes,
        inline_mime: inlineMimes,
        path_asset: [...pathAssets],
        inline_asset: [...inlineAssets],
    },
    history_policy: opt.history === 'none' ? { mode: 'none' } : {
        mode: opt.history,
        format: 'loro-frame-stream',
        zstd_level: opt.history === 'zstd' ? zstdLevel : null,
        sensitivity: 'positive modes copy surviving CRDT history wholesale, including deleted/internal/secret content that the readable export filters',
    },
    pages: pageList.map((p) => ({
        name: p.name,
        leaf: p.leaf,
        title: p.title,
        cards: p.cards.length,
        export_hash: p.exportHash,
        loro_bytes: p.loro.bytes,
        loro_blake3: p.loro.blake3,
        ...(p.ink ? { ink_asset: p.ink.asset, ink_strokes: p.ink.strokes } : {}),
        ...(p.history ? { history_asset: p.history.asset, history_shallow_base: p.history.shallow_base, history_tape_chunks: p.history.tape_chunks } : {}),
    })),
    assets: assets.map(({ data: _data, ...a }) => a),
    losses: [
        'interactivity-and-live-evaluation',
        'sync-and-crdt-identity',
        'permissions-capabilities-and-secrets',
        'computed-values-not-baked',
        ...(opt.history === 'none' ? ['loro-history'] : []),
        'ink-not-drawn-by-the-slice-1-static-reader',
        'spatial-layout-recorded-as-metadata-but-rendered-as-document-flow',
    ],
    skipped_internal_cards: skippedInternal,
};
for (const p of pageList) {
    delete p.loro;
    delete p.exportHash;
}
const container = { manifest, pages: pageList, assets };
const text = serializeLitContainer(container);
fs.mkdirSync(path.dirname(opt.out), { recursive: true });
fs.writeFileSync(opt.out, text);
console.log(JSON.stringify({ out: path.relative(root, opt.out), bytes: Buffer.byteLength(text), pages: pageList.length, cards: pageList.reduce((n, p) => n + p.cards.length, 0), assets: assets.length, assetMode: opt.assetMode }));
