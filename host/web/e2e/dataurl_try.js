// `data-url` cards: the host fetches the remote JSON (the dev server's
// /__fetch passthrough covers hosts without CORS headers), stores it as
// a page blob (`data blob:<hash>` in the card text) so the page goes
// self-contained, and `data("name")` parses it via `from_json`,
// `meridian-games` charts its `query {}` views of the lobby's
// finished-games log.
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

try {
    await d.boot(BASE);
    await d.openPage('meridian-games', { listed: true });

    // the seeded cards: code, the remote `games` table, six charts
    const kinds = await ev(
        `__lit.cards.map(c => c.kind).sort().join(',')`,
    );
    check('seeds code + data + 6 charts', kinds === 'chart,chart,chart,chart,chart,chart,code,data', kinds);

    // the fetch lands through /__fetch (the worker sends no CORS
    // header) and stores the JSON as a page blob, the card text holds
    // name + marker + `data blob:<hash>`, the bytes sit in blobs
    const dc = `__lit.cards.find(c => c.kind === 'data')`;
    const body = `(() => {
        const l = ((${dc})?.text.split('\\n')[2] ?? '').trim();
        const m = /^data (blob:[0-9a-f]{64})$/.exec(l);
        if (!m) return null;
        const b = __lit.doc.page.blob(m[1]);
        return b ? new TextDecoder().decode(b) : null;
    })()`;
    // The card fetches a live remote endpoint (meridian lobby). If the
    // remote refuses (rate limit 429 / 5xx / offline) this run can't say
    // anything about the app, SKIP, don't fail.
    const landed = await d.poll(`${body} !== null || (/data 'games': http (429|5\\d\\d)|offline|failed to fetch/i.test(__lit.status ?? '') ? 'remote:' + __lit.status : false)`, Boolean, { timeout: 20000 });
    if (typeof landed.value === 'string') {
        console.log(`SKIP — remote endpoint unavailable (${landed.value.slice(7)})`);
        await d.close();
        await closeVite();
        process.exit(2);
    }
    await d.waitFor(`${body} !== null`, { timeout: 1000, label: 'data blob lands' });
    check(
        'endpoint fetched into a page blob',
        await ev(`${body}.includes('"games"')`),
    );
    check(
        'name + marker line survive the writeback',
        await ev(`(() => { const t = (${dc}).text.split('\\n'); return t[0] === 'games' && t[1].startsWith('data-url '); })()`),
    );

    // every chart card renders, a `charterr` means a spec or a
    // dataframe verb failed. Bar/point/line marks draw with uPlot (a
    // canvas, no <svg>); the prim marks still produce one, either
    // counts as rendered.
    const rendered = `[...document.querySelectorAll('.chartfig')].filter((f) => f.querySelector('svg,.uplot')).length`;
    await d.waitFor(`${rendered} >= 6`, {
        timeout: 30000,
        label: 'six charts drawn',
    });
    const errs = await ev(`[...document.querySelectorAll('.charterr')].map(e => e.textContent)`);
    check('no chart errors', errs.length === 0, JSON.stringify(errs));

    // ↻ refetches and replaces the body, the card still parses after
    const cardId = await ev(`(${dc}).id`);
    await ev(`document.querySelector('[data-card-id="${cardId}"] .databtn').click()`);
    await d.waitFor(`${body} !== null && ${body}.includes('"total"')`, { timeout: 20000, label: 'refetch body' });
    check('↻ refetch keeps the table', true);
    await d.waitFor(`${rendered} >= 6`, { timeout: 30000, label: 'six charts after refetch' });
    check('charts still render after refetch', true);
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
