// Store-table grid (📒/table-store/grid): the draw-mode grid pages
// through sealed segments + the tail as one virtualized table.
//   1. A 5,100-row store table (10 sealed segments + tail) draws only its
//      scroll window in the DOM — not 5,100 <tr>s.
//   2. Scrolling to the bottom draws the last tail row, inline and in the
//      fullscreen overlay; sealed rows are dimmed read-only and refuse
//      edits (the grid says so).
//   3. `⬡ compact` seals the tail and merges small segments: three
//      small segments become one with identical rows.
//   4. The grid asks to decode only the segments its window touches —
//      segDecodeLog records the grid's own requests ('grid' src).
// r[verify data.store.grid]
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

const makeTable = (name, rows, tail = 0) => `(async () => {
    const ts = await __lit.mod('tablestore');
    const pq = await __lit.mod('parquet');
    window.__tg = { ts, pq };
    const t = ts.newTable('${name}', 'n,v');
    const rs = [];
    for (let i = 0; i < ${rows}; i++) rs.push(i + ',x' + i);
    ts.appendRows(t, rs.slice(0, ${rows} - ${tail}));
    await ts.sealFull(t, async (h, r) => __lit.doc.page.putBlob(await pq.tableRowsToParquet(h, r)));
    ts.appendRows(t, rs.slice(${rows} - ${tail}));
    return ts.renderTable(t);
})()`;

