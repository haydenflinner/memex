// WARC receipts at the fetch sites (docs/warc.md Stage 2): a data-url
// fetch files a receipt in the page's `warc` sidecar under the blob's
// hash. A browser-tier `resource` record for a direct fetch, a proxy-
// tier `response` record through `/__fetch?…&warc=1`; the card shows a
// chip; ↻ with unchanged bytes renews the receipt instead of adding a
// blob; a `url:` file is pinned to `url:<u> <cap> blob:<hash> <size>`
// with its receipt; exportWarc carries the records.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const receiptOf = (id) => `(() => {
    const c = __lit.doc.cards().find(c => c.id === '${id}');
    const m = /data (blob:[0-9a-f]{64})/.exec(c?.text ?? '');
    return m ? (__lit.doc.page.fetchRecord(m[1]) ?? null) : null;
})()`;

try {
    await d.boot(BASE);
    await d.openPage('zz-warc');

    // ── browser tier: same-origin data-url ─────────────────────────
    const local = await ev(`(() => {
        const id = __lit.doc.page.addCard(0, 0, 420, 'data', 'snap\\ndata-url ' + location.origin + '/world/snapshot.json\\n');
        __lit.doc.dirty(); __lit.syncCards(); return id;
    })()`);
    await d.poll(receiptOf(local), Boolean, { timeout: 20000 }).catch(() => {});
    const head = await ev(receiptOf(local));
    check('direct fetch files a receipt', typeof head === 'string', String(head));
    check('browser tier is a resource record', /WARC-Type: resource/.test(head ?? ''), head);
    check('receipt names the url and status', (head ?? '').includes('/world/snapshot.json') && /WARC-Nina-Status: 200/.test(head ?? ''), head);
    check('payload digest is the blob hash', /WARC-Payload-Digest: blake3:[0-9a-f]{64}/.test(head ?? ''), head);
    await d.poll(`!!document.querySelector('[data-card-id="${local}"] .receipt')`, Boolean, { timeout: 5000 }).catch(() => {});
    const chip = await ev(`document.querySelector('[data-card-id="${local}"] .receipt')?.textContent ?? ''`);
    check('card shows the receipt chip', /fetched .* · 200 · application\/json/.test(chip), chip);

    const tokOf = `(/data (blob:[0-9a-f]{64})/.exec(__lit.doc.cards().find(c => c.id === '${local}')?.text ?? '') ?? [])[1] ?? null`;
    const tok0 = await ev(tokOf);
    await ev(`__lit.refetchData('${local}')`);
    const head2 = await ev(receiptOf(local));
    check('↻ with the same bytes renews the receipt', /WARC-Nina-Revisits: 1/.test(head2 ?? ''), head2);
    const tok1 = await ev(tokOf);
    check('↻ keeps the same blob', !!tok0 && tok0 === tok1, `${tok0} → ${tok1}`);

    // ── url: file → pinned token + receipt ─────────────────────────
    const vfs = await ev(`(() => {
        const id = __lit.doc.page.addCard(0, 400, 420, 'vfs', '=== lib.json ===\\nurl:' + location.origin + '/library.json\\n');
        __lit.doc.dirty(); __lit.syncCards(); return id;
    })()`);
    const files = await ev(`__lit.vfsFiles()`);
    check('url: file resolves', typeof files?.['lib.json'] === 'string' && files['lib.json'].startsWith('{'), JSON.stringify(files).slice(0, 120));
    await d.poll(`/blob:[0-9a-f]{64} \\d+/.test(__lit.doc.cards().find(c => c.id === '${vfs}')?.text ?? '')`, Boolean, { timeout: 5000 }).catch(() => {});
    const vtext = await ev(`__lit.doc.cards().find(c => c.id === '${vfs}')?.text ?? ''`);
    const pin = /url:\S+ blob:([0-9a-f]{64}) (\d+)/.exec(vtext);
    check('url: token pinned to its hash', !!pin, vtext);
    if (pin) {
        await d.poll(`!!__lit.doc.page.fetchRecord('${pin[1]}')`, Boolean, { timeout: 5000 }).catch(() => {});
        const vhead = await ev(`__lit.doc.page.fetchRecord('${pin[1]}') ?? ''`);
        check('url: file has a receipt', vhead.includes('/library.json'), vhead);
        await ev(`__lit.doc.page.pruneBlobs()`);
        check('pinned receipt survives prune', !!(await ev(`__lit.doc.page.fetchRecord('${pin[1]}')`)));
    }

    // ── export ─────────────────────────────────────────────────────
    const ex = await ev(`(async () => {
        const gz = __lit.doc.page.exportWarc();
        const { recordsOf } = await __lit.mod('warckit');
        const recs = await recordsOf(gz);
        return { n: gz.length, warcinfo: recs[0]?.warcType === 'warcinfo', snap: recs.some((r) => r.uri.endsWith('/world/snapshot.json') && r.payload.length > 0) };
    })()`);
    check('exportWarc carries the data receipt', ex.n > 0 && ex.warcinfo && ex.snap, JSON.stringify(ex));

    // ── proxy tier: a CORS-less remote through /__fetch?warc=1 ─────
    await d.openPage('meridian-games', { listed: true });
    const dc = await ev(`__lit.cards.find(c => c.kind === 'data')?.id ?? null`);
    if (dc) {
        // opening the page already kicked this card's fetch
        await ev(`__lit.refetchData('${dc}')`);
        await d.poll(`${receiptOf(dc)} !== null || /http (429|5\\d\\d)|failed/i.test(__lit.status ?? '')`, Boolean, { timeout: 25000 }).catch(() => {});
        const ph = await ev(receiptOf(dc));
        const st = await ev('__lit.status ?? ""');
        if (!ph && /http (429|5\d\d)|failed/i.test(st)) console.log(`  SKIP proxy tier — remote unavailable (${st})`);
        else {
            check('proxy tier is a response record', /WARC-Type: response/.test(ph ?? '') && /HTTP\/1\.1 \d{3}/.test(ph ?? ''), ph);
            check('proxy record keeps headers CORS hid', /^[A-Za-z-]+: /m.test((ph ?? '').split('\r\n\r\n')[1] ?? ''), ph);
        }
    } else console.log('  SKIP proxy tier — meridian-games has no data card');
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'PASS warc' : 'FAIL warc');
process.exit(ok ? 0 : 1);
