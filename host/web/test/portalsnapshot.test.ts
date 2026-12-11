import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { encodePinVv } from '../src/pinlink.ts';
import {
    PORTAL_SNAPSHOT_MIME, applySnapshotRedactions, buildPortalSnapshotDraft, finalizePortalSnapshot,
    fitSnapshotForTransport, formatPortalSnapshotMarkdown, formatPortalSnapshotSummary, parsePortalSnapshot,
    serializePortalSnapshot, snapshotPreviewScale, snapshotProvenanceLabel, type PortalSnapshot, type PortalSnapshotAttachment,
} from '../src/portalsnapshot.ts';

const pin = encodePinVv(new Uint8Array([0, 1, 255]));
const release = { releasedAt: 12345, releasedBy: 'Hayden', destinationAudience: 'note recipients' };
const preview: NonNullable<PortalSnapshot['preview']> = {
    mime: 'image/png', width: 1, height: 1,
    dataUrl: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aR1sAAAAASUVORK5CYII=',
};
const color: [number, number, number, number] = [0, 0, 0, 1];

test('preview content fits within either limiting edge without upscaling', () => {
    assert.equal(snapshotPreviewScale(640, 130, 384, 384), 0.6);
    assert.equal(snapshotPreviewScale(300, 600, 320, 150), 0.25);
    assert.equal(snapshotPreviewScale(100, 70, 320, 150), 1);
});

