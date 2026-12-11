import assert from 'node:assert/strict';
import test from 'node:test';
import { ChatDocs } from '../src/chatdocs.ts';
import { fitSnapshotNote, NOTE_PLAINTEXT_BUDGET, snapshotAttachment } from '../src/messageattachments.ts';
import { formatPortalSnapshotSummary, type PortalSnapshot } from '../src/portalsnapshot.ts';
import { Social, noteWire, persistSentNotes, readPlainNote, type PlainNote, type SocialDeps } from '../src/social.ts';

function fixture(caption?: string): PortalSnapshot {
    return {
        version: 1,
        provenance: {
            sourceRef: 'notes', sourcePageId: 'notes-id', pin: 'v1.AQ', releasedAt: 1,
            transform: 'crop', sourceAudience: 'unknown', destinationAudience: 'Ada',
        },
        frame: { view: { x: 0, y: 0, w: 100, h: 50 }, width: 100, height: 50 },
        content: {
            cards: [{ id: 'card', kind: 'code', bounds: { x: 1, y: 2, w: 40, h: 20 }, clipped: false, source: 'print("<script>")' }],
            canvasText: [], ink: [], omittedCount: { offFrameCards: 0, hiddenInkStrokes: 0, nestedPortals: 0 },
        },
        ...(caption ? { caption } : {}),
    };
}

// r[verify comp.release.provenance]
test('Notes carry the semantic snapshot through the post and receive paths with a text fallback', async () => {
    const attachment = snapshotAttachment(fixture('Read this'));
    let wire: Record<string, unknown> = {};
    const body = (person: string) => new Social({
        session: {
            person, hub: {
                view: () => null,
                async post(to: string, bytes: Uint8Array) {
                    assert.equal(to, 'ada');
                    wire = JSON.parse(new TextDecoder().decode(bytes));
                },
            },
        },
        show() {}, changed() {},
    } as unknown as SocialDeps);
    const sender = body('hayden');
    const receiver = body('ada');
    receiver.toast = () => {};
    await sender.sendNote('ada', '', 'tag', 'batch', [attachment]);
    assert.deepEqual(wire, { t: 'note', text: 'Read this', pri: 'batch', attachments: [attachment] });
    await receiver.onNote(wire, 'hayden', 5, 7);
    assert.deepEqual(receiver.noteChain('hayden')[0], {
        from: 'hayden', at: 5, id: 7, mine: false, text: 'Read this', pri: 'batch', attachments: [attachment],
    });
    assert.deepEqual(sender.noteChain('ada')[0].attachments, [attachment]);
    await receiver.onNote(noteWire('old client'), 'hayden', 6);
    assert.equal(receiver.notes[1].text, 'old client');
    assert.equal(Object.hasOwn(receiver.notes[1], 'attachments'), false);
    assert.deepEqual(noteWire('old client'), { t: 'note', text: 'old client' });
    assert.equal(readPlainNote({ t: 'note', text: 'still readable', attachments: [{ mime: 'future/type' }] }, 'hayden', 7)?.text, 'still readable');
});

test('Notes budget includes the descriptor, caption fallback and hybrid sealing overhead', () => {
    const snapshot = fixture();
    snapshot.preview = { mime: 'image/png', width: 1, height: 1, dataUrl: 'data:image/png;base64,' + 'AAAA'.repeat(13000) };
    const fitted = fitSnapshotNote(snapshot);
    assert.equal(fitted.previewTrimmed, true);
    assert.deepEqual(fitted.attachment.snapshot.content, snapshot.content);
    assert.equal(fitted.text, formatPortalSnapshotSummary(snapshot));
    const bytes = Buffer.byteLength(JSON.stringify(noteWire(fitted.text, 'batch', [fitted.attachment])));
    assert.ok(bytes <= NOTE_PLAINTEXT_BUDGET);
    // X-Wing ciphertext, nonce and authentication tag in a base64 envelope.
    assert.ok(4 * Math.ceil((bytes + 1120 + 12 + 16) / 3) + 12 <= 64 * 1024);
    snapshot.content.cards[0].source = 'é'.repeat(25000);
    assert.throws(() => fitSnapshotNote(snapshot), /without a preview/);
});

