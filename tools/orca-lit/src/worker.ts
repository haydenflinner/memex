// The plugin's Node worker: it holds Nina's typesetter and bakes the
// cards the editor frame asks for. The frame is sandboxed (no network,
// 16 MiB a WASM file), so the typesetter runs here, where the module
// loads from the plugin's own `dist/` like tools/checkpage.mjs loads it.
//
// Frame → worker messages are capped at 64 KiB, so a file arrives in
// parts (`lit.put`). Answers are capped at 1 MiB. `lit.bake` therefore
// carries only small picture metadata; each picture is an artifact whose
// chunks the frame fetches with `lit.art`.
import type { OrcaWorkerApi } from 'orca/worker';
import { readFileSync, existsSync, statSync, realpathSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { createHash } from 'node:crypto';
import { dirname, join, resolve, extname, sep, isAbsolute } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ContainerBake, PageBake, imageSpec, type ArtifactEncoding, type ArtifactRef, type Baked, type Typesetter, type ViewCard } from './render.ts';
import { assetByHash, isLitContainer, parseLitContainer, type LitAsset, type LitContainer } from '../../../host/web/src/litcontainer.ts';
import { blake3 } from '../../../host/web/src/blake3.ts';
// The wasm-bindgen glue of host/typeset-wasm; build.mjs bundles it.
import * as tsGlue from '../../../host/typeset-wasm/pkg/literate_typeset_wasm.js';

const here = dirname(fileURLToPath(import.meta.url));
/// What one `lit.bake` answer may carry, in JSON characters. Orca caps an
/// answer at 1 MiB, and a structured clone counts a string's UTF-16
/// bytes, two per character, so a batch stays under half of that.
export const BATCH_BYTES = 480 * 1024;
/// What one artifact chunk carries. At UTF-16 this is 360 KiB, safely
/// under the 1 MiB answer cap even with JSON punctuation.
export const ART_CHUNK_CHARS = 180 * 1024;
/// How long one `lit.bake` may typeset before it answers.
const BATCH_MS = 2500;
/// A standalone image may be large, but not unbounded. This is a reader,
/// not a filesystem copy service.
const IMAGE_BYTES_MAX = 16 * 1024 * 1024;

let typesetter: Typesetter | null = null;
export function loadTypesetter(dir = here): Typesetter {
    if (typesetter) return typesetter;
    const gz = join(dir, 'typeset.wasm.gz');
    const raw = join(dir, 'typeset.wasm');
    const bytes = existsSync(gz) ? gunzipSync(readFileSync(gz)) : readFileSync(raw);
    (tsGlue as unknown as { initSync(a: { module: Uint8Array }): void }).initSync({ module: bytes });
    typesetter = tsGlue as unknown as Typesetter;
    return typesetter;
}

type Upload = { parts: string[]; got: number };
const uploads = new Map<string, Upload>();
const pages = new Map<string, PageBake | ContainerBake>();
const cache = new Map<string, Baked>();

type Artifact = ArtifactRef & { text: string };
const artifacts = new Map<string, Artifact>();
const b64Bytes = (text: string) => Buffer.from(text.replace(/\s+/g, ''), 'base64').length;

/// Store one picture by content hash. Repeated identical cards name the
/// same artifact, so transport and worker memory are shared. The artifact
/// keeps only text (SVG source, or base64 for bytes); binary decoding is
/// the frame's job.
export function registerArtifact(text: string, mime: string, encoding: ArtifactEncoding = 'utf8'): ArtifactRef {
    const id = createHash('sha256').update(`${encoding}\0${mime}\0`).update(text).digest('hex').slice(0, 32);
    const old = artifacts.get(id);
    if (old) {
        artifacts.delete(id);
        artifacts.set(id, old);
        const { text: _text, ...ref } = old;
        return ref;
    }
    const bytes = encoding === 'base64' ? b64Bytes(text) : Buffer.byteLength(text, 'utf8');
    const a: Artifact = { id, mime, encoding, bytes, chunks: Math.max(1, Math.ceil(text.length / ART_CHUNK_CHARS)), text };
    artifacts.set(id, a);
    while (artifacts.size > 256) artifacts.delete(artifacts.keys().next().value!);
    const { text: _text, ...ref } = a;
    return ref;
}

/// One bounded artifact chunk. The id is content-addressed, so a caller
/// cannot use part numbers to roam the worker's memory or filesystem.
export function art(id: string, part: number) {
    if (!/^[0-9a-f]{32}$/.test(id) || !Number.isInteger(part) || part < 0) throw Object.assign(new Error('bad artifact part'), { code: 'invalid_params' });
    const a = artifacts.get(id);
    if (!a || part >= a.chunks) throw Object.assign(new Error(`no artifact ${id}/${part}`), { code: 'invalid_params' });
    return { id, part, chunks: a.chunks, mime: a.mime, encoding: a.encoding, bytes: a.bytes, text: a.text.slice(part * ART_CHUNK_CHARS, (part + 1) * ART_CHUNK_CHARS) };
}

