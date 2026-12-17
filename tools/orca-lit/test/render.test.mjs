// The bundled worker renders real `.memex` files from the repo the way the
// editor frame drives it: the text in parts, open, baked batches, then
// out-of-line picture artifact chunks.
//
//   node tools/orca-lit/build.mjs && node --test tools/orca-lit/test/
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync, mkdtempSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { serializeLitContainer } from '../../../host/web/src/litcontainer.ts';
import { blake3 } from '../../../host/web/src/blake3.ts';

const here = dirname(fileURLToPath(import.meta.url));
const lessons = join(here, '..', '..', '..', 'host', 'web', 'lessons');
const w = await import(join(here, '..', 'dist', 'worker.mjs'));

/// What the frame does: parts of 15000 characters, open, bake to the end.
function drive(text, doc, base) {
    const PART = 15000;
    const n = Math.max(1, Math.ceil(text.length / PART));
    for (let i = n - 1; i >= 0; i--) w.put(doc, i, n, text.slice(i * PART, (i + 1) * PART)); // any order
    const { cards } = w.open(doc, base);
    // Orca refuses a handler answer that is not strict JSON (no undefined)
    const strict = (v) => v === null || ['string', 'number', 'boolean'].includes(typeof v) || (Array.isArray(v) ? v.every(strict) : typeof v === 'object' && Object.values(v).every(strict));
    assert.ok(strict(cards), 'lit.open answers strict JSON');
    const baked = [];
    const responses = [];
    let from = 0;
    let batches = 0;
    while (from !== null) {
        const r = w.bake(doc, from);
        const bytes = JSON.stringify(r).length;
        // two bytes a character in a structured clone, under Orca's 1 MiB cap
        assert.ok(bytes * 2 < 1024 * 1024, `a batch is ${bytes} JSON characters, over Orca's 1 MiB answer cap as UTF-16`);
        assert.ok(bytes <= w.BATCH_BYTES, `a batch is over the reader's own ${w.BATCH_BYTES}-character batch bound`);
        baked.push(...r.baked);
        responses.push(r);
        from = r.next;
        batches++;
    }
    return { cards, baked, batches, responses };
}

/// What the frame does with one artifact reference: bounded answers,
/// concatenated only after every chunk arrives.
function artText(ref) {
    assert.ok(ref, 'missing artifact reference');
    const parts = [];
    for (let part = 0; part < ref.chunks; part++) {
        const r = w.art(ref.id, part);
        const bytes = JSON.stringify(r).length;
        assert.ok(bytes * 2 < 1024 * 1024, `artifact chunk ${part} is over Orca's 1 MiB answer cap as UTF-16`);
        assert.equal(r.part, part);
        assert.equal(r.chunks, ref.chunks);
        assert.equal(r.mime, ref.mime);
        assert.equal(r.encoding, ref.encoding);
        parts.push(r.text);
    }
    return parts.join('');
}
const svgOf = (b) => artText(b.artifact);

test('the devlog page: prose and code typeset, data as tables', () => {
    const text = readFileSync(join(lessons, 'devlog-durable-action-2026-12-04.memex'), 'utf8');
    const { cards, baked } = drive(text, 'devlog');
    const kinds = cards.map((c) => c.kind);
    assert.ok(kinds.includes('prose'));
    assert.equal(kinds.filter((k) => k === 'data').length, 2);
    const typeset = cards.filter((c) => c.typeset);
    assert.equal(baked.length, typeset.length, 'every typeset card is baked once');
    for (const b of baked) {
        assert.equal(b.error, undefined, `card ${b.i}: ${b.error}`);
        assert.match(svgOf(b), /^<svg[\s>]/);
        assert.ok(b.h > 0);
    }
    const survey = cards.find((c) => c.kind === 'data');
    assert.match(survey.html, /<table>.*<th>action<\/th>/s);
    assert.match(survey.html, /foreman loop/);
});

test('a page with Nina code: the code card is typeset by the print highlighter', () => {
    const text = readFileSync(join(lessons, 'wost.memex'), 'utf8');
    const { cards, baked, batches } = drive(text, 'wost');
    const code = cards.filter((c) => c.kind === 'code');
    assert.ok(code.length > 3);
    const byI = new Map(baked.map((b) => [b.i, b]));
    for (const c of code) assert.match(svgOf(byI.get(c.i)), /^<svg/, `code card ${c.i}: ${byI.get(c.i)?.error}`);
    const failed = baked.filter((b) => b.error);
    assert.ok(failed.length <= 1, `typeset errors: ${failed.map((b) => `${b.i}: ${b.error}`).join(' | ')}`);
    assert.ok(batches >= 1);
});