test('sent-note quota retries preserve the latest note and keep text with older snapshot summaries', () => {
    const older = fixture('Old caption');
    older.content.cards[0].source = 'x'.repeat(800);
    older.preview = { mime: 'image/png', width: 1, height: 1, dataUrl: 'data:image/png;base64,' + 'AAAA'.repeat(1000) };
    const newest = fixture('New caption');
    newest.preview = older.preview;
    const newer = snapshotAttachment(newest);
    const notes: PlainNote[] = [
        { from: 'ada', text: 'Old caption', at: 1, attachments: [snapshotAttachment(older)] },
        { from: 'ada', text: 'New caption', at: 2, attachments: [newer] },
    ];
    const persist = (quota: number) => {
        let stored = '';
        const attempts: number[] = [];
        assert.equal(persistSentNotes(notes, { setItem(_key, value) {
            attempts.push(value.length);
            if (value.length > quota) throw new DOMException('Full', 'QuotaExceededError');
            stored = value;
        } }), true);
        assert.ok(attempts[0] > quota);
        return JSON.parse(stored) as PlainNote[];
    };
    const withoutOldPreview = persist(3_000);
    assert.equal(withoutOldPreview[0].attachments?.[0].snapshot.preview, undefined);
    assert.equal(withoutOldPreview[0].attachments?.[0].snapshot.content.cards[0].source, older.content.cards[0].source);
    assert.equal(withoutOldPreview[1].attachments?.[0].snapshot.preview, undefined);
    assert.deepEqual(withoutOldPreview[1].attachments?.[0].snapshot.content, newest.content);
    const withoutOldPayload = persist(1_000);
    assert.equal(withoutOldPayload[0].attachments, undefined);
    assert.equal(withoutOldPayload[0].text, `Old caption\n${notes[0].attachments![0].summary}`);
    assert.deepEqual(withoutOldPayload[1], withoutOldPreview[1]);
    const textOnly = persist(200);
    assert.match(textOnly.at(-1)!.text, /^New caption\nPortal snapshot:/);
    assert.ok(notes[0].attachments?.[0].snapshot.preview);
    assert.ok(notes[1].attachments?.[0].snapshot.preview);
});

// r[verify comp.release.provenance]
test('Chat writes attachments inside signed entry data, reduces them and removes deleted payloads', async () => {
    const attachment = snapshotAttachment(fixture());
    const keys = new Map<string, string>();
    const doc = {
        page: { metaKeys: () => [...keys.keys()], metaGet: (key: string) => keys.get(key), metaSet: (key: string, val: string) => keys.set(key, val) },
        dirty() {},
    };
    const hub = {
        sign: (_roster: string, data: unknown) => JSON.stringify({ person: 'hayden', admin: true, data }),
        openSigned: async (_roster: string, wire: string) => JSON.parse(wire),
    };
    const client = () => new ChatDocs({ hub: () => hub, docFor: async () => doc, me: () => 'hayden', changed() {} } as unknown as ConstructorParameters<typeof ChatDocs>[0]);
    const sender = client(), receiver = client();
    const key = await sender.send('thread', '', null, [attachment]);
    const old = await sender.send('thread', 'no attachment');
    assert.deepEqual(JSON.parse(keys.get(key)!).data.attachments, [attachment]);
    await receiver.load('thread');
    const get = (k: string) => receiver.messages('thread').find(m => m.key === k)!;
    assert.equal(get(key).text, formatPortalSnapshotSummary(attachment.snapshot));
    assert.deepEqual(get(key).attachments, [attachment]);
    assert.equal(get(old).text, 'no attachment');
    assert.equal(Object.hasOwn(get(old), 'attachments'), false);
    await sender.edit('thread', key, 'edited fallback');
    await receiver.load('thread');
    assert.equal(get(key).text, 'edited fallback');
    assert.deepEqual(get(key).attachments, [attachment]);
    await sender.del('thread', key);
    await receiver.load('thread');
    assert.equal(get(key).text, '');
    assert.equal(Object.hasOwn(get(key), 'attachments'), false);
});