export function put(doc: string, i: number, n: number, text: string): { complete: boolean } {
    if (!/^[\w-]{1,64}$/.test(doc) || !(n >= 1 && n <= 400) || !(i >= 0 && i < n)) throw Object.assign(new Error('bad part'), { code: 'invalid_params' });
    let u = uploads.get(doc);
    if (!u || u.parts.length !== n) {
        u = { parts: new Array(n).fill(null), got: 0 };
        uploads.set(doc, u);
    }
    if (u.parts[i] === null) u.got++;
    u.parts[i] = text;
    return { complete: u.got === n };
}

const IMAGE_MIME: Record<string, string> = {
    '.png': 'image/png',
    '.jpg': 'image/jpeg',
    '.jpeg': 'image/jpeg',
    '.gif': 'image/gif',
    '.webp': 'image/webp',
    '.avif': 'image/avif',
    '.svg': 'image/svg+xml',
};
const badB64 = (s: string) => !/^[A-Za-z0-9+/]+={0,2}$/.test(s) || s.length % 4 === 1;

function unavailable(card: ViewCard, form: string, why: string) {
    card.image = { form, unavailable: why };
    card.note = 'image unavailable';
}

/// Resolve the image forms a standalone file can honestly resolve. A
/// relative path may resolve only beneath the document's own directory;
/// symlink escapes are rejected by comparing real paths. Named assets,
/// content blobs and remote URLs belong to Nina's live/content layers and
/// are placeholders here rather than pretend pictures.
function resolveImages(page: PageBake, base?: string) {
    let root: string | null = null;
    if (base) {
        try {
            root = realpathSync(resolve(base));
        } catch {
            root = null;
        }
    }
    for (const card of page.cards) {
        if (card.kind !== 'image') continue;
        const spec = imageSpec(card.source);
        card.image = { form: spec.form };
        if (spec.form === 'embedded') {
            if (badB64(spec.data)) unavailable(card, spec.form, 'the embedded image payload is not valid base64');
            else if (b64Bytes(spec.data) > IMAGE_BYTES_MAX) unavailable(card, spec.form, 'the embedded image is over the reader’s 16 MiB limit');
            else card.image = { form: spec.form, artifact: registerArtifact(spec.data, spec.mime, 'base64') };
        } else if (spec.form === 'path') {
            if (!root) unavailable(card, spec.form, 'the document path is unavailable, so a relative image cannot be resolved');
            else if (isAbsolute(spec.path)) unavailable(card, spec.form, 'absolute image paths are outside the reader’s standalone-file boundary');
            else {
                const mime = IMAGE_MIME[extname(spec.path).toLowerCase()];
                try {
                    const real = realpathSync(resolve(root, spec.path));
                    if (!(real === root || real.startsWith(root + sep))) throw new Error('path escapes the document directory');
                    if (!mime) throw new Error('not a supported image extension');
                    if (statSync(real).size > IMAGE_BYTES_MAX) throw new Error('image is over the reader’s 16 MiB limit');
                    const bytes = readFileSync(real);
                    card.image = { form: spec.form, artifact: registerArtifact(bytes.toString('base64'), mime, 'base64') };
                    card.note = 'image';
                } catch (e) {
                    unavailable(card, spec.form, e instanceof Error ? e.message : String(e));
                }
            }
        } else if (spec.form === 'blob') unavailable(card, spec.form, 'blob content hashes need Nina’s content store, which a standalone file does not carry');
        else if (spec.form === 'url') unavailable(card, spec.form, 'remote image URLs are not fetched by this offline read-only view');
        else unavailable(card, spec.form, 'a bare asset name refers to the live page’s image table, not to bytes inside the standalone file');
    }
}

const bytesOfAsset = (a: LitAsset): Buffer =>
    a.encoding === 'utf8' ? Buffer.from(a.data ?? '', 'utf8') : Buffer.from((a.data ?? '').replace(/\s+/g, ''), 'base64');

function pinDrift(bytes: Buffer, asset: LitAsset): string | undefined {
    const got = blake3(new Uint8Array(bytes));
    return got === asset.blake3 ? undefined : `drift: export pinned BLAKE3 ${asset.blake3.slice(0, 12)}…, current file is ${got.slice(0, 12)}…`;
}

function readContainerPath(card: ViewCard, asset: LitAsset | undefined, specPath: string, root: string | null) {
    if (!root) return unavailable(card, 'path', 'the document path is unavailable, so a relative image cannot be resolved');
    try {
        const file = realpathSync(resolve(root, specPath));
        if (statSync(file).size > IMAGE_BYTES_MAX) throw new Error('image is over the reader’s 16 MiB limit');
        const bytes = readFileSync(file);
        const mime = asset?.mime ?? IMAGE_MIME[extname(file).toLowerCase()];
        if (!mime?.startsWith('image/')) throw new Error('not a supported image file');
        const warning = asset ? pinDrift(bytes, asset) : 'unpinned path: the manifest carries no export-time hash for this reference';
        card.image = {
            form: 'path',
            artifact: registerArtifact(bytes.toString('base64'), mime, 'base64'),
            ...(warning ? { warning } : {}),
        };
        card.note = warning ? 'image drift warning' : 'image';
    } catch (e) {
        unavailable(card, 'path', e instanceof Error ? e.message : String(e));
    }
}

