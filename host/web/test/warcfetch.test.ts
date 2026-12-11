// warcfetch.test.ts. WARC locators (src/warcfetch.ts), offline: a fake
// fetch serves a Common Crawl-shaped index and a WARC file whose one
// gzip member sits mid-file. Locators parse and print back; a `warc:`
// Range read yields the record's body with a copied-tier head; `cc:`
// resolves through collinfo + the index to a pinned `warc:`; `wayback:`
// goes only through the proxy and pins its exact timestamp.
import { WARCRecord, WARCSerializer } from 'warcio';
import { _resetCollectionCache, fetchLocator, locatorString, locatorTarget, parseLocator, type Fetch } from '../src/warcfetch.ts';
import { receiptInfo } from '../src/warckit.ts';

let pass = 0,
    fail = 0;
const ok = (cond: boolean, label: string, detail = '') => {
    if (cond) pass++;
    else {
        fail++;
        console.log(`❌ ${label} ${detail}`);
    }
};
const enc = new TextEncoder();

// ── grammar ──────────────────────────────────────────────────────────
for (const s of [
    'warc:crawl-data/CC-MAIN-2024-10/segments/x/warc/y.warc.gz@461355532+17849',
    'warc:https://example.org/a.warc.gz@0+100',
    'cc:https://example.com/',
    'cc:https://example.com/a?b=1@CC-MAIN-2024-10',
    'wayback:https://example.com/',
    'wayback:https://example.com/@20240101000000',
]) {
    const l = parseLocator(s);
    ok(!!l && locatorString(l) === s, `round-trips ${s}`, JSON.stringify(l));
}
ok(parseLocator('https://example.com/') === null && parseLocator('warc:x@1') === null && parseLocator('cc:not-a-url') === null, 'non-locators');
ok(locatorTarget(parseLocator('warc:crawl-data/a.warc.gz@1+2')!) === 'https://data.commoncrawl.org/crawl-data/a.warc.gz', 'bare warc path targets the CC data host');

// ── a WARC "file" with our record in the middle ──────────────────────
const body = enc.encode('[{"country":"Austria","band":"C"},{"country":"Belgium","band":"C"}]');
const rec = WARCRecord.create(
    {
        url: 'https://raw.githubusercontent.com/x/radars.json',
        date: '2024-02-27T23:00:00Z',
        type: 'response',
        warcVersion: 'WARC/1.0',
        statusline: 'HTTP/1.1 200 OK',
        httpHeaders: { 'Content-Type': 'text/plain; charset=utf-8', 'X-Crawler-Content-Length': '99' },
        warcHeaders: { 'WARC-Payload-Digest': 'sha1:ABCDEF' },
    },
    [body],
);
const member = await WARCSerializer.serialize(rec, { gzip: true });
const junk = new Uint8Array(1000).fill(7);
const file = new Uint8Array(junk.byteLength * 2 + member.byteLength);
file.set(junk);
file.set(member, junk.byteLength);
file.set(junk, junk.byteLength + member.byteLength);
const offset = junk.byteLength;
const FNAME = 'crawl-data/CC-MAIN-2024-10/segments/1/warc/test.warc.gz';
const seen: string[] = [];
const fake: Fetch = async (url, init) => {
    seen.push(url);
    if (url === 'https://index.commoncrawl.org/collinfo.json') return Response.json([{ id: 'CC-MAIN-2026-43' }, { id: 'CC-MAIN-2026-39' }]);
    if (url.startsWith('https://index.commoncrawl.org/CC-MAIN-2026-43-index?')) {
        const rows = [
            { timestamp: '20240101000000', filename: 'old.warc.gz', offset: '1', length: '2' },
            { timestamp: '20240227230000', filename: FNAME, offset: String(offset), length: String(member.byteLength) },
        ];
        return new Response(rows.map((r) => JSON.stringify(r)).join('\n') + '\n');
    }
    if (url === `https://data.commoncrawl.org/${FNAME}`) {
        const m = /bytes=(\d+)-(\d+)/.exec(new Headers(init?.headers).get('range') ?? '');
        if (!m) return new Response(file);
        return new Response(file.slice(Number(m[1]), Number(m[2]) + 1), { status: 206 });
    }
    return new Response('nope', { status: 404 });
};

