// node test/tablekit.test.ts. A `data` card typed as a table: rows in any
// of the usual shapes, header units, question lines lowered to Nina, and the
// real wasm answering each question at its line.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { web } from '../scripts/pagesrc.ts';
import { parseTable, tableCsv, tableSource, lowerAsk, ninaUnit, groupedAnswer, cacheSealed, withSealedText } from '../src/tablekit.ts';
import { dataName, dataCsv, dataWithCsv } from '../src/datakit.ts';
import { assembleSource } from '../src/assemble.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};
const eq = (name: string, got: unknown, want: unknown) =>
    check(name, JSON.stringify(got) === JSON.stringify(want), `got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);

// ---- parsing ---------------------------------------------------------
// r[verify data.table.format]
const pantry = `pantry
food    qty (lb)  price ($/lb)  kind
rice    12        1.10          grain
beans   8         1.40          bean
oats    3         0.90          grain

value = qty * price
sum(qty)
sum(value) by kind
food where qty < 5lb
count(qty < 10lb)
avg(price)
sum(qty * price)
sum(qty * price) where kind == "grain"
sum(qty where kind == "grain")
count(food where qty < 10lb)`;
const m = parseTable(pantry);
eq('name line', [m.name, m.nameLine], ['pantry', true]);
eq('cols', m.cols.map((c) => [c.name, c.unit]), [['food', null], ['qty', 'lb'], ['price', 'usd/lb'], ['kind', null]]);
eq('rows', m.rows.length, 3);
eq('asks', m.asks.map((a) => a.line), [6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
eq('csv', tableCsv(m).split('\n')[0], 'food,qty (lb),price (usd/lb),kind');
eq('csv cells', tableCsv(m).split('\n')[1], 'rice,12,1.10,grain');
eq('CSV preserves numeric-prefix generator ids',
    dataCsv('generators\nid,mw\n1GT1,198.9\n1GT2,198.9\n2ST,317.1'),
    'id,mw\n1GT1,198.9\n1GT2,198.9\n2ST,317.1');

// no name line: the first line is the header
const bare = parseTable('food qty\nrice 12\nbeans 8');
eq('unnamed', [bare.name, bare.nameLine, bare.cols.map((c) => c.name), bare.rows], ['', false, ['food', 'qty'], [['rice', '12'], ['beans', '8']]]);
eq('dataName unnamed', dataName('food qty\nrice 12'), '');
eq('dataName named csv', dataName('sun\nmonth,kwh (kWh)\njan,420'), 'sun');
eq('legacy csv unchanged', dataCsv('sun\nmonth,kwh (kWh)\njan,420'), 'month,kwh (kWh)\njan,420');
eq('tabs', parseTable('a\tb\n1\t2').cols.map((c) => c.name), ['a', 'b']);
eq('quoted space', parseTable('food qty\n"brown rice" 4').rows[0], ['brown rice', '4']);
eq('wide columns keep spaces', parseTable('item name   qty\nbrown rice  4').rows[0], ['brown rice', '4']);
eq('header words become names', parseTable('Unit Price,On Hand\n1,2').cols.map((c) => c.name), ['Unit_Price', 'On_Hand']);
eq('$ is usd', ninaUnit('$'), 'usd');
eq('not a unit', ninaUnit('pieces'), null);
// a grid edit rewrites the rows and keeps the questions
eq('grid write keeps asks', dataWithCsv('food qty\nrice 12\n\nsum(qty)', 'food,qty\nrice,13'), 'food,qty\nrice,13\n\nsum(qty)');
eq('grid write keeps name', dataWithCsv('p\nfood,qty\nrice,12', 'food,qty\nrice,1'), 'p\nfood,qty\nrice,1');

// a grouped answer splits into table rows in the echo's order, keys with
// spaces and commas included
eq('grouped rows', groupedAnswer('{grain: 15.9, bean: 11.2} usd', ['bean', 'grain']), { rows: [['grain', '15.9'], ['bean', '11.2']], unit: 'usd' });
eq('grouped odd keys', groupedAnswer('{brown rice, long: 15, bean: 8}', ['bean', 'brown rice, long']), { rows: [['brown rice, long', '15'], ['bean', '8']], unit: '' });
eq('not grouped', groupedAnswer('23 lb', ['x']), null);

// ---- lowering --------------------------------------------------------
// r[verify data.table.asks]
const store = new Map([['qty', '__tb0_qty'], ['price', '__tb0_price'], ['food', '__tb0_food']]);
eq('sum of a column', lowerAsk('sum(qty)', store, '__tb0_rows'), { kind: 'ask', expr: 'sum(__tb0_qty)' });
eq('per-row product', lowerAsk('sum(qty * price)', store, '__tb0_rows'), {
    kind: 'ask',
    expr: 'sum((for __i in __tb0_rows collect { let qty = __tb0_qty[__i]; let price = __tb0_price[__i]; qty * price }))',
});
check('where filters rows', (lowerAsk('food where qty < 5lb', store, '__tb0_rows') as { expr: string }).expr.includes('.filter('));
eq('by needs an aggregate', lowerAsk('qty by food', store, '__tb0_rows').kind, 'err');
eq('avg gains its bang', lowerAsk('avg(price)', store, '__tb0_rows'), { kind: 'ask', expr: 'avg(__tb0_price)!' });

// ---- the real engine answers each line ------------------------------
// r[verify data.table.columns] r[verify data.table.asks]
function answers(cards: { id: string; kind: string; text: string }[], own = '') {
    const ts = tableSource(cards, own);
    const { src } = assembleSource(cards, own, () => null);
    const rep = JSON.parse(new PageHandle().liveDrawsSource(src));
    if (rep.compileError) return { error: rep.compileError as string, byAsk: {} as Record<number, string> };
    // `assembleSource` prepends page/DataCard preamble; map ask sites
    // through the table block's offset in the assembled source.
    const blockStart = ts.src
        ? src.split('\n').indexOf(ts.src.split('\n')[0])
        : 0;
    const byAsk: Record<number, string> = {};
    for (const e of rep.echoes ?? []) {
        const a = ts.asks.find((x) => blockStart + x.line + 1 === e.line);
        if (a) byAsk[a.askLine] = e.text;
    }
    return { error: null, byAsk, echoes: rep.echoes };
}
const run = answers([{ id: 'c1', kind: 'data', text: pantry }]);
check('compiles', !run.error, run.error ?? '');
const sparseCompatible = assembleSource([{ id: 't', kind: 'data', text: 'timings\nname,elapsed (s)\nA,\nB,500ms' }],
    'check __tb0_elapsed[0] == null;\ncheck (__tb0_elapsed[1] ?? 0s).to("s") == 0.5;', () => null);
const sparseChecks = JSON.parse(new PageHandle().runChecksSource(sparseCompatible.src));
eq('sparse seconds column accepts milliseconds', sparseChecks.results?.map((r: { ok: boolean }) => r.ok), [true, true]);
const sparseIncompatible = answers([{ id: 't', kind: 'data', text: 'timings\nname,elapsed (s)\nA,\nB,12usd' }]);
check('sparse seconds column rejects dollars', /declared type doesn't match/.test(sparseIncompatible.error ?? ''), sparseIncompatible.error ?? 'unexpectedly compiled');
eq('calculated column', run.byAsk[6], '[13.2, 11.2, 2.7] usd');
eq('sum(qty)', run.byAsk[7], '23 lb');
eq('sum by kind', run.byAsk[8], '{grain: 15.9, bean: 11.2} usd');
eq('where', run.byAsk[9], '["oats"]');
eq('count of a condition', run.byAsk[10], '2');
eq('avg', run.byAsk[11], '1.13333333333 usd/lb');
eq('sum of a product', run.byAsk[12], '27.1 usd');
eq('aggregate over filtered rows', run.byAsk[13], '15.9 usd');
// r[verify data.table.asks]
eq('a where inside an aggregate (SUMIF)', run.byAsk[14], '15 lb');
eq('a where inside count', run.byAsk[15], '2');
check('a where inside an aggregate filters', (lowerAsk('sum(qty where kind == "grain")', store, '__tb0_rows') as { expr: string }).expr.includes('.filter('));

// columns are bare names for the page's code cards
const withCode = answers([{ id: 'c1', kind: 'data', text: 'food qty (lb)\nrice 12\nbeans 8' }], 'sum(qty)\n');
check('code reads a column', JSON.stringify(withCode.echoes ?? []).includes('20 lb'), JSON.stringify(withCode));

// the cells may carry the units when the header does not: the column takes
// the first cell's unit for its declared type, and a same-dimension cell
// converts (57min in an s column). Before the fix this generated
// `[float?] = [4.21s, …]` — a compile error on every such table, which is
// how the spacetime devlog's records card failed to compile.
// r[verify data.table.units]
const cellUnits = answers([{
    id: 'c1',
    kind: 'data',
    text: 'class,median\ncapture,4.21 s\nvoice,9.15 s\nfresh,57 min\nwarm,25 min\n\nsum(median)',
}]);
check('cell-carried units compile', !cellUnits.error, cellUnits.error ?? '');
eq('cell-carried units convert into the column unit', cellUnits.byAsk[6], '4933.36 s');
// a unit-carrying label beside them (`122 steps` — steps is not a unit)
// keeps its own column text without breaking the typed columns
const mixedShape = answers([{
    id: 'c1',
    kind: 'data',
    text: 'class,record,median,runs\ncapture,2.42 s,4.21 s,11\nvoice,9.15 s,9.15 s,1\nfresh,6.5 min,57 min,115\nchrono,122 steps,,2\n\nsum(median)',
}]);
check('spacetime records shape compiles', !mixedShape.error, mixedShape.error ?? '');

// the frame CSV tells the same truth as the typed arrays: the effective
// unit rides the header, a matching cell strips, and a foreign-unit cell
// stays visible text — before the fix `57 min` stripped to the bare wrong
// number `57` whenever no header carried the unit.
// r[verify data.table.units]
const unitsCsv = tableCsv(parseTable('class,median\ncapture,4.21 s\nvoice,9.15 s\nfresh,57 min\nwarm,25 min'));
eq('frame header carries the effective unit', unitsCsv.split('\n')[0], 'class,median (s)');
eq('matching cells strip, foreign stay visible', unitsCsv.split('\n').slice(1).join('|'), 'capture,4.21|voice,9.15|fresh,57 min|warm,25 min');

// a cell may carry its own unit; another dimension is a compile error
// r[verify data.table.units]
const mixed = answers([{ id: 'c1', kind: 'data', text: 'w (lb)\n2kg\n1\n\nsum(w)' }]);
eq('per-value unit converts', mixed.byAsk[4], '5.40924524858 lb'.replace('5.40924524858', '5.4092452437'));
const bad = answers([{ id: 'c1', kind: 'data', text: 'w (lb)\n2usd\n1\n\nsum(w)' }]);
check('wrong dimension fails', !!bad.error, JSON.stringify(bad));

// a widget of the same name keeps the bare name; the column stays reachable
const shadow = tableSource([{ id: 'w', kind: 'widget', text: 'qty\nnumber 0..10 = 3' }, { id: 'c1', kind: 'data', text: 'food qty\nrice 12\n\nsum(qty)' }], '');
check('widget name wins', !/^let qty = /m.test(shadow.src) && shadow.src.includes('sum(__tb0_qty)'), shadow.src);

// a wordy cell keeps the column text and says why
const notes = tableSource([{ id: 'c1', kind: 'data', text: 'food qty\nrice 12\nbeans 12ish\noats 3' }], '').notes;
check('wordy cell noted', notes.some((n) => n.msg.includes('"12ish" isn\'t a number')), JSON.stringify(notes));

// labels that look like quantities (`20b` bytes, `16a` years) beside bare
// numbers keep the column text, with a note; a header unit still converts
const lines = tableSource([{ id: 'c1', kind: 'data', text: 'line,dollars\n8,185\n20b,1020\n24b,43' }], '');
check('mixed labels stay text', /let __tb0_line: \[str\] = \["8", "20b", "24b"\]/.test(lines.src), lines.src.slice(0, 300));
check('mixed labels noted', lines.notes.some((n) => n.msg.includes('"20b" has a unit and row 1 "8" has none')), JSON.stringify(lines.notes));

// 📒/table-store: a store table's `seg` lines are lifted out, so the header
// and tail parse as usual, and a grid edit writes them back untouched.
// r[verify data.store.grammar]
const storeText = `clerk\nseg blob:${'a'.repeat(64)} 500\nseg blob:${'b'.repeat(64)} 500\nid\tby\n1001\t@moose\n1002\t@devon\n\ncount(id)`;
const sm = parseTable(storeText);
eq('store name', sm.name, 'clerk');
eq('store segs', sm.segs.map((g) => g.rows), [500, 500]);
eq('store header', sm.cols.map((c) => c.name), ['id', 'by']);
eq('store tail', sm.rows, [['1001', '@moose'], ['1002', '@devon']]);
eq('store asks', sm.asks.map((q) => q.text), ['count(id)']);
const edited = dataWithCsv(storeText, 'id,by\n1001,@moose\n1002,@georgie');
eq('a grid edit keeps the segments', edited.split('\n').slice(0, 3), ['clerk', `seg blob:${'a'.repeat(64)} 500`, `seg blob:${'b'.repeat(64)} 500`]);
eq('and the asks', edited.endsWith('\n\ncount(id)'), true);
eq('a plain table has no segs', parseTable('p\nfood,qty\nrice,12').segs, []);
eq('a seg-looking row below the header stays a row', parseTable('t\nname,n\nseg blob:aa 2,3').rows.length, 1);

// 📒/table-store phase 4b: once its segments are decoded, a store table's
// question lines and columns see every row, sealed ones first; answers keep
// their line in the card as written.
// r[verify data.store.read]
const segA = `blob:${'c'.repeat(64)}`;
const sealedCard = `ledger\nseg ${segA} 3\nid,qty\n4,40\n5,50\n\nsum(qty)`;
eq('uncached: text unchanged', withSealedText(sealedCard), sealedCard);
cacheSealed(segA, ['1,10', '2,20', '3,30']);
eq('cached: sealed rows after the header', withSealedText(sealedCard).split('\n'), ['ledger', 'id,qty', '1,10', '2,20', '3,30', '4,40', '5,50', '', 'sum(qty)']);
const st = tableSource([{ id: 'L', kind: 'data', text: sealedCard }], '');
check('the table block holds all five rows', /let __tb0_qty: \[int\] = \[10, 20, 30, 40, 50\]/.test(st.src), st.src.slice(0, 300));
eq('the question line keeps its line in the card', st.asks.map((a) => a.askLine), [parseTable(sealedCard).asks[0].line]);
eq('dataCsv over the whole table', dataCsv(withSealedText(sealedCard)).split('\n').length, 6);

console.log(failed ? `${failed} failed` : 'all ok');
process.exit(failed ? 1 : 0);