/// Resolve image cards in a container. Blob tokens are content addresses
/// into the manifest's asset table; path mode reads beside the `.memex` and
/// verifies the export-time BLAKE3. A mismatch is visible drift, not a
/// refusal: the current bytes still mount.
function resolveContainerImages(page: ContainerBake, base?: string) {
    const assets = assetByHash(page.container);
    let root: string | null = null;
    if (base) {
        try {
            root = realpathSync(resolve(base));
        } catch {
            root = null;
        }
    }
    for (const card of page.cards) {
        if (card.kind !== 'image') continue;
        const spec = imageSpec(card.source);
        card.image = { form: spec.form };
        if (spec.form === 'embedded') {
            const data = spec.data.replace(/\s+/g, '');
            if (badB64(data)) unavailable(card, spec.form, 'the embedded image payload is not valid base64');
            else if (b64Bytes(data) > IMAGE_BYTES_MAX) unavailable(card, spec.form, 'the embedded image is over the reader’s 16 MiB limit');
            else card.image = { form: spec.form, artifact: registerArtifact(data, spec.mime, 'base64') };
        } else if (spec.form === 'blob') {
            const hash = spec.token.slice('blob:'.length);
            const asset = assets.get(hash);
            if (!asset) unavailable(card, spec.form, 'the container asset table has no entry for this blob hash');
            else if (asset.mode === 'inline') {
                const bytes = bytesOfAsset(asset);
                if (blake3(new Uint8Array(bytes)) !== asset.blake3) unavailable(card, spec.form, 'the inline asset bytes do not match their export hash; the container is malformed');
                else if (!asset.mime.startsWith('image/')) unavailable(card, spec.form, `the asset is ${asset.mime}, not an image`);
                else if (bytes.length > IMAGE_BYTES_MAX) unavailable(card, spec.form, 'the image is over the reader’s 16 MiB limit');
                else {
                    const encoding = asset.encoding === 'utf8' ? 'utf8' : 'base64';
                    const text = encoding === 'utf8' ? bytes.toString('utf8') : bytes.toString('base64');
                    card.image = { form: spec.form, artifact: registerArtifact(text, asset.mime, encoding) };
                }
            } else readContainerPath(card, asset, asset.path ?? '', root);
        } else if (spec.form === 'path') {
            const want = spec.path.replace(/^\.\//, '');
            const asset = page.container.assets.find((a) => a.mode === 'path' && (a.path ?? '').replace(/^\.\//, '') === want);
            readContainerPath(card, asset, spec.path, root);
        } else if (spec.form === 'url') unavailable(card, spec.form, 'remote image URLs are not fetched by this offline read-only view');
        else unavailable(card, spec.form, 'a bare asset name refers to the live page’s image table, not to bytes inside the container');
    }
}

export function open(doc: string, base?: string, ts = loadTypesetter()) {
    const u = uploads.get(doc);
    if (!u || u.got !== u.parts.length) throw Object.assign(new Error(`document ${doc} is not complete`), { code: 'invalid_params' });
    uploads.delete(doc);
    const text = u.parts.join('');
    const page = isLitContainer(text) ? new ContainerBake(parseLitContainer(text), ts, cache, registerArtifact) : new PageBake(text, ts, cache, registerArtifact);
    if (page instanceof ContainerBake) resolveContainerImages(page, base);
    else resolveImages(page, base);
    pages.set(doc, page);
    while (pages.size > 8) pages.delete(pages.keys().next().value!);
    return { cards: page.cards };
}

export function bake(doc: string, from: number) {
    const page = pages.get(doc);
    if (!page) throw Object.assign(new Error(`no open document ${doc}`), { code: 'invalid_params' });
    const out: Baked[] = [];
    let bytes = 0;
    const t0 = Date.now();
    let i = from;
    for (; i < page.cards.length; i++) {
        if (!page.cards[i].typeset) continue;
        const b = page.bake(i);
        const size = JSON.stringify(b).length;
        if (out.length && bytes + size > BATCH_BYTES) break;
        out.push(b);
        bytes += size;
        if (Date.now() - t0 > BATCH_MS) {
            i++;
            break;
        }
    }
    return { baked: out, next: i < page.cards.length ? i : null };
}

/// Orca accepts only strict JSON from a handler: a field set to
/// `undefined` makes the whole answer "non-JSON". Round-trip every answer.
const json = <T>(v: T): T => JSON.parse(JSON.stringify(v));

export default function activate(orca: OrcaWorkerApi): void {
    orca.panels.handle('lit.put', (a: { doc: string; i: number; n: number; text: string }) => json(put(a.doc, a.i, a.n, a.text)));
    orca.panels.handle('lit.open', (a: { doc: string; base?: string }) => json(open(a.doc, a.base)));
    orca.panels.handle('lit.bake', (a: { doc: string; from: number }) => json(bake(a.doc, a.from)));
    orca.panels.handle('lit.art', (a: { id: string; part: number }) => json(art(a.id, a.part)));
}
