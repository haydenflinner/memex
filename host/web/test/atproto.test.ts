// node test/atproto.test.ts. The pure half of the atproto client
// (src/atproto/core.ts): record keys, the claim, the records a page
// projects to, and the two-way check.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
    NS,
    SCOPES,
    atUri,
    tieChans,
    tieValue,
    clip,
    didDocUrl,
    documentPath,
    documentRecord,
    memberDiff,
    pageText,
    parseTie,
    pdsOf,
    personOfDid,
    plainProse,
    publicationRecord,
    publicationUrl,
    rkey,
    validDid,
} from '../src/atproto/core.ts';

const here = (p: string) => new URL(p, import.meta.url);
const PERSON = '9e4306f89e9fc158a4cf02b7bb01d6f1fb88a6c0af65e8b5538e5e2933537a13';
const DID = 'did:plc:ewvi7nxzyoun6zhxrhs64oiz';

// r[verify atproto.rkey]
test('a record key is derived, and the keeper derives the same one', async () => {
    // The same three vectors as host/keeper/src/atproto.rs.
    assert.equal(await rkey('abc'), '3mlq6ruo2bnln');
    assert.equal(await rkey(PERSON), '3mliwpomswbvv');
    assert.equal(await rkey(''), '3mev6xbxhw5gr');
});

// r[verify atproto.rkey]
test('a derived key is a valid TID whose time is in 2026, never the future', async () => {
    const alphabet = '234567abcdefghijklmnopqrstuvwxyz';
    for (const id of ['a', 'b', PERSON, 'x'.repeat(300), 'ünï']) {
        const k = await rkey(id);
        assert.match(k, /^[234567abcdefghij][234567abcdefghijklmnopqrstuvwxyz]{12}$/);
        let v = 0n;
        for (const c of k) v = (v << 5n) | BigInt(alphabet.indexOf(c));
        const micros = v >> 10n;
        assert.ok(micros >= 1_767_225_600_000_000n, 'not before 2026-01-01');
        assert.ok(micros < 1_767_225_600_000_000n + (1n << 44n), 'inside the 203-day window');
    }
});

// r[verify atproto.tie.did]
test('only a did:plc or a hostname did:web is accepted', () => {
    assert.ok(validDid(DID));
    assert.ok(validDid('did:web:user.example.com'));
    for (const bad of [
        '',
        'did:plc:short',
        'did:plc:EWVI7NXZYOUN6ZHXRHS64OIZ',
        'did:web:localhost',
        'did:web:example.com:path',
        'did:web:localhost%3A2583',
        'did:key:z6Mk',
        `did:web:${'a'.repeat(130)}.com`,
        'did:plc:ewvi7nxzyoun6zhxrhs64oiz<script>',
        null,
        7,
    ])
        assert.ok(!validDid(bad), String(bad));
});

// r[verify atproto.tie.did]
test('a claim value round-trips, and junk is no claim', () => {
    assert.equal(parseTie(tieValue(DID)), DID);
    assert.equal(parseTie('{"did":"did:key:z6Mk"}'), null);
    assert.equal(parseTie('not json'), null);
    assert.equal(parseTie(''), null);
    assert.equal(parseTie(null), null);
    assert.deepEqual(tieChans(PERSON, DID), [`atproto:${PERSON}`, DID]);
    // Both are legal channel names (channels.ts CHAN_RE).
    for (const c of tieChans(PERSON, DID)) assert.match(c, /^[a-z0-9][a-z0-9._~:\/-]*$/u);
    assert.match('did:web:user.example.com', /^[a-z0-9][a-z0-9._~:\/-]*$/u);
});

// r[verify atproto.publication]
test('a publication lives at /p/<handle>, a document path is the local name', () => {
    assert.equal(publicationUrl('https://nina.family', 'alice'), 'https://nina.family/p/alice');
    assert.equal(publicationUrl('https://nina.family/', "o'neil"), "https://nina.family/p/o'neil");
    assert.equal(documentPath('garden'), '/garden');
    assert.equal(documentPath('ta~hw1'), '/ta/hw1');
    assert.equal(documentPath('my page'), '/my%20page');
    const pub = publicationRecord({ origin: 'https://nina.family', handle: 'alice', name: '' });
    assert.equal(pub.$type, 'site.standard.publication');
    assert.equal(pub.url, 'https://nina.family/p/alice');
    assert.equal(pub.name, '@alice');
    assert.ok(!pub.url.endsWith('/'));
});

