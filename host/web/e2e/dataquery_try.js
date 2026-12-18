// Data-card query builder (draw mode):
//   1. ƒ opens the builder popover over the grid.
//   2. Column checkboxes, filter rows, sort and take lines live-write
//      the `query {}` preview.
//   3. "+ table card" drops a `let` bound to the query into a new code card, which
//      compiles and typesets the filtered frame beside it.
//   4. "+ chart card" emits a `chart` spec (x/y picked → enabled).
import { Driver, settled } from './drive.js';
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
    await d.openPage('zz-dataquery');

    const id = await ev(`(() => {
        const cid = __lit.doc.addCard(120, 900, 560, 'data',
            'bills\\nmonth,kwh,region\\njan,420,west\\nfeb,510,west\\nmar,300,east');
        __lit.doc.dirty();
        __lit.syncCards();
        return cid;
    })()`);
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .datagrid')`, { label: 'grid' });
    await ev(`__lit.centerOn(120 + 230, 900 + 80)`);
    await d.frames();

    // 1, ƒ opens the builder.
    await ev(`document.querySelector('[data-card-id="${id}"] .databtns button[title^="query builder"]').click()`);
    await d.waitFor(`!!document.querySelector('.dqmenu .dqsrc')`, { label: 'builder open' });
    const preview0 = await ev(`document.querySelector('.dqmenu .dqsrc')?.textContent`);
    check('preview shows the bare query', /query \{/.test(preview0) && /data\("bills"\)!/.test(preview0), preview0?.slice(0, 120));

    // 2, filter row: kwh > 400.
    await ev(`(() => {
        const btns = [...document.querySelectorAll('.dqmenu button')];
        btns.find((b) => b.textContent === '+ filter').click();
    })()`);
    await d.waitFor(`[...document.querySelectorAll('.dqmenu .dqrow')].some((r) => r.querySelector('.dqval'))`, { timeout: 5000, label: 'filter row' });
    await ev(`(() => {
        const row = [...document.querySelectorAll('.dqmenu .dqrow')]
            .find((r) => r.querySelector('.dqval'));
        if (!row) throw new Error('no filter row');
        const selects = row.querySelectorAll('select');
        selects[0].value = 'kwh'; selects[0].dispatchEvent(new Event('change', { bubbles: true }));
        selects[1].value = '>';   selects[1].dispatchEvent(new Event('change', { bubbles: true }));
        const inp = row.querySelector('input');
        inp.value = '400'; inp.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    const preview1 = await settled(async () => await ev(`document.querySelector('.dqmenu .dqsrc')?.textContent`), (preview1) => /filter kwh > 400/.test(preview1));
    check('filter lands in the preview', /filter kwh > 400/.test(preview1), preview1);

    // sort by kwh desc, take 2.
    await ev(`(() => {
        const row = [...document.querySelectorAll('.dqmenu .dqrow')]
            .find((r) => [...r.querySelectorAll('.dqlabel')].some((l) => l.textContent === 'sort'));
        const selects = row.querySelectorAll('select');
        selects[0].value = 'kwh'; selects[0].dispatchEvent(new Event('change', { bubbles: true }));
        const take = row.querySelector('.dqtake');
        take.value = '2'; take.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    const preview2 = await settled(async () => await ev(`document.querySelector('.dqmenu .dqsrc')?.textContent`), (preview2) => /sort -kwh/.test(preview2) && /take 2/.test(preview2));
    check('sort + take land', /sort -kwh/.test(preview2) && /take 2/.test(preview2), preview2);

    // uncheck 'region' → select line.
    await ev(`(() => {
        const lab = [...document.querySelectorAll('.dqmenu .dqcol')].find((l) => l.textContent.trim().endsWith('region'));
        lab.querySelector('input[type=checkbox]').click();
    })()`);
    const preview3 = await settled(async () => await ev(`document.querySelector('.dqmenu .dqsrc')?.textContent`), (preview3) => /select month kwh/.test(preview3));
    check('unchecking a column emits select', /select month kwh/.test(preview3), preview3);

    // 3, emit the table card.
    await ev(`(() => {
        [...document.querySelectorAll('.dqmenu button')].find((b) => b.textContent === '+ table card').click();
    })()`);
    await d.holds(`__lit.cards.some((k) => k.kind === 'code' && k.text.includes('bills_table'))`, { timeout: 5000 });
    const emitted = await ev(`(() => {
        const c = __lit.cards.find((k) => k.kind === 'code' && k.text.includes('bills_table'));
        return c ? c.text : null;
    })()`);
    check('code card emitted', !!emitted && /let bills_table = query \{/.test(emitted), emitted?.slice(0, 160));
    check('query body in the card', /query \{\s*data\("bills"\)!\s*filter kwh > 400\s*derive|query \{/.test(emitted ?? '') && /filter kwh > 400/.test(emitted) && /sort -kwh/.test(emitted) && /take 2/.test(emitted), emitted);

    // 4, builder again, pick x/y, emit a Gribouille plot prose card.
    await ev(`document.querySelector('[data-card-id="${id}"] .databtns button[title^="query builder"]').click()`);
    await d.waitFor(`!!document.querySelector('.dqmenu .dqsrc')`, { label: 'builder reopens' });
    const chartDisabled = await ev(`(() => {
        const b = [...document.querySelectorAll('.dqmenu button')].find((b) => b.textContent === '+ plot card');
        return b?.disabled ?? null;
    })()`);
    check('plot disabled until x picked', chartDisabled === true, String(chartDisabled));
    await ev(`(() => {
        const row = [...document.querySelectorAll('.dqmenu .dqrow')]
            .find((r) => [...r.querySelectorAll('.dqlabel')].some((l) => l.textContent === 'chart'));
        const selects = row.querySelectorAll('select');
        selects[1].value = 'month'; selects[1].dispatchEvent(new Event('change', { bubbles: true }));
        selects[2].value = 'kwh';   selects[2].dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await d.holds(`[...document.querySelectorAll('.dqmenu button')].find((b) => b.textContent === '+ plot card')?.disabled === false`, { timeout: 3000 });
    await ev(`(() => {
        [...document.querySelectorAll('.dqmenu button')].find((b) => b.textContent === '+ plot card').click();
    })()`);
    await d.holds(`__lit.cards.some((k) => k.kind === 'prose' && k.text.includes('gribouille') && k.text.includes('m.bills'))`, { timeout: 5000 });
    const chart = await ev(`(() => {
        const c = __lit.cards.find((k) => k.kind === 'prose' && k.text.includes('gribouille') && k.text.includes('m.bills'));
        return c ? c.text : null;
    })()`);
    check('Gribouille prose chart card emitted', !!chart && /#import "@preview\/gribouille:0\.11\.0": \*/.test(chart) && /data: m\.bills/.test(chart) && /x: "month"/.test(chart) && /y: "kwh"/.test(chart), chart);

    // the emitted query actually compiles: no `live:` status error and
    // no cm-errline on the emitted card's editor.
    // negative check, barrier: a live pass has compiled the emitted card
    await d.holds(`(__lit.liveInfo?.src ?? '').includes('bills_table')`, { timeout: 15000 });
    await d.frames();
    const emittedId = await ev(`__lit.cards.find((k) => k.kind === 'code' && k.text.includes('bills_table'))?.id`);
    const st = await ev(`__lit.status`);
    check('emitted code compiles', typeof st === 'string' && !/^live:/.test(st), String(st).slice(0, 120));
    const errline = await ev(`!!document.querySelector('[data-card-id="${emittedId}"] .cm-errline')`);
    check('no error mark on the card', errline === false);
} finally {
    await d.close().catch(() => {});
    await closeVite();
}
process.exit(ok ? 0 : 1);
