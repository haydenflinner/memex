// node test/social.test.ts. The social layer's pure parts (social.ts):
// message keys sort by time, a friend's presence from their devices'
// beacons, friend state from both rosters, the status line a friend
// row shows. The wiring (rosters, notes, beacons, parties) runs end to
// end in e2e/social_try.lina.
import test from 'node:test';
import assert from 'node:assert/strict';
import { msgKey, msgAt, aggregate, friendState, statusLine, statusNews, ago, hueOf, GONE_MS, noteChain, noteConversations, noteWire, Social, type SocialDeps, type Status } from '../src/social.ts';
import { NOTE_PICTURE_MAX, notePicture } from '../src/note-picture.ts';

test('message keys sort by time and read back their time', () => {
    const times = [5, 1_700_000_000_000, 1_700_000_000_001, 1_699_999_999_999, 0];
    const keys = times.map((t) => msgKey(t));
    const sorted = [...keys].sort();
    assert.deepEqual(
        sorted.map(msgAt),
        [...times].sort((a, b) => a - b),
    );
    for (const [i, t] of times.entries()) assert.equal(msgAt(keys[i]), t);
    // Two messages in the same millisecond stay distinct.
    assert.notEqual(msgKey(42), msgKey(42));
    assert.equal(msgAt('cards.x'), 0);
});

test('presence: online while any device beacons, the most present status wins', () => {
    const now = 1_000_000;
    const st = (s: Status['s'], more: Partial<Status> = {}): Status => ({ s, ...more });
    const devs = new Map([
        ['phone', { st: st('away'), at: now - 2_000 }],
        ['laptop', { st: st('busy', { msg: 'raiding' }), at: now - 1_000 }],
    ]);
    let p = aggregate(devs, now);
    assert.equal(p.online, true);
    assert.equal(p.devices, 2);
    assert.equal(p.st?.s, 'busy', 'busy outranks away');
    devs.set('desk', { st: st('online'), at: now });
    assert.equal(aggregate(devs, now).st?.s, 'online');
    // Every device quiet past GONE_MS: offline, last seen kept.
    p = aggregate(devs, now + GONE_MS + 1);
    assert.equal(p.online, false);
    assert.equal(p.st, null);
    assert.equal(p.lastSeen, now);
    // A beacon whose status didn't open still counts as online.
    p = aggregate(new Map([['x', { st: null, at: now }]]), now);
    assert.deepEqual([p.online, p.st?.s], [true, 'online']);
});

test('friend state reads off both rosters', () => {
    assert.equal(friendState(true, true), 'friend');
    assert.equal(friendState(true, false), 'out');
    assert.equal(friendState(false, true), 'in');
    assert.equal(friendState(false, false), 'none');
});

test('status line', () => {
    const on = (st: Status) => ({ online: true, st, devices: 1, lastSeen: 0 });
    assert.equal(statusLine(on({ s: 'online' })), 'online');
    assert.equal(statusLine(on({ s: 'online', page: { id: 'r', name: 'garden' } })), 'on garden');
    assert.equal(
        statusLine(on({ s: 'away', page: { id: 'r', name: 'pong' }, game: true, party: { id: 'p', name: 'x', n: 3 } })),
        'away · in a party (3) · playing pong',
    );
    assert.equal(statusLine(on({ s: 'busy', msg: 'brb', priv: true })), 'busy · “brb” · on a private page');
    assert.equal(statusLine(on({ s: 'online', call: true, priv: true })), 'on a private page · in a call');
    assert.equal(statusLine(on({ s: 'online', lfg: '2 more for pong' })), 'looking for a group: 2 more for pong');
    assert.equal(statusLine({ online: false, st: null, devices: 0, lastSeen: 0 }), 'offline');
    assert.match(statusLine({ online: false, st: null, devices: 0, lastSeen: Date.now() - 3 * 3600_000 }), /^last seen 3h ago$/);
});

test('ago and hue', () => {
    const now = 10_000_000_000;
    assert.equal(ago(now - 10_000, now), 'just now');
    assert.equal(ago(now - 5 * 60_000, now), '5m ago');
    assert.equal(ago(now - 3 * 86400_000, now), '3d ago');
    const h = hueOf('a'.repeat(64));
    assert.ok(h >= 0 && h < 360);
    assert.equal(hueOf('b'.repeat(64)), hueOf('b'.repeat(64)));
    assert.notEqual(hueOf('a'.repeat(64)), hueOf('b'.repeat(64)));
});

test('status news: what changed that friends would want to hear', () => {
    const page = { id: 'r1', name: 'pong' };
    assert.deepEqual(statusNews(null, { s: 'online' }), []);
    assert.deepEqual(statusNews({ s: 'online' }, { s: 'online', page, game: true }), ['is playing pong']);
    // Same page again (a re-signed beacon) is not news.
    assert.deepEqual(statusNews({ s: 'online', page }, { s: 'away', page }), []);
    assert.deepEqual(
        statusNews({ s: 'online', page }, { s: 'online', page, party: { id: 'p', name: 'x', n: 2 }, lfg: 'a third' }),
        ['is in a party (2)', 'is looking for a group: a third'],
    );
    assert.deepEqual(statusNews({ s: 'online' }, null), []);
});

// r[verify social.note.chain]
test('a note conversation merges both ways, oldest first, for one person only', () => {
    const got = [
        { from: 'p:a', text: 'hi', at: 10 },
        { from: 'p:b', text: 'other', at: 15 },
        { from: 'p:a', text: 'again', at: 30 },
    ];
    const sent = [{ from: 'p:a', text: 'hello back', at: 20 }];
    const c = noteChain(got, sent, 'p:a');
    assert.deepEqual(c.map((n) => [n.text, n.mine]), [['hi', false], ['hello back', true], ['again', false]]);
    assert.equal(noteChain(got, sent, 'p:z').length, 0);
});