test('a large file arrives in parts and bakes in batches under the cap', () => {
    const text = readFileSync(join(lessons, 'build-your-own-paint.memex'), 'utf8');
    assert.ok(text.length > 15000, 'the fixture needs more than one part');
    const { cards, baked } = drive(text, 'paint');
    assert.equal(baked.length, cards.filter((c) => c.typeset).length);
});

test('concept-build-ledger: an over-cap picture is chunked and reassembled', () => {
    const text = readFileSync(join(lessons, 'concept-build-ledger.memex'), 'utf8');
    const { cards, baked } = drive(text, 'build-ledger');
    const typeset = cards.filter((c) => c.typeset);
    assert.equal(baked.length, typeset.length);
    const failed = baked.filter((b) => b.error);
    assert.deepEqual(failed.map((b) => `${b.i}: ${b.error}`), []);
    const refs = baked.map((b) => b.artifact).filter(Boolean);
    const big = refs.find((r) => r.bytes > w.BATCH_BYTES);
    assert.ok(big, `expected a card picture over ${w.BATCH_BYTES} bytes; sizes ${refs.map((r) => r.bytes).sort((a, b) => b - a).slice(0, 5).join(',')}`);
    assert.ok(big.chunks > 1, 'the large picture really crosses the chunk boundary');
    const svg = artText(big);
    assert.match(svg, /^<svg[\s>]/);
    assert.equal(Buffer.byteLength(svg, 'utf8'), big.bytes);
    assert.ok(!baked.some((b) => 'svg' in b), 'no bake answer carries an inline SVG');
});

test('a second open of the same text hits the cache', () => {
    const text = readFileSync(join(lessons, 'devlog-durable-action-2026-12-04.memex'), 'utf8');
    const t0 = performance.now();
    drive(text, 'devlog-again');
    assert.ok(performance.now() - t0 < 500, 'a cached page re-renders without the typesetter');
});

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';

test('image cards resolve embedded bytes and relative files, with honest placeholders', () => {
    const root = mkdtempSync(join(tmpdir(), 'orca-lit-images-'));
    const docs = join(root, 'docs');
    mkdirSync(docs);
    writeFileSync(join(docs, 'tiny.png'), Buffer.from(PNG, 'base64'));
    writeFileSync(join(root, 'outside.png'), Buffer.from(PNG, 'base64'));
    const text = [
        '```image\ntiny.png\n```',
        '```image\nembedded\nimage image/png ' + PNG + '\n```',
        '```image\nnamed-asset\n```',
        '```image\nblobbed\nimage image/png blob:abc123\n```',
        '```image\nremote\nimage-url https://example.invalid/x.png\n```',
        '```image\n../outside.png\n```',
    ].join('\n\n');
    const { cards } = drive(text, 'images', docs);
    const images = cards.filter((c) => c.kind === 'image');
    assert.equal(images.length, 6);
    assert.equal(images[0].image.form, 'path');
    assert.equal(images[0].image.artifact.bytes, Buffer.from(PNG, 'base64').length);
    assert.equal(artText(images[0].image.artifact), PNG);
    assert.equal(images[1].image.form, 'embedded');
    assert.equal(artText(images[1].image.artifact), PNG);
    assert.match(images[2].image.unavailable, /live page’s image table/);
    assert.match(images[3].image.unavailable, /content store/);
    assert.match(images[4].image.unavailable, /not fetched/);
    assert.match(images[5].image.unavailable, /escapes the document directory/);
    assert.equal(images[5].image.artifact, undefined);
});

test('markdown loses scripts and handlers', async () => {
    const text = 'Some prose.\n\n```markdown\n# Hi\n<script>alert(1)</script>\n<a href="javascript:x()" onclick="y()">x</a>\n```\n';
    const { cards } = drive(text, 'md');
    const md = cards.find((c) => c.kind === 'markdown');
    assert.doesNotMatch(md.html, /<script|onclick|javascript:/i);
    assert.match(md.html, /<h1/);
});