// r[verify atproto.listing.record]
test('a document names its publication, its path, its words and the live page', async () => {
    const site = atUri(DID, NS.publication, await rkey(PERSON));
    const rec = documentRecord({
        site,
        wire: 'ta~hw1',
        title: 'Homework 1',
        text: 'Add the numbers.',
        pointer: { host: 'hosthex', page: PERSON, name: '@alice/ta/hw1' },
        publishedAt: '2026-12-01T00:00:00.000Z',
        updatedAt: '2026-12-01T01:00:00.000Z',
    });
    assert.deepEqual(rec, {
        $type: 'site.standard.document',
        site,
        path: '/ta/hw1',
        title: 'Homework 1',
        textContent: 'Add the numbers.',
        content: { $type: 'family.nina.page', host: 'hosthex', page: PERSON, name: '@alice/ta/hw1' },
        publishedAt: '2026-12-01T00:00:00.000Z',
        updatedAt: '2026-12-01T01:00:00.000Z',
    });
    // The pointer holds an address and an id, never a key.
    assert.deepEqual(Object.keys(rec.content!).sort(), ['$type', 'host', 'name', 'page']);
});

// r[verify atproto.copy.write]
test('a snapshot document has no publication and no path', () => {
    const rec = documentRecord({ site: 'https://nina.family', title: 't', text: '', pointer: { host: 'h', page: PERSON, name: 'n' }, publishedAt: '2026-12-01T00:00:00.000Z' });
    assert.equal(rec.site, 'https://nina.family');
    assert.ok(!('path' in rec));
    assert.ok(!('textContent' in rec), 'an empty page sends no empty string');
    assert.ok(!('updatedAt' in rec));
});

// r[verify atproto.listing.text]
test("a document's text is the page's prose, in order, without marks", () => {
    const cards = [
        { kind: 'prose', text: '= The Garden\nWater the *tomatoes* and the _beans_.' },
        { kind: 'code', text: 'let secret = 42' },
        { kind: 'prose', text: 'hidden words', hidden: true },
        { kind: 'markdown', text: '## Later\n- see [[shed|the shed]]\n- read #link("https://example.com")[the guide] // todo' },
        { kind: 'prose', text: '   ' },
    ];
    assert.equal(pageText(cards), 'The Garden\nWater the tomatoes and the beans.\n\nLater\nsee the shed\nread the guide');
    assert.ok(!pageText(cards).includes('secret'));
    assert.equal(plainProse('see https://example.com/a for more'), 'see https://example.com/a for more');
    assert.equal(pageText([{ kind: 'prose', text: 'x'.repeat(50) }], 10), 'x'.repeat(10));
});

test('clip counts graphemes and bytes and never splits a character', () => {
    assert.equal(clip('héllo', 3, 100), 'hél');
    assert.equal(clip('héllo', 100, 2), 'h');
    assert.equal(clip('👩‍👩‍👧‍👦a', 1, 100), '👩‍👩‍👧‍👦');
    assert.equal(clip('👩‍👩‍👧‍👦a', 5, 10), '');
});

// r[verify atproto.tie.two-way]
test('a DID answers for a person only through its own document and repo', async () => {
    const doc = { id: DID, service: [{ id: '#atproto_pds', type: 'AtprotoPersonalDataServer', serviceEndpoint: 'https://pds.example.com' }] };
    const seen: string[] = [];
    const net = (answers: Record<string, unknown>) => async (url: string) => {
        seen.push(url);
        const hit = Object.entries(answers).find(([k]) => url.startsWith(k));
        return { ok: !!hit, json: async () => hit?.[1] };
    };
    const good = { 'https://plc.directory/': doc, 'https://pds.example.com/xrpc/com.atproto.repo.getRecord': { value: { person: PERSON } } };
    assert.equal(await personOfDid(DID, net(good)), PERSON);
    assert.equal(seen[0], `https://plc.directory/${DID}`);
    assert.equal(seen[1], `https://pds.example.com/xrpc/com.atproto.repo.getRecord?repo=${encodeURIComponent(DID)}&collection=family.nina.person&rkey=self`);

    // The repo names nobody, or something that is not a person id.
    assert.equal(await personOfDid(DID, net({ 'https://plc.directory/': doc })), null);
    assert.equal(await personOfDid(DID, net({ ...good, 'https://pds.example.com/xrpc/com.atproto.repo.getRecord': { value: { person: 'bob' } } })), null);
    // The directory answers with another DID's document.
    assert.equal(await personOfDid(DID, net({ ...good, 'https://plc.directory/': { ...doc, id: 'did:plc:aaaaaaaaaaaaaaaaaaaaaaaa' } })), null);
    // A fetch that throws is "no".
    assert.equal(
        await personOfDid(DID, async () => {
            throw new Error('offline');
        }),
        null,
    );
    assert.equal(await personOfDid('did:key:z6Mk', net(good)), null);
});