// 🔔/wake-tiering: a plain note's wire body carries `pri` only when the
// sender set one of the two classes; a bad class refuses before sealing.
// r[verify society.wake-tiering.wire]
test('noteWire carries a wake class and refuses an unknown one', () => {
    assert.deepEqual(noteWire('hi'), { t: 'note', text: 'hi' });
    assert.deepEqual(noteWire('hi', 'batch'), { t: 'note', text: 'hi', pri: 'batch' });
    assert.deepEqual(noteWire('hi', 'now'), { t: 'note', text: 'hi', pri: 'now' });
    assert.throws(() => noteWire('hi', 'urgent'), /pri: now\|batch/);
});

test('note pictures have a text fallback and only safe, bounded references', () => {
    const picture = { hash: 'a'.repeat(64), scope: 'b'.repeat(64), mime: 'image/png', size: NOTE_PICTURE_MAX };
    assert.deepEqual(noteWire('', undefined, picture), { t: 'note', text: 'Picture', picture });
    assert.deepEqual(noteWire('caption', 'batch', picture), { t: 'note', text: 'caption', pri: 'batch', picture });
    assert.deepEqual(notePicture({ ...picture, url: 'https://example.test' }), picture);
    assert.equal(notePicture({ ...picture, scope: 'bad' }), undefined);
    assert.equal(notePicture({ ...picture, mime: 'image/svg+xml' }), undefined);
    assert.equal(notePicture({ ...picture, size: NOTE_PICTURE_MAX + 1 }), undefined);
});

test('note conversations include non-friends and sent-only peers, ordered by the latest note', () => {
    const received = [
        { from: 'stranger', text: 'old unread note', at: 5 },
        { from: 'stranger', text: 'read note', at: 10 },
        { from: 'another', text: 'unread', at: 20 },
    ];
    const sent = [
        { from: 'stranger', text: 'reply', at: 30 },
        { from: 'sent-only', text: 'first contact', at: 40 },
    ];
    const rows = noteConversations(received, sent, new Set(['stranger:10']));
    assert.deepEqual(rows.map((r) => [r.person, r.last.text, r.last.mine, r.unread]), [
        ['sent-only', 'first contact', true, 0],
        ['stranger', 'reply', true, 1],
        ['another', 'unread', false, 1],
    ]);
});

test('a stale tab does not overwrite another tab’s note read marks', (t) => {
    const storage = new Map<string, string>();
    const original = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
    Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: {
        getItem: (key: string) => storage.get(key) ?? null,
        setItem: (key: string, value: string) => storage.set(key, value),
    } });
    t.after(() => {
        if (original) Object.defineProperty(globalThis, 'localStorage', original);
        else Reflect.deleteProperty(globalThis, 'localStorage');
    });
    const first = new Social({ changed() {} } as SocialDeps);
    const second = new Social({ changed() {} } as SocialDeps);
    const earlier = { from: 'stranger', text: 'earlier', at: 5 };
    const later = { from: 'stranger', text: 'later', at: 10 };
    const other = { from: 'other', text: 'other', at: 15 };
    first.notes = [later];
    second.notes = [earlier, other];
    first.markNotesRead('stranger');
    second.markNotesRead('other');

    const reopened = new Social({ changed() {} } as SocialDeps);
    reopened.notes = [earlier, later, other];
    assert.deepEqual(reopened.noteConversations().map(({ person, unread }) => [person, unread]), [
        ['other', 0],
        ['stranger', 1],
    ]);
});

for (const [kind, rtc] of [['legacy', undefined], ['WebRTC', 'old-call']] as const) {
    test(`a saved ${kind} party waits for an explicit join after boot`, async (t) => {
        const roster = 'saved-party';
        const storage = new Map([['nina:party', JSON.stringify(roster)]]);
        const original = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
        Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: {
            getItem: (key: string) => storage.get(key) ?? null,
            setItem: (key: string, value: string) => storage.set(key, value),
        } });
        t.after(() => {
            if (original) Object.defineProperty(globalThis, 'localStorage', original);
            else Reflect.deleteProperty(globalThis, 'localStorage');
        });
        const record: Record<string, unknown> = {
            me: 'social-page',
            [`t.${roster}`]: { kind: 'party', name: 'Saved party', with: [], at: 1, rtc },
        };
        const partyCall = t.mock.fn<SocialDeps['partyCall']>(async () => {});
        const so = new Social({
            session: {
                connected: true,
                person: 'me',
                hub: { roster: async () => true, hearBeacons() {}, subscribe() {}, beacon() {} },
                open: async () => true,
            } as unknown as SocialDeps['session'],
            load: async () => record,
            save: async (key, value) => { record[key] = value; },
            docFor: async () => ({ page: { metaKeys: () => [] } } as unknown as Awaited<ReturnType<SocialDeps['docFor']>>),
            here: () => null,
            shelf: () => [],
            openPage: async () => {},
            partyCall,
            viewing: () => false,
            show() {},
            changed() {},
        });
        t.after(() => so.stop());

        await so.start();
        await new Promise<void>((resolve) => setImmediate(resolve));
        assert.deepEqual(partyCall.mock.calls.map((call) => call.arguments), []);
        assert.equal(so.party, null);
        assert.equal(storage.get('nina:party'), 'null');
        assert.equal(so.threads().find((thread) => thread.roster === roster)?.rec.kind, 'party');

        await so.joinParty(roster);
        assert.equal(so.party, roster);
        assert.deepEqual(partyCall.mock.calls.map((call) => call.arguments), [[roster, undefined]]);

        await so.start();
        assert.equal(so.party, roster);
        assert.equal(partyCall.mock.callCount(), 1);
    });
}
