// Streaming `data` cards (host/streamtab + StreamGrid): a 1,000,000-row
// table opens from a `data-stream gen:1000000` line, the grid keeps only
// its scroll window in the DOM, and the question lines are answered over
// every row by the Rust table, one row group at a time.
//   1. The table opens (index pass) in under 200 ms and the badge says
//      "1,000,000 rows · streaming".
//   2. The DOM holds fewer than 120 row elements, at the top, at row
//      500,000, at row 999,990 and at the very end.
//   3. "go to row" (typed, real keys) lands on rows 500,000 and 999,990
//      with the exact cells the generator's formulas give.
//   4. Wheel input scrolls the scaled scroller and the window follows.
//   5. The question lines answer over all 1,000,000 rows and match the
//      formulas; a new question typed in the ask box is answered too.
//   6. The JS heap stays bounded: the card adds a few MB at most and
//      scrolling adds nothing; the bytes live in wasm memory.
//   7. Light and dark both draw the badge readably; at phone width the
//      page does not scroll sideways. No console errors.
// r[verify data.stream.card]
// r[verify data.stream.grid]
// r[verify data.stream.wasm]
// r[verify data.stream.pushdown]
import { writeFileSync, mkdirSync } from 'node:fs';
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const N = 1_000_000;
const CITIES = ['Oslo', 'Lima', 'Pune', 'Kyiv', 'Baku', 'Rome', 'Cairo', 'Quito'];
const MONTH = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
// the generator's formulas (host/streamtab/src/synth.rs)
const city = (r) => CITIES[(7 * r + Math.floor(r / 1000)) % 8];
const qty = (r) => (37 * r) % 1000;
const price = (r) => {
    const c = (7919 * r) % 100000;
    return `${Math.floor(c / 100)}.${String(c % 100).padStart(2, '0')}`;
};
const day = (r) => {
    let d = r % 365;
    let m = 0;
    while (d >= MONTH[m]) d -= MONTH[m++];
    return `2026-${String(m + 1).padStart(2, '0')}-${String(d + 1).padStart(2, '0')}`;
};
const row = (r) => [String(r), city(r), String(qty(r)), price(r), day(r)];

// the eager answers, straight from the formulas
let qtyOver500 = 0;
let osloSum = 0;
let osloN = 0;
const byCity = new Map();
const scan999 = [];
let scan999N = 0;
for (let r = 0; r < N; r++) {
    const q = qty(r);
    if (q > 998) {
        if (scan999.length < 5 && scan999N >= 3) scan999.push([String(r), String(q)]);
        scan999N++;
    }
    if (q > 500) qtyOver500++;
    const c = city(r);
    if (c === 'Oslo') {
        osloSum += parseFloat(price(r));
        osloN++;
    }
    byCity.set(c, (byCity.get(c) ?? 0) + q);
}
const fmt = (v) => (Number.isInteger(v) ? v.toLocaleString('en-US') : v.toLocaleString('en-US', { maximumFractionDigits: 4 }));

const SHOTS = process.env.LIT_SHOTS_DIR ?? new URL('../.devnet/streaming-data/', import.meta.url).pathname;
mkdirSync(SHOTS, { recursive: true });

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const results = {};
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const heapMB = async () => {
    await d.send('HeapProfiler.collectGarbage').catch(() => {});
    const m = await d.send('Performance.getMetrics');
    const v = Object.fromEntries(m.metrics.map((x) => [x.name, x.value]));
    return v.JSHeapUsedSize / (1024 * 1024);
};