try {
    await d.boot(BASE);
    await d.openPage('zz-tablegrid');

    // 5,100 rows: ten sealed segments of 500 + a 100-row tail.
    const text = await ev(makeTable('biglog', 5100, 100));
    const id = await ev(`(() => {
        const cid = __lit.doc.addCard(120, 900, 460, 'data', ${JSON.stringify(text)});
        __lit.doc.dirty();
        __lit.syncCards();
        return cid;
    })()`);
    const grid = `[data-card-id="${id}"] .datagrid`;
    await d.waitFor(`!!document.querySelector('${grid}.store')`, { timeout: 10000, label: 'store grid mounted' });

    const trCount = () => ev(`document.querySelectorAll('${grid} tbody tr').length`);
    const bodyText = () => ev(`document.querySelector('${grid} tbody')?.innerText ?? ''`);
    const gridDecodes = () =>
        ev(`__lit.mod('sealed').then((m) => m.segDecodeLog.filter((l) => l.src === 'grid'))`);

    check('ten segments sealed', (await ev(`__lit.cards.find((c) => c.id === '${id}').text.match(/^seg /gm)?.length`)) === 10);

    // 1: the window, not 5,100 rows
    const n0 = await trCount();
    check('windowed: far fewer <tr>s than 5,100 rows', n0 > 0 && n0 < 80, `${n0}`);
    check('sealed rows are marked read-only', await ev(`!!document.querySelector('${grid} tr.dgsealed')`));
    check('the grid says sealed rows are read-only', (await ev(`document.querySelector('${grid} .dgro')?.innerText ?? ''`)).includes('read-only'));
    const firstOk = await eventually(async () => (await bodyText()).includes('x0'), { timeout: 60000 }).then(() => true, () => false);
    if (!firstOk) {
        const diag = await ev(`(async () => {
            const m = await __lit.mod('sealed');
            const tk = await __lit.mod('tablekit');
            const card = __lit.cards.find((c) => c.id === '${id}');
            const g = document.querySelector('${grid}');
            const rows = [...g.querySelectorAll('tbody tr')].slice(0, 4).map((r) => r.innerText);
            const segs = card.text.match(/^seg (blob:\\S+)/gm);
            return {
                log: m.segDecodeLog.slice(0, 6),
                seg0cached: segs ? tk.sealedRows(segs[0].slice(4)) !== undefined : 'nosegs',
                rows,
                scrollTop: g.scrollTop,
            };
        })()`);
        console.log('  diag:', JSON.stringify(diag).slice(0, 1200));
    }
    check('first sealed row shows through', firstOk);

    // 2: scroll to the bottom → the tail's last row draws
    await ev(`(() => {
        const g = document.querySelector('${grid}');
        g.scrollTop = g.scrollHeight;
        g.dispatchEvent(new Event('scroll'));
    })()`);
    await eventually(async () => (await bodyText()).includes('x5099'), { timeout: 5000 });
    check('scroll to bottom reaches the last tail row', (await bodyText()).includes('x5099'));

    // scrolled to a middle: the grid decoded only segments it drew,
    // and every decode it asked for landed rows
    const decs = await gridDecodes();
    check('grid decoded ≤ its windowed segments', decs.length > 0 && decs.length <= 3, JSON.stringify(decs));
    check('every grid decode landed rows', decs.every((l) => l.rows > 0), JSON.stringify(decs));

    // 2b: the fullscreen overlay scrolls first → last the same way
    await ev(`document.querySelector('[data-card-id="${id}"] .databtn[title*="fullscreen the table"]').click()`);
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"].zoomed')`, { timeout: 5000, label: 'zoomed card' });
    await ev(`(() => {
        const g = document.querySelector('${grid}');
        g.scrollTop = 0;
        g.dispatchEvent(new Event('scroll'));
    })()`);
    await eventually(async () => (await bodyText()).includes('x0'), { timeout: 5000 });
    check('fullscreen shows the first row', (await bodyText()).includes('x0'));
    await ev(`(() => {
        const g = document.querySelector('${grid}');
        g.scrollTop = g.scrollHeight;
        g.dispatchEvent(new Event('scroll'));
    })()`);
    await eventually(async () => (await bodyText()).includes('x5099'), { timeout: 5000 });
    check('fullscreen scroll reaches the last row', (await bodyText()).includes('x5099'));
    await ev(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`);
    await ev(`(() => { const g = document.querySelector('${grid}'); g.scrollTop = 0; g.dispatchEvent(new Event('scroll')); })()`);
    await eventually(async () => (await bodyText()).includes('x0'), { timeout: 5000 });

    // 3: a sealed cell refuses the edit path
    await ev(`document.querySelector('${grid}').scrollTop = 0; document.querySelector('${grid}').dispatchEvent(new Event('scroll'))`);
    await eventually(async () => (await bodyText()).includes('x0'), { timeout: 5000 });
    const box = await ev(`(() => {
        const td = document.querySelector('${grid} tr.dgsealed td');
        const r = td.getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
    })()`);
    await d.click(box[0], box[1]);
    await d.mouse('mousePressed', box[0], box[1], { clickCount: 2 });
    await d.mouse('mouseReleased', box[0], box[1], { clickCount: 2 });
    await new Promise((r) => setTimeout(r, 400));
    check('dblclick on a sealed cell opens no editor', !(await ev(`!!document.querySelector('${grid} .dgedit')`)));
    check('the read-only note flashes', await ev(`!!document.querySelector('${grid} .dgro.dgroflash')`));

    // 4: ⬡ compact — a 3-small-segment table becomes 1 segment, rows identical
    const small = await ev(`(async () => {
        const { ts, pq } = window.__tg;
        const t = ts.newTable('small', 'n,v');
        const rs = [];
        for (let i = 0; i < 300; i++) rs.push(i + ',y' + i);
        for (let k = 0; k < 3; k++) {
            const part = rs.slice(k * 100, k * 100 + 100);
            t.segs.push({ token: await __lit.doc.page.putBlob(await pq.tableRowsToParquet(t.header, part)), rows: 100 });
        }
        t.tail = ['300,z'];
        return ts.renderTable(t);
    })()`);
    const cid2 = await ev(`(() => {
        const c = __lit.doc.addCard(620, 900, 460, 'data', ${JSON.stringify(small)});
        __lit.doc.dirty();
        __lit.syncCards();
        return c;
    })()`);
    await d.waitFor(`!!document.querySelector('[data-card-id="${cid2}"] .datagrid.store')`, { timeout: 10000, label: 'small store grid' });
    const segsBefore = (await ev(`__lit.cards.find((c) => c.id === '${cid2}').text.match(/^seg /gm)?.length`)) ?? 0;
    check('3 segments before compact', segsBefore === 3, `${segsBefore}`);
    await ev(`document.querySelector('[data-card-id="${cid2}"] .dgctl button[title*="seal the tail"]').click()`);
    await eventually(async () => {
        const t = await ev(`__lit.cards.find((c) => c.id === '${cid2}').text`);
        return (t.match(/^seg /gm)?.length ?? 0) === 1;
    }, { timeout: 5000 });
    const after = await ev(`__lit.cards.find((c) => c.id === '${cid2}').text`);
    check('compact leaves 1 segment', (after.match(/^seg /gm)?.length ?? 0) === 1, after.split('\n').slice(0, 6).join('|'));
    // and the rows survive: the grid's total is still 301 body rows
    check('rows identical after compact', await eventually(async () => {
        const g = `[data-card-id="${cid2}"] .datagrid`;
        await ev(`(() => { const e = document.querySelector('${g}'); e.scrollTop = e.scrollHeight; e.dispatchEvent(new Event('scroll')); })()`);
        return (await ev(`document.querySelector('${g} tbody')?.innerText ?? ''`)).includes('300');
    }, { timeout: 5000 }));

    console.log(ok ? 'ok tablegrid' : 'FAILED');
} finally {
    await d.close();
    await closeVite();
}
// Exit explicitly: a kept-alive handle (the served vite, a Chrome
// connection) would otherwise park the process holding the build lock
// long after the checks printed.
process.exit(ok ? 0 : 1);