{
    const loc = `warc:${FNAME}@${offset}+${member.byteLength}`;
    const r = await fetchLocator(parseLocator(loc)!, { fetch: fake });
    ok(new TextDecoder().decode(r.record.payload) === new TextDecoder().decode(body), 'warc: range read yields the body');
    ok(r.record.status === 200 && r.record.mime === 'text/plain' && r.record.warcType === 'response', 'record meta', JSON.stringify({ s: r.record.status, m: r.record.mime }));
    ok(r.pinned === loc, 'warc: is already pinned');
    ok(r.head.includes(`WARC-Nina-Source: ${loc}`), 'head names its source');
    ok(/WARC-Payload-Digest: sha1:ABCDEF/.test(r.head) && /X-Crawler-Content-Length: 99/.test(r.head), 'copied tier keeps the archive headers verbatim', r.head);
    ok(receiptInfo(r.head).source === loc && receiptInfo(r.head).status === 200, 'receiptInfo reads source + status');
}
{
    _resetCollectionCache();
    seen.length = 0;
    const r = await fetchLocator(parseLocator('cc:https://raw.githubusercontent.com/x/radars.json')!, { fetch: fake });
    ok(r.pinned === `warc:${FNAME}@${offset}+${member.byteLength}`, 'cc: pins to the newest capture', r.pinned);
    ok(r.head.includes('WARC-Nina-Source: cc:https://raw.githubusercontent.com/x/radars.json@CC-MAIN-2026-43'), 'cc: source names the collection');
    ok(seen[0].endsWith('collinfo.json') && seen[1].includes('-index?url=') && seen[2].includes('data.commoncrawl.org'), 'collinfo → index → data', seen.join(' '));
    ok(new TextDecoder().decode(r.record.payload).startsWith('[{"country"'), 'cc: body');
}
{
    let threw = '';
    try {
        await fetchLocator(parseLocator('wayback:https://example.com/')!, { fetch: fake });
    } catch (e) {
        threw = String(e);
    }
    ok(/needs the dev server proxy/.test(threw), 'wayback without a proxy says why', threw);
    const proxied: string[] = [];
    const asRecord = async (url: string, b: Uint8Array) =>
        new Response(
            await WARCSerializer.serialize(
                WARCRecord.create({ url, type: 'response', warcVersion: 'WARC/1.1', httpHeaders: { 'Content-Type': 'text/html' } }, [b]),
            ),
            { headers: { 'content-type': 'application/warc' } },
        );
    const proxy = async (url: string) => {
        proxied.push(url);
        if (url.includes('/cdx/search/cdx'))
            return asRecord(url, enc.encode(JSON.stringify([['urlkey', 'timestamp'], ['com,example)/', '20230101000000'], ['com,example)/', '20240505101010']])));
        if (url === 'https://web.archive.org/web/20240505101010id_/https://example.com/') return asRecord(url, enc.encode('<h1>then</h1>'));
        return null;
    };
    const r = await fetchLocator(parseLocator('wayback:https://example.com/')!, { proxy });
    ok(r.pinned === 'wayback:https://example.com/@20240505101010', 'wayback pins the newest capture', r.pinned);
    ok(new TextDecoder().decode(r.record.payload) === '<h1>then</h1>', 'wayback raw body via id_');
    proxied.length = 0;
    await fetchLocator(parseLocator('wayback:https://example.com/@20240505101010')!, { proxy });
    ok(proxied.length === 1 && proxied[0].includes('id_'), 'a pinned wayback skips the cdx', proxied.join(' '));
}

console.log(`warcfetch: ${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