test('the read-only portal frame offers the snapshot action', () => {
    const app = readFileSync(new URL('../src/App.svelte', import.meta.url), 'utf8');
    const portal = app.match(/\{:else if card\.kind === 'portal'\}([\s\S]*?)<input\s+class="imagename"/)?.[1] ?? '';
    assert.match(portal, /\{#if !cardEditing\(card.id\)\}[\s\S]*?class="portaltag portal-snapshot-action"[\s\S]*?snapshotPortal\(card\)[\s\S]*?>Snapshot portal<\/button>/);
});

function fixture(cropped = true) {
    return buildPortalSnapshotDraft({
        provenance: { sourceRef: 'notes', sourcePageId: 'stable-id', sourceTitle: 'Notes', pin, sourceAudience: 'unknown' },
        bounds: { x: -20, y: -20, w: 200, h: 200 },
        view: cropped ? { x: 0, y: 0, w: 100, h: 100 } : undefined,
        cards: [
            { id: 'in', kind: 'code', bounds: { x: 8, y: 12, w: 30, h: 20 }, title: 'A title', source: 'let x = 1\n```\n<script>', output: '1' },
            { id: 'out', kind: 'code', bounds: { x: 100, y: 0, w: 30, h: 30 }, source: 'off-frame' },
            { id: 'edge', kind: 'code', bounds: { x: 10, y: 80, w: 30, h: 30 }, source: 'visible\nprivate', output: 'private output', excerpt: 'visible' },
            { id: 'portal', kind: 'portal', bounds: { x: 55, y: 10, w: 20, h: 20 }, source: 'nested payload', output: 'nested result', title: 'nested title', nestedPortalRef: 'other' },
        ],
        canvasText: [{ id: 'label', text: 'seen', x: 9, y: 25 }, { id: 'outside', text: 'off-frame', x: 120, y: 10 }],
        ink: [
            { id: 'crossing', points: [[-10, 50.12], [10.11, 50.12], [10.12, 50.12], [120, 50.12]], size: 1, color, erase: false },
            { id: 'outside', points: [[-2, -3], [-2, -1]], size: 1, color, erase: false },
            { id: 'hidden', points: [[10, 20], [30, 40]], hidden: true, size: 1, color, erase: false },
        ],
        preview,
    });
}

// r[verify comp.release.transform]
test('hiding a layer discards captured pixels even if there are no semantic records in the crop', () => {
    const draft = fixture();
    draft.content.ink = [];
    draft.content.canvasText = [];
    for (const opts of [{ hideInk: true }, { hideCanvasText: true }]) {
        const redacted = applySnapshotRedactions(draft, { ...opts, includePreview: true });
        assert.equal(finalizePortalSnapshot(redacted, release).preview, undefined);
        assert.equal(redacted.provenance.transform, 'crop+redact');
    }
});

// r[verify comp.release.transform]
test('edge-crossing canvas text is an excerpt unless the sender selects the full label', () => {
    const draft = buildPortalSnapshotDraft({
        provenance: fixture().provenance, bounds: { x: -50, y: 0, w: 200, h: 50 },
        view: { x: 0, y: 0, w: 100, h: 50 }, cards: [], ink: [],
        canvasText: [
            { id: 'right', text: 'AB private', x: 94, y: 10, size: 5 },
            { id: 'left', text: 'off-edge', x: -5, y: 10, size: 5 },
            { id: 'inside', text: 'all', x: 20, y: 10, size: 5 },
            { id: 'proportional', text: 'fits', x: 87, y: 10, size: 5 },
            { id: 'measured', text: 'ii[[private|i]]WW', displayText: 'iiiWW', x: 94, y: 10, size: 8,
                measureWidth: text => Array.from(text).reduce((width, glyph) => width + (glyph === 'i' ? 1 : 4), 0) },
        ],
    });
    const clipped = finalizePortalSnapshot(draft, release);
    assert.deepEqual(clipped.content.canvasText.map(({ text, clipped }) => [text, clipped]),
        [['AB', true], ['', true], ['all', undefined], ['fits', undefined], ['iii', true]]);
    assert.doesNotMatch(serializePortalSnapshot(clipped), /private|off-edge|canvasEdgeText|measureWidth|displayText/);
    const full = applySnapshotRedactions(draft, { fullCanvasText: ['right'] });
    assert.equal(finalizePortalSnapshot(full, release).content.canvasText[0].text, 'AB private');
    assert.deepEqual(parsePortalSnapshot(serializePortalSnapshot(clipped)), clipped);
    assert.equal(applySnapshotRedactions(full, { fullCanvasText: [] }).content.canvasText[0].text, 'AB');
});

test('technical provenance is behind a collapsed disclosure within the inspector', () => {
    const card = readFileSync(new URL('../src/components/PortalSnapshotCard.svelte', import.meta.url), 'utf8');
    assert.doesNotMatch(card.match(/<header[\s\S]*?<\/header>/)?.[0] ?? '', /p\.(pin|sourcePageId|sourceAudience)/);
    assert.match(card, /<summary>Inspect semantic content<\/summary>\s*<details class="snapshot-details">\s*<summary>Snapshot details<\/summary>[\s\S]*?\{p.sourcePageId[\s\S]*?\{p.pin[\s\S]*?\{p.sourceAudience[\s\S]*?<\/details>/);
});

test('the bake only fits fully selected cards and measures unsqueezed excerpts', () => {
    const bake = readFileSync(new URL('../src/app/portals.gen.ts', import.meta.url), 'utf8');
    assert.match(bake, /const fitText = snapshotLines && \(!view \|\| snapshotFrameContains\(/);
    assert.match(bake, /width: fitText \? Math\.max\(1, c\.w - 20\) : undefined/);
    assert.match(bake, /if \(l\.width === undefined\) \{\s*ctx\.fillText\(l\.text, l\.x, l\.y\);[\s\S]*?l\.x \+ m\.actualBoundingBoxRight > rect\.x1[\s\S]*?excerpt\.push\(l\.text\)/);
});

// r[verify comp.audience.chip-record]
test('restricted recipients see a neutral heading and senders can remove the title and reference from the export', () => {
    const draft = fixture();
    const original = finalizePortalSnapshot(draft, release);
    assert.equal(snapshotProvenanceLabel(original, false), 'Pinned portal snapshot');
    assert.equal(snapshotProvenanceLabel(original, true), 'Notes');
    const redacted = finalizePortalSnapshot(applySnapshotRedactions(draft, { redactSource: true }), release);
    assert.equal(snapshotProvenanceLabel(redacted, true), 'Pinned portal snapshot');
    assert.equal(redacted.provenance.sourceTitle, undefined);
    assert.equal(redacted.provenance.sourceRef, 'redacted');
    assert.equal(redacted.provenance.sourcePageId, original.provenance.sourcePageId);
    assert.equal(redacted.provenance.pin, pin);
    assert.equal(redacted.preview, undefined);
});

// r[verify comp.release.transform]
test('crop keeps intersecting content, clips ink and omits hidden ink and nested contents', () => {
    const snap = finalizePortalSnapshot(fixture(), release);
    assert.equal(snap.provenance.transform, 'crop');
    assert.equal(fixture(false).provenance.transform, 'full');
    assert.deepEqual(snap.frame, { view: { x: 0, y: 0, w: 100, h: 100 }, width: 100, height: 100 });
    assert.deepEqual(snap.content.cards.map(c => c.id), ['in', 'edge', 'portal']);
    const [, edge, nested] = snap.content.cards;
    assert.equal(edge.clipped, true);
    assert.equal(edge.source, 'visible');
    assert.equal(edge.output, undefined);
    assert.deepEqual(nested, { id: 'portal', kind: 'portal', bounds: { x: 55, y: 10, w: 20, h: 20 }, clipped: false, nestedPortalRef: 'other' });
    assert.deepEqual(snap.content.canvasText.map(t => t.text), ['seen']);
    assert.deepEqual(snap.content.ink.map(s => [s.id, s.paths]), [['crossing', [[[0, 50], [10, 50], [100, 50]]]]]);
    assert.deepEqual(snap.content.omittedCount, { offFrameCards: 1, hiddenInkStrokes: 1, nestedPortals: 1 });
    assert.doesNotMatch(serializePortalSnapshot(snap), /private|nested payload|off-frame|edgeText|capturedPreview/);
});

// r[verify comp.release.transform]
test('release can opt into full edge text and switch back to the excerpt', () => {
    const draft = fixture();
    const full = applySnapshotRedactions(draft, { fullTextCards: ['edge'] });
    assert.equal(full.content.cards[1].source, 'visible\nprivate');
    assert.equal(full.content.cards[1].output, 'private output');
    assert.equal(full.provenance.transform, 'crop');
    const clipped = applySnapshotRedactions(full, { fullTextCards: [] });
    assert.equal(clipped.content.cards[1].source, 'visible');
    assert.equal(clipped.content.cards[1].output, undefined);
    const off = applySnapshotRedactions(clipped, { includePreview: false });
    assert.equal(off.preview, undefined);
    assert.deepEqual(applySnapshotRedactions(off, { includePreview: true }).preview, preview);
});

// r[verify comp.release.transform]
test('redaction and summarization never carry a thumbnail of the old contents', () => {
    const draft = fixture();
    const redacted = applySnapshotRedactions(draft, { removeCards: ['in'], hideInk: true, hideCanvasText: true });
    assert.equal(redacted.provenance.transform, 'crop+redact');
    assert.deepEqual(redacted.content.cards.map(c => c.id), ['edge', 'portal']);
    assert.deepEqual(redacted.content.ink, []);
    assert.deepEqual(redacted.content.canvasText, []);
    assert.equal(applySnapshotRedactions(redacted, { includePreview: true }).preview, undefined);
    const summarized = applySnapshotRedactions(redacted, { summaries: { edge: 'A short summary' }, includePreview: true });
    const snap = finalizePortalSnapshot(summarized, release);
    assert.equal(snap.provenance.transform, 'crop+summarize');
    assert.equal(snap.content.cards[0].summary, 'A short summary');
    assert.equal(snap.content.cards[0].summarized, true);
    assert.equal(snap.preview, undefined);
    assert.doesNotMatch(serializePortalSnapshot(snap), /visible|private|<script>/);
    assert.equal(draft.content.cards.length, 3);
});

// r[verify comp.release.provenance]
// r[verify comp.audience.unknown]
test('codec round-trips a released snapshot and rejects malformed or active fields', () => {
    const snap = finalizePortalSnapshot(fixture(), { ...release, caption: 'Read this' });
    assert.deepEqual(snap.provenance, {
        sourceRef: 'notes', sourcePageId: 'stable-id', sourceTitle: 'Notes', pin, sourceAudience: 'unknown',
        transform: 'crop', ...release,
    });
    assert.deepEqual(parsePortalSnapshot(serializePortalSnapshot(snap)), snap);
    assert.throws(() => parsePortalSnapshot('{'), /JSON/);
    for (const [bad, error] of [
        [{ ...snap, version: 2 }, /version/],
        [{ ...snap, history: [] }, /fields/],
        [{ ...snap, provenance: { ...snap.provenance, pin: 'heads-hash' } }, /provenance/],
        [{ ...snap, provenance: { ...snap.provenance, destinationAudience: undefined } }, /provenance/],
        [{ ...snap, frame: { ...snap.frame, width: 2 } }, /frame/],
        [{ ...snap, preview: { ...preview, dataUrl: 'data:image/svg+xml;base64,AAAA' } }, /preview/],
        [{ ...snap, preview: { ...preview, width: 500 } }, /preview/],
        [{ ...snap, content: { ...snap.content, cards: [{ ...snap.content.cards[0], script: 'execute()' }] } }, /content/],
        [{ ...snap, content: { ...snap.content, cards: [{ ...snap.content.cards[2], source: 'nested' }] } }, /content/],
    ] as const) {
        assert.throws(() => parsePortalSnapshot(JSON.stringify(bad)), error);
    }
    assert.throws(() => finalizePortalSnapshot(fixture(), { ...release, releasedAt: -1 }), /provenance/);
});

test('UTF-8 budget drops only the preview and rejects oversized semantic content', () => {
    const cap = 64 * 1024;
    const snap = finalizePortalSnapshot(fixture(), { ...release, caption: 'é'.repeat(32000) });
    const large = { ...snap, preview: { ...preview, dataUrl: 'data:image/png;base64,' + 'AAAA'.repeat(18200) } };
    const fitted = fitSnapshotForTransport(large, cap);
    const { preview: _, ...semantic } = snap;
    assert.equal(fitted.previewTrimmed, true);
    assert.deepEqual(fitted.snapshot, semantic);
    assert.equal(fitted.byteLength, Buffer.byteLength(serializePortalSnapshot(semantic)));
    assert.equal(fitSnapshotForTransport(snap, 128 * 1024).previewTrimmed, false);
    assert.throws(() => fitSnapshotForTransport({ ...snap, caption: 'é'.repeat(cap / 2) }, cap), /without a preview/);
    const attachment: PortalSnapshotAttachment = {
        mime: PORTAL_SNAPSHOT_MIME, name: 'notes', summary: formatPortalSnapshotSummary(snap),
        snapshot: fitted.snapshot, byteLength: fitted.byteLength,
    };
    assert.equal(attachment.mime, 'application/x-nina-portal-snapshot+json');
});

// r[verify comp.release.snapshot]
// r[verify comp.audience.chip-record]
test('summary and Markdown retain provenance and present payloads as inert text', () => {
    const snap = finalizePortalSnapshot(fixture(), { ...release, caption: 'Please review <this>' });
    assert.equal(formatPortalSnapshotSummary(snap), 'Portal snapshot: 3 card(s), 1 canvas text item(s), 1 ink stroke(s).');
    assert.equal(formatPortalSnapshotSummary(snap, true), 'Portal snapshot of Notes: 3 card(s), 1 canvas text item(s), 1 ink stroke(s).');
    const md = formatPortalSnapshotMarkdown(snap);
    for (const line of [
        'Source: notes (page stable\\-id)', 'Version pin: ' + pin.replace('.', '\\.').replace('_', '\\_'),
        'Released: 12345 by Hayden', 'Audience: unknown → note recipients',
        'does not follow later source edits, access revocation, or erasure', '## Caption',
        'Nested portal reference: other', '## Canvas text', '## Ink',
        '````text\nlet x = 1\n```\n<script>\n````',
    ]) assert.ok(md.includes(line), line);
    assert.doesNotMatch(md, /private output|data:image\/png/);
});