try {
    await d.send('Performance.enable').catch(() => {});
    const desktop = { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false };
    await d.send('Emulation.setDeviceMetricsOverride', desktop);
    await d.boot(BASE);
    await d.openPage('zz-streaming-data');
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await ev(`__lit.theme = 'light'; 1`);

    const heap0 = await heapMB();
    const text = `sales\ndata-stream gen:${N}\n\ncount where qty > 500\nsum(qty) by city`;
    const t0 = Date.now();
    const id = await ev(`(() => {
        const id = __lit.addCard(120, 160, 620, 'data', ${JSON.stringify(text)});
        __lit.centerOn(430, 420);
        return id;
    })()`);
    const card = `[data-card-id="${id}"]`;
    const grid = `${card} .streamgrid`;
    await d.waitFor(`document.querySelector('${grid} .sgbadge')?.dataset.rows === '${N}'`, { timeout: 30000, label: 'streaming table open' });
    const wallMs = Date.now() - t0;

    // 1: open time and badge
    const info = await ev(`(() => {
        const b = document.querySelector('${grid} .sgbadge');
        return { badge: b.innerText, openMs: Number(b.dataset.openMs), loadMs: Number(b.dataset.loadMs), detail: document.querySelector('${grid} .sgdetail').innerText };
    })()`);
    results.open = { ...info, wallMs };
    console.log(`  open: index ${info.openMs.toFixed(1)} ms, generate ${info.loadMs.toFixed(1)} ms, card to first rows ${wallMs} ms — ${info.detail}`);
    check('badge says 1,000,000 rows · streaming', info.badge === '1,000,000 rows · streaming', info.badge);
    check('index pass opens in under 200 ms', info.openMs < 200, `${info.openMs} ms`);

    const domRows = () => ev(`document.querySelectorAll('${grid} tr.sgrow').length`);
    const allTr = () => ev(`document.querySelectorAll('${grid} tr').length`);
    const rowCells = (r) => ev(`[...(document.querySelector('${grid} tr.sgrow[data-row="${r}"]')?.cells ?? [])].slice(1).map((c) => c.innerText)`);

    // 2: the window at the top
    const n0 = await domRows();
    check('top: fewer than 120 row elements', n0 > 0 && n0 < 120, `${n0}`);
    check('top: row 0 has the generator cells', JSON.stringify(await rowCells(0)) === JSON.stringify(row(0)), JSON.stringify(await rowCells(0)));
    results.domRows = { top: n0 };

    // 3: go to row (typed with real keys)
    const goTo = async (r) => {
        await d.clickEl(`${grid} .sggoin`);
        await ev(`(() => { const i = document.querySelector('${grid} .sggoin'); i.select(); return 1; })()`);
        await d.typeKeys(String(r), { cps: 60 });
        const t = Date.now();
        await d.key('Enter');
        await d.waitFor(`!!document.querySelector('${grid} tr.sgrow.sgsel[data-row="${r}"]')`, { timeout: 5000, label: `row ${r} drawn` });
        return Date.now() - t;
    };
    for (const r of [500_000, 999_990]) {
        const ms = await goTo(r);
        const cells = await rowCells(r);
        check(`row ${r.toLocaleString('en-US')}: exact cells`, JSON.stringify(cells) === JSON.stringify(row(r)), `${JSON.stringify(cells)} vs ${JSON.stringify(row(r))}`);
        const next = await rowCells(r + 5);
        check(`row ${(r + 5).toLocaleString('en-US')}: exact cells`, JSON.stringify(next) === JSON.stringify(row(r + 5)), JSON.stringify(next));
        const n = await domRows();
        check(`row ${r.toLocaleString('en-US')}: fewer than 120 row elements`, n > 0 && n < 120, `${n}`);
        const top = await ev(`(() => {
            const s = document.querySelector('${grid} .sgscroll').getBoundingClientRect();
            const t = document.querySelector('${grid} tr.sgrow[data-row="${r}"]').getBoundingClientRect();
            return t.top - s.top;
        })()`);
        const lay = await ev(`(() => {
            const sc = document.querySelector('${grid} .sgscroll');
            const tr = document.querySelector('${grid} tr.sgrow[data-row="${r}"]');
            const spc = document.querySelector('${grid} tr.sgspc');
            const first = document.querySelector('${grid} tr.sgrow');
            return { scrollTop: sc.scrollTop, scrollHeight: sc.scrollHeight, client: sc.clientHeight, rowTop: tr.offsetTop, rowH: tr.getBoundingClientRect().height,
                spacer: spc?.getBoundingClientRect().height, spacerStyle: spc?.cells[0].style.height, firstRow: first.dataset.row, head: document.querySelector('${grid} thead tr').getBoundingClientRect().height };
        })()`);
        // a jump puts the row first under the header; the last screenful
        // cannot scroll that far, so there it is just in view. The card is
        // drawn under the canvas zoom, so compare in its own scale: the
        // header's and the row's drawn heights, and the scroller's.
        const viewPx = await ev(`document.querySelector('${grid} .sgscroll').getBoundingClientRect().height`);
        const lastScreen = r > N - Math.floor((lay.client - 26) / 24);
        check(
            `row ${r.toLocaleString('en-US')} ${lastScreen ? 'is in view' : 'sits first under the header'}`,
            lastScreen ? top >= lay.head - 0.5 && top + lay.rowH <= viewPx + 0.5 : Math.abs(top - lay.head) < 0.5,
            `${top}px, header ${lay.head}px, view ${viewPx}px`,
        );
        if (!lastScreen) check(`row ${r.toLocaleString('en-US')}: offsetTop is scrollTop + 26 exactly`, lay.rowTop === lay.scrollTop + 26, JSON.stringify(lay));
        results.domRows[r] = n;
        results[`goto${r}Ms`] = ms;
    }

    // 4: wheel input (real CDP mouse wheel) moves the scaled scroller
    const box = await ev(`(() => { const r = document.querySelector('${grid} .sgscroll').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    await goTo(250_000);
    const before = await ev(`Number(document.querySelector('${grid} tr.sgrow').dataset.row)`);
    for (let i = 0; i < 6; i++) {
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: 400 });
        await d.frames(2);
    }
    await eventually(async () => (await ev(`Number(document.querySelector('${grid} tr.sgrow').dataset.row)`)) > before, { timeout: 3000 }).catch(() => {});
    const after = await ev(`Number(document.querySelector('${grid} tr.sgrow').dataset.row)`);
    check('wheel scrolls the window forward', after > before, `${before} → ${after}`);
    const wr = await ev(`(() => { const tr = document.querySelector('${grid} tr.sgrow:nth-child(4)'); return [Number(tr.dataset.row), [...tr.cells].slice(1).map((c) => c.innerText)]; })()`);
    check('after the wheel, drawn cells match their row', JSON.stringify(wr[1]) === JSON.stringify(row(wr[0])), JSON.stringify(wr));

    // the very end: the scroller reaches the last row
    await ev(`(() => { const s = document.querySelector('${grid} .sgscroll'); s.scrollTop = s.scrollHeight; return 1; })()`);
    await d.waitFor(`!!document.querySelector('${grid} tr.sgrow[data-row="${N - 1}"]')`, { timeout: 5000, label: 'last row drawn' });
    check('scroll to the end draws row 999,999', JSON.stringify(await rowCells(N - 1)) === JSON.stringify(row(N - 1)));
    const nEnd = await domRows();
    check('end: fewer than 120 row elements', nEnd > 0 && nEnd < 120, `${nEnd}`);
    results.domRows.end = nEnd;
    results.allTr = await allTr();

    // 5: question lines over every row
    const askAnswer = (q) => ev(`document.querySelector('${grid} .sgask[data-ask=${JSON.stringify(JSON.stringify(q)).slice(1, -1)}] .sga')?.innerText ?? ''`);
    await d.waitFor(`!!document.querySelector('${grid} .sgask .sga')`, { timeout: 10000, label: 'answers drawn' });
    const a1 = await askAnswer('count where qty > 500');
    check('count where qty > 500 matches the formulas', a1 === `= ${fmt(qtyOver500)}`, `${a1} vs = ${fmt(qtyOver500)}`);
    const groups = await ev(`[...document.querySelectorAll('${grid} .sgask[data-ask="sum(qty) by city"] .sggroup tbody tr')].map((tr) => [...tr.cells].map((c) => c.innerText))`);
    const wantGroups = [...byCity.entries()].map(([k, v]) => [k, fmt(v)]);
    check('sum(qty) by city matches the formulas', JSON.stringify(groups) === JSON.stringify(wantGroups), `${JSON.stringify(groups)} vs ${JSON.stringify(wantGroups)}`);
    // a new question, typed
    const q3 = 'mean(price) where city == Oslo';
    // The answers make the card taller than the window (the group table has
    // a row per city), so pan down until the ask box is in view, as a
    // person would. The card is 620 px wide on the page, which gives the zoom.
    await ev(`(() => {
        const i = document.querySelector('${grid} .sgaskin').getBoundingClientRect();
        const zoom = document.querySelector('${card}').getBoundingClientRect().width / 620;
        const over = i.bottom + 40 - innerHeight;
        if (over > 0) __lit.centerOn(430, 420 + over / zoom);
        return 1;
    })()`);
    await d.frames(2);
    await d.clickEl(`${grid} .sgaskin`).catch(async (e) => {
        // say where the box is: off the window, or under something
        const at = await ev(`JSON.stringify((() => { const r = (el) => { const b = el?.getBoundingClientRect(); return b && [Math.round(b.left), Math.round(b.top), Math.round(b.width), Math.round(b.height)]; }; const i = document.querySelector('${grid} .sgaskin'); return { input: r(i), card: r(i?.closest('.card')), view: [innerWidth, innerHeight] }; })())`).catch(() => '?');
        throw new Error(`${e.message}; ${at}`);
    });
    await d.typeKeys(q3, { cps: 80 });
    const tq = Date.now();
    await d.key('Enter');
    await d.waitFor(`!!document.querySelector('${grid} .sgask[data-ask="${q3}"] .sga')`, { timeout: 15000, label: 'typed question answered' });
    const a3 = await askAnswer(q3);
    const meta3 = await ev(`document.querySelector('${grid} .sgask[data-ask="${q3}"] .sgmeta')?.innerText ?? ''`);
    check('typed mean(price) where city == Oslo matches', a3 === `= ${fmt(osloSum / osloN)}`, `${a3} vs = ${fmt(osloSum / osloN)}`);
    check('the typed question landed in the card text', (await ev(`__lit.cards.find((c) => c.id === '${id}').text`)).includes(q3));
    results.typedAsk = { answer: a3, meta: meta3, ms: Date.now() - tq };
    results.askMeta = await ev(`[...document.querySelectorAll('${grid} .sgask')].map((a) => a.dataset.ask + ' → ' + (a.querySelector('.sgmeta')?.innerText ?? ''))`);

    // the relation scan (streamScan): filter + projection in Rust, one page out
    const sc = await ev(`__lit.mod('streamtab').then((m) => m.streamScan('gen:${N}', 'id, qty', 'qty > 998', 3, 5))`);
    check('streamScan pages the matching rows', sc?.matched === scan999N && JSON.stringify(sc.rows) === JSON.stringify(scan999), JSON.stringify(sc)?.slice(0, 300));

    // 6: heap
    const heap1 = await heapMB();
    for (const r of [123_456, 777_777, 31_415, 999_000, 0]) await goTo(r);
    const heap2 = await heapMB();
    results.heapMB = { before: +heap0.toFixed(1), afterOpen: +heap1.toFixed(1), afterScrolls: +heap2.toFixed(1) };
    results.wasmMB = await ev(`__lit.wasmHeaps?.().then((h) => h.literate).catch(() => null)`);
    console.log(`  heap: ${heap0.toFixed(1)} MB → ${heap1.toFixed(1)} MB (card + answers) → ${heap2.toFixed(1)} MB (after 5 jumps); wasm memory ${results.wasmMB} MB`);
    check('the card adds under 16 MB of JS heap for 1,000,000 rows', heap1 - heap0 < 16, `${(heap1 - heap0).toFixed(1)} MB`);
    check('scrolling adds under 4 MB of JS heap', heap2 - heap1 < 4, `${(heap2 - heap1).toFixed(1)} MB`);

    // 7: light, dark, phone width
    const shot = async (name) => {
        const r = await ev(`(() => { const b = document.querySelector('${grid}').getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height }; })()`);
        const png = await d.send('Page.captureScreenshot', { format: 'png', clip: { ...r, scale: 1 } });
        writeFileSync(`${SHOTS}${name}.png`, Buffer.from(png.data, 'base64'));
    };
    const contrast = () =>
        ev(`(() => {
            const b = document.querySelector('${grid} .sgbadge');
            const c = getComputedStyle(b).color;
            const td = getComputedStyle(document.querySelector('${grid} tr.sgrow td:nth-child(2)')).color;
            return { badge: c, cell: td };
        })()`);
    await shot('streaming-light');
    const light = await contrast();
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
    await ev(`__lit.theme = 'dark'; 1`);
    await d.frames(3);
    await shot('streaming-dark');
    const dark = await contrast();
    check('dark mode recolors the cells', light.cell !== dark.cell, `${light.cell} vs ${dark.cell}`);
    results.colors = { light, dark };
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await d.frames(4);
    const overflow = await ev(`document.documentElement.scrollWidth - document.documentElement.clientWidth`);
    const gridOverflow = await ev(`(() => { const g = document.querySelector('${grid}'); return g ? g.scrollWidth - g.clientWidth : 0; })()`);
    check('phone width: the page does not scroll sideways', overflow <= 0, `${overflow}px`);
    check('phone width: the grid box does not overflow (its table scrolls inside)', gridOverflow <= 0, `${gridOverflow}px`);
    results.phoneOverflowPx = { page: overflow, grid: gridOverflow };
    await d.send('Emulation.setDeviceMetricsOverride', desktop);

    // the two environment probes other suites skip too: the opt-in
    // ink-reader on 127.0.0.1:7347 and the diff server's health route
    const probe = /127\.0\.0\.1:7347\/health|\/__diff\/health/;
    const errs = d.consoleErrors.filter((e) => !probe.test(e));
    results.consoleErrors = { real: errs.length, probes: d.consoleErrors.length - errs.length };
    check('no console errors', errs.length === 0, errs.slice(0, 5).join(' | '));
    console.log('RESULTS ' + JSON.stringify(results));
} catch (e) {
    console.log('  FAIL threw:', e?.stack ?? e);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'streaming_data: ok' : 'streaming_data: FAIL');
process.exit(ok ? 0 : 1);
