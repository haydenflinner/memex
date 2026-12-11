// Deal's playable page, end to end in Chrome. Real keypresses drive the
// Nina game; saves must appear as ordinary page save cards. No synthetic
// input events and no rules reimplementation in the test.
// r[verify game.deal.playable]
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

const { base: BASE, close: closeVite } = await serve();
let pass = 0, fail = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    cond ? pass++ : fail++;
};
const d = await Driver.launch({ args: ['--window-size=1400,950'] });
const ev = (e) => d.eval(e, true);
const texts = async () => (await ev(`(__lit.game.rep()?.prims ?? []).filter((p) => p.text !== undefined).map((p) => p.text)`)) ?? [];
const saveCards = async () => (await ev(`__lit.cards.filter((c) => c.kind === 'save').map((c) => c.text)`)) ?? [];
const shot = async (path) => writeFileSync(path, Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
const frames = async () => await ev('__lit.game.frames()');
const status = async () => (await texts()).find((t) => /turn · /.test(t) || / response \(/.test(t) || / owes /.test(t)) ?? '';
const playCount = async () => {
    const m = (await status()).match(/· (\d)\/3 plays/);
    return m ? Number(m[1]) : -1;
};
const press = async (key) => {
    const f = await frames();
    await d.key(key);
    await d.waitFor(`__lit.game.frames() > ${f}`, { timeout: 5000, label: `${key} frame` });
};
const responseOpen = async () => {
    const s = await status();
    return !!s && !s.includes(' turn · ');
};

async function playKey(key) {
    const before = await playCount();
    await press(key);
    const after = await playCount();
    const opened = await responseOpen();
    return { ok: before >= 0 && (after === before + 1 || opened), key, before, after, opened, status: await status() };
}

async function scriptedRentPlay() {
    // The opening game is deterministic (seed 101). The first arrow in
    // the test selects the second hand card; this choreography lays a
    // brown property, lays the orange/purple wild as orange, then plays
    // the matching rent card. It is input choreography only: the Nina
    // kernel still decides legality, amount, debt, and payment.
    const first = await playKey('l');
    if (!first.ok) return { ok: false, step: 'lay brown', first };
    await press('ArrowRight');
    await press('ArrowRight');
    const second = await playKey('l');
    if (!second.ok) return { ok: false, step: 'lay wild', first, second };
    await press('ArrowRight');
    const third = await playKey('r');
    if (!third.ok) return { ok: false, step: 'charge rent', first, second, third };
    return { ok: true, first, second, third, status: await status() };
}

async function settleResponses() {
    // Hot-seat the response owner: accept the pending attack/debt, then
    // use the page's explicit auto-pay action when payment is due.
    for (let i = 0; i < 10; i++) {
        if (!(await responseOpen())) return true;
        await press('k');
        if (await responseOpen()) await press('y');
    }
    return !(await responseOpen());
}

async function endTurn() {
    for (let i = 0; i < 4; i++) {
        await press('e');
        if ((await status()).startsWith('p1 turn')) return true;
        // Pass Go can take the hand over seven; the rules require an
        // explicit discard before the turn may end.
        await press('d');
    }
    return (await status()).startsWith('p1 turn');
}

try {
    await d.boot(`${BASE}?nomint`);
    await d.openPage('games/deal', { timeout: 90000 });
    await d.eval('__lit.game.on() || __lit.game.start()', true, 120000);
    await d.waitFor('__lit.game.on() && __lit.game.frames() > 4', { timeout: 60000, label: 'deal running' });
    check('the deal game starts from the bundled page', true);

    await d.waitFor(`__lit.cards.some((c) => c.kind === 'save' && c.text.startsWith('deal-save-1\\ndeal-v1'))`, { timeout: 20000, label: 'bundled example save' });
    const saves0 = await saveCards();
    check('three example games are document save cards', saves0.filter((x) => x.startsWith('deal-save-')).length >= 3, JSON.stringify(saves0.map((x) => x.split('\n')[0])));
    await d.waitFor(`(__lit.game.rep()?.prims ?? []).some((p) => p.text === 'save inventory')`, { timeout: 10000, label: 'save inventory' });
    check('the save inventory is visible in the playable page', (await texts()).some((t) => t.includes('1 · 2p · p0 to move')), (await texts()).filter((t) => t.includes(' · ')).slice(0, 10).join(' | '));

    const cardRows = await d.eval(`(__lit.cards.find((c) => c.kind === 'prose' && c.text.startsWith('// print-data deal-cards\\n'))?.text ?? '').split('\\n').filter((l) => l.includes(',')).length - 1`, true);
    check('the physical deck ships as 106 editable rows', cardRows === 106, String(cardRows));
    // DOM order follows the page's z-order, not template kind: the one-page
    // zone mat can be the first `.printproj`. Choose the projection by its
    // evidence, not by accidental element order.
    await d.waitFor(`[...document.querySelectorAll('.printproj')].some((e) => Number(e.dataset.printPages) >= 30 && Number(e.dataset.printPdfBytes) > 10000 && !e.dataset.printError)`, { timeout: 90000, label: 'deal print projection' });
    const print = await d.eval(`[...document.querySelectorAll('.printproj')].map((e) => ({ pages: Number(e.dataset.printPages), pdf: Number(e.dataset.printPdfBytes), error: e.dataset.printError })).find((p) => p.pages >= 30)`, true);
    check('print projection composes duplex card sheets as a PDF', print.pages >= 30 && print.pdf > 10000 && !print.error, JSON.stringify(print));
    await d.waitFor(`[...document.querySelectorAll('.printproj')].some((e) => Number(e.dataset.printPages) === 1 && Number(e.dataset.printPdfBytes) > 1000 && !e.dataset.printError)`, { timeout: 90000, label: 'zone print projection' });
    check('the labeled-zone table mat composes as its own one-page PDF', true);

    const before = (await texts()).filter((t) => t.startsWith('selected ')).join('|');
    await press('ArrowRight');
    // A key can be accepted on one frame and first shape the drawn text on
    // the next. Wait for the observable selection change rather than
    // sampling a fixed one-frame boundary.
    const beforeJson = JSON.stringify(before);
    await d.waitFor(`(__lit.game.rep()?.prims ?? []).filter((p) => p.text !== undefined && p.text.startsWith('selected ')).map((p) => p.text).join('|') !== ${beforeJson}`, { timeout: 5000, label: 'selection text changes' });
    const after = (await texts()).filter((t) => t.startsWith('selected ')).join('|');
    check('a real arrow-key press moves the hand selection', before !== after, `${before} → ${after}`);

    const played = await scriptedRentPlay();
    check('real keys lay properties and charge rent through the rules kernel', played.ok, JSON.stringify(played));
    check('a rent debt response can be accepted and resolved', await settleResponses(), await status());
    check('the turn really passes after play and responses', await endTurn(), await status());

    await press('u');
    // Slot 1 already exists as a bundled example, so the write proof has to
    // wait for the post-play metadata itself; game saves are debounced page
    // writes, not synchronous text replacement.
    await d.waitFor(`__lit.cards.some((c) => c.kind === 'save' && c.text.startsWith('deal-save-1\\ndeal-v1') && (c.text.split('\\n')[2] ?? '').startsWith('meta|2|1|0|-1|'))`, { timeout: 10000, label: 'save write' });
    const save1 = (await saveCards()).find((x) => x.startsWith('deal-save-1\n')) ?? '';
    check('u writes the live game as inspectable deal-v1 document text', save1.includes('\nmeta|') && save1.includes('\nhand|'), save1.slice(0, 100));
    check('the save records the post-play turn state', save1.split('\n')[2]?.startsWith('meta|2|1|0|-1|'), save1.split('\n')[2] ?? '');

    await press('n');
    check('n starts a different in-memory game', (await status()).startsWith('p0 turn'), await status());
    await press('i');
    await d.waitFor(`(__lit.game.rep()?.prims ?? []).some((p) => p.text === 'loaded slot 1')`, { timeout: 10000, label: 'load message' });
    check('i loads the document save back into the running game', (await status()).startsWith('p1 turn'), await status());

    await shot('/tmp/deal-e2e.png');
    console.log('  evidence: /tmp/deal-e2e.png');
    const errs = d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(e)) && !/favicon|\/src\/bundle\.ts|pkg\(-lite\)? is stale|127\.0\.0\.1:7347|__diff\/health|ERR_CONNECTION_REFUSED/i.test(e));
    check('no page console errors', !errs.length, errs.slice(0, 2).join(' | '));
} catch (e) {
    const diag = await ev(`({ status: window.__lit?.status ?? '', on: __lit?.game?.on?.() ?? false, frames: __lit?.game?.frames?.() ?? -1, load: window.__lit?.gameLoad?.error ?? '' })`).catch((x) => ({ diagError: String(x) }));
    check('suite ran to the end', false, `${e?.stack ?? String(e)}
app=${JSON.stringify(diag)}
console=${d.consoleErrors.slice(0, 8).join(' | ')}`);
    await shot('/tmp/deal-e2e-fail.png').catch(() => {});
} finally {
    await d.close();
    await closeVite();
}
console.log(`deal: ${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
