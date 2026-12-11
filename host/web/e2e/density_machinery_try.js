// Adaptive-density machinery: built-in kind contracts, hysteresis,
// progressive detail, and print-medium resolution in a real browser.
// The page is constructed through the document model; geometry changes
// then exercise the same resize path the renderer uses.
// r[verify page.density.resolve] r[verify page.density.hysteresis] r[verify page.density.medium]
process.env.LIT_DEVNET_HUB ??= 'off';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));

async function setW(id, w, h = 220) {
    await ev(`(() => {
        const c = __lit.cards.find((c) => c.id === ${JSON.stringify(id)});
        __lit.doc.setCardRect(c.id, c.x, c.y, ${w}, ${h});
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return true; })()`);
}

async function shape(id) {
    return json(`
        const el = document.querySelector('[data-card-id="' + ${JSON.stringify(id)} + '"]');
        return {
            text: el?.textContent ?? '',
            grid: !!el?.querySelector('.datagrid'),
            sum: !!el?.querySelector('.densitysumtable'),
            token: !!el?.querySelector('.densitytokenface'),
            chart: !!el?.querySelector('.chartview'),
            chartSum: !!el?.querySelector('.chartview.densitysummary'),
            chartToken: !!el?.querySelector('.charttoken'),
            grip: !!el?.querySelector('.chartgrip'),
            file: !!el?.querySelector('iframe.fileview'),
            fileSum: !!el?.querySelector('.densityfilesum'),
            variant: el?.querySelector('[data-density-variant]')?.getAttribute('data-density-variant') ?? null,
            rows: el?.querySelectorAll('.densitysumtable tr').length ?? 0,
        };`);
}

try {
    await d.boot(BASE);
    await d.openPage('zz-density-machinery');
    const ids = await ev(`(() => {
        __lit.doc.addCard(3000, 40, 260, 'paper', 'letter');
        const src = __lit.doc.addCard(40, 80, 650, 'data', 'rows\\ncity,qty\\nalpha,3\\nbeta,5\\ngamma,8\\ndelta,13\\nepsilon,21\\nzeta,34\\neta,55');
        const ch = __lit.doc.addCard(40, 390, 650, 'chart', 'from data("rows")\\nmark line\\nx city\\ny qty\\ntitle quantity by city');
        const fi = __lit.doc.addCard(40, 700, 650, 'file', 'report.pdf\\nfile application/pdf url:adaptive-density/nina-progress-report.pdf');
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return { src, ch, fi };
    })()`);

    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.src}"] .datagrid')`, { timeout: 30000, label: 'wide data grid' });
    let s = await shape(ids.src);
    check('data at full width uses the real grid', s.grid && !s.sum && !s.token, JSON.stringify(s));

    // Hysteresis: full's 520 threshold holds down to 496; 490 crosses it.
    await setW(ids.src, 500);
    s = await shape(ids.src);
    check('data hysteresis keeps full just inside the margin', s.grid && !s.sum, JSON.stringify(s));
    await setW(ids.src, 490);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.src}"] .densitysumtable')`, { timeout: 20000, label: 'data summary form' });
    s = await shape(ids.src);
    check('crossing the margin resolves the summary ontology', s.sum && !s.grid && !s.token, JSON.stringify(s));
    check('the summary is static, not a disabled grid', !s.grid && s.rows > 0 && s.rows < 7, JSON.stringify(s));

    await setW(ids.src, 510);
    s = await shape(ids.src);
    check('growing inside the return margin keeps the summary', s.sum && !s.grid, JSON.stringify(s));
    await setW(ids.src, 550);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.src}"] .datagrid')`, { timeout: 20000, label: 'data full restored' });
    s = await shape(ids.src);
    check('crossing back restores the grid', s.grid && !s.sum, JSON.stringify(s));

    await setW(ids.src, 180, 80);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.src}"] .densitytokenface')`, { timeout: 20000, label: 'data token form' });
    s = await shape(ids.src);
    check('narrow data degrades to a truthful token', s.token && !s.grid && !s.sum && s.text.includes('rows') && s.text.includes('7×2'), JSON.stringify(s));

    // Chart: full keeps the chart face; summary keeps the figure but drops
    // its width grip; token keeps the chart's identity rather than its pixels.
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.ch}"] .chartview')`, { timeout: 30000, label: 'wide chart face' });
    s = await shape(ids.ch);
    check('chart at full width uses the chart face', s.chart && !s.chartToken, JSON.stringify(s));
    await setW(ids.ch, 400, 180);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.ch}"] .chartview.densitysummary')`, { timeout: 20000, label: 'chart summary form' });
    s = await shape(ids.ch);
    check('chart summary keeps the figure but drops interaction chrome', s.chartSum && !s.grip && !s.chartToken, JSON.stringify(s));
    await setW(ids.ch, 180, 70);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.ch}"] .charttoken')`, { timeout: 20000, label: 'chart token form' });
    s = await shape(ids.ch);
    check('narrow chart degrades to title plus mark', s.chartToken && !s.chart && s.text.includes('quantity by city') && s.text.includes('line'), JSON.stringify(s));

    // File: the viewer itself is the expensive/detail-rich form.
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.fi}"] iframe.fileview')`, { timeout: 20000, label: 'wide file viewer' });
    await setW(ids.fi, 400, 170);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.fi}"] .densityfilesum')`, { timeout: 20000, label: 'file summary form' });
    s = await shape(ids.fi);
    check('file summary drops the viewer but keeps identity and type', s.fileSum && !s.file && s.text.includes('report.pdf') && s.text.includes('application/pdf'), JSON.stringify(s));
    await setW(ids.fi, 180, 80);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.fi}"] .filetoken')`, { timeout: 20000, label: 'file token form' });
    s = await shape(ids.fi);
    check('narrow file degrades to the file token', s.token && !s.fileSum && s.text.includes('report.pdf'), JSON.stringify(s));

    // Print: built-in contracts resolve again on the clone with print
    // capabilities. Geometry is unchanged, so the variant is unchanged;
    // interaction is what flips false.
    await setW(ids.src, 650, 220);
    const pr = await json(`
        window.print = () => {};
        await __lit.printPage();
        await new Promise(r => setTimeout(r, 700));
        const ps = document.getElementById('print-sheet');
        const rows = ps ? [...ps.querySelectorAll('.card[data-density-medium]')].map((el) => ({
            medium: el.dataset.densityMedium,
            interactive: el.dataset.densityInteractive,
            variant: el.dataset.densityVariant,
            text: el.textContent ?? '',
        })) : [];
        return rows;`);
    check('print clone carries print-medium density audits', pr.length >= 3 && pr.every((r) => r.medium === 'print' && r.interactive === 'false'), JSON.stringify(pr));
    check('print keeps the same geometric ontology rather than degrading by medium', pr.some((r) => r.variant === 'full'), JSON.stringify(pr));
} catch (e) {
    console.error(e?.stack ?? e);
    ok = false;
} finally {
    for (const e of d.consoleErrors) console.log('console.error:', e);
    await d.close();
    await close();
}
console.log(ok ? 'density machinery: all passed' : 'density machinery: FAILED');
process.exit(ok ? 0 : 1);