function containerFixture({ pngBytes, recorded = blake3(pngBytes), mode = 'path', inlinePng = pngBytes }) {
    const asset = {
        id: 'header',
        mode,
        mime: 'image/png',
        bytes: pngBytes.length,
        blake3: recorded,
        ...(mode === 'path' ? { path: '../assets/header.png' } : { encoding: 'base64', data: Buffer.from(inlinePng).toString('base64') }),
    };
    if (mode === 'inline') asset.bytes = inlinePng.length;
    return serializeLitContainer({
        manifest: {
            format: 'lit-container',
            version: 1,
            book: 'imgbook',
            title: 'Image book',
            pages: [{ name: 'imgbook/index', leaf: 'index', title: 'Images', cards: 2 }],
            assets: [{ ...asset, data: undefined }],
        },
        pages: [
            {
                name: 'imgbook/index',
                leaf: 'index',
                index: 0,
                title: 'Images',
                cards: [
                    { kind: 'prose', index: 0, text: '= Images\n\nA pinned picture.' },
                    { kind: 'image', index: 1, text: `header\nimage image/png blob:${recorded}` },
                ],
            },
        ],
        assets: [asset],
    });
}

test('a container resolves a ../ path asset, warns on drift, and refuses malformed inline bytes', () => {
    const root = mkdtempSync(join(tmpdir(), 'orca-lit-container-'));
    const docs = join(root, 'docs');
    mkdirSync(docs);
    mkdirSync(join(root, 'assets'));
    const png = Buffer.from(PNG, 'base64');
    writeFileSync(join(root, 'assets', 'header.png'), png);
    const pinned = blake3(png);

    const good = drive(containerFixture({ pngBytes: png }), 'container-good', docs);
    const img = good.cards.find((c) => c.kind === 'image');
    assert.equal(img.page.name, 'imgbook/index');
    assert.equal(img.image.form, 'path');
    assert.equal(img.image.warning, undefined);
    assert.equal(artText(img.image.artifact), PNG);

    const other = Buffer.from(png);
    other[other.length - 1] ^= 1;
    writeFileSync(join(root, 'assets', 'header.png'), other);
    const drifted = drive(containerFixture({ pngBytes: png }), 'container-drift', docs);
    const drift = drifted.cards.find((c) => c.kind === 'image');
    assert.match(drift.image.warning, /^drift: export pinned BLAKE3/);
    assert.ok(drift.image.artifact, 'drift warns but still mounts the current bytes');

    const malformed = drive(containerFixture({ pngBytes: png, recorded: pinned, mode: 'inline', inlinePng: other }), 'container-malformed', docs);
    const bad = malformed.cards.find((c) => c.kind === 'image');
    assert.match(bad.image.unavailable, /malformed/);
});

test('the exported vannevar container opens as pages of readable cards', () => {
    const text = readFileSync(join(here, '..', '..', '..', 'vannevar', 'export', 'vannevar.memex'), 'utf8');
    const { cards, baked } = drive(text, 'vannevar-container', join(here, '..', '..', '..', 'vannevar', 'export'));
    assert.equal(cards.length, 91);
    assert.equal(new Set(cards.map((c) => c.page?.name)).size, 16);
    assert.equal(cards[0].page.name, 'guide/vannevar');
    assert.ok(cards.some((c) => c.kind === 'data'), 'data cards survive');
    assert.ok(cards.some((c) => c.kind === 'code'), 'code cards survive');
    assert.equal(baked.length, cards.filter((c) => c.typeset).length);
    const failed = baked.filter((b) => b.error);
    // vannevar/infra is a draft whose source carries an unescaped `$20k`;
    // Typst reads `$` as math. The reader honestly falls back to source for
    // that one card rather than rewriting the exported bytes. If the source
    // is repaired upstream this test still passes; no other card may fail.
    const unexpected = failed.filter((b) => !(b.i === 87 && b.error === 'unclosed delimiter'));
    assert.deepEqual(unexpected.map((b) => `${b.i}: ${b.error}`), []);
    assert.ok(failed.length <= 1, `too many typeset failures: ${failed.map((b) => b.i).join(',')}`);
});

test('an incomplete upload is refused, not rendered', () => {
    w.put('half', 0, 2, 'abc');
    assert.throws(() => w.open('half'), /not complete/);
});