test('a PDS endpoint must be https with no path', () => {
    const svc = (serviceEndpoint: unknown, id = '#atproto_pds') => ({ service: [{ id, type: 'AtprotoPersonalDataServer', serviceEndpoint }] });
    assert.equal(pdsOf(svc('https://pds.example.com')), 'https://pds.example.com');
    assert.equal(pdsOf(svc('https://pds.example.com/')), 'https://pds.example.com');
    assert.equal(pdsOf(svc('https://pds.example.com', `${DID}#atproto_pds`)), 'https://pds.example.com');
    assert.equal(pdsOf(svc('http://pds.example.com')), null);
    assert.equal(pdsOf(svc('https://pds.example.com/evil')), null);
    assert.equal(pdsOf(svc('javascript:alert(1)')), null);
    assert.equal(pdsOf(svc(7)), null);
    assert.equal(pdsOf(svc('https://pds.example.com', '#other')), null);
    assert.equal(pdsOf({}), null);
    assert.equal(pdsOf(null), null);
    assert.equal(didDocUrl('did:web:user.example.com'), 'https://user.example.com/.well-known/did.json');
    assert.equal(didDocUrl('did:nope:x'), null);
});

// r[verify atproto.copy.members]
test("a space's member list follows the page's, and never lists the authority", () => {
    const a = 'did:plc:aaaaaaaaaaaaaaaaaaaaaaaa';
    const b = 'did:plc:bbbbbbbbbbbbbbbbbbbbbbbb';
    const c = 'did:plc:cccccccccccccccccccccccc';
    assert.deepEqual(memberDiff([a, b], [b, c], DID), { put: [a], remove: [c] });
    assert.deepEqual(memberDiff([a, a, DID], [], DID), { put: [a], remove: [] });
    assert.deepEqual(memberDiff([], [a, DID], DID), { put: [], remove: [a] });
    assert.deepEqual(memberDiff(['did:key:nope'], [], DID), { put: [], remove: [] });
});

// r[verify atproto.oauth.scopes]
test('the hosted client metadata asks for exactly the scopes the code uses', () => {
    const meta = JSON.parse(readFileSync(here('../public/oauth-client-metadata.json'), 'utf8'));
    assert.equal(meta.scope, SCOPES);
    assert.equal(meta.client_id, `${meta.client_uri}/oauth-client-metadata.json`);
    assert.deepEqual(meta.redirect_uris, [`${meta.client_uri}/`]);
    assert.equal(meta.dpop_bound_access_tokens, true);
    assert.equal(meta.token_endpoint_auth_method, 'none');
    assert.ok(SCOPES.split(' ').includes('atproto'));
    // Narrow grants only: never the broad app-password scope.
    assert.ok(!SCOPES.includes('transition:'));
});

test('the lexicon files name what the code writes', () => {
    const lex = (f: string) => JSON.parse(readFileSync(here(`../lexicons/family/nina/${f}.json`), 'utf8'));
    assert.equal(lex('person').id, NS.person);
    assert.equal(lex('person').defs.main.key, 'literal:self');
    assert.equal(lex('page').id, NS.pageContent);
    assert.equal(lex('pagespace').id, NS.pageSpace);
    assert.equal(lex('pagespace').defs.main.type, 'space');
    assert.deepEqual(lex('pagespace').defs.main.collections, [NS.document]);
});
