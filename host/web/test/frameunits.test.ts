// node test/frameunits.test.ts. A query's derived columns carry the unit
// their arithmetic computes: `derive cost = want * price` over `lb` and
// `usd/lb` columns makes `cost` `usd`, `sum(cost)` keeps it, `count` drops
// one — and the printed table's units row writes `usd` as `$`, the way the
// data card spells it.
// r[verify data.table.units]
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { exprDim, queryUnitTables, renderDim, shownUnit } from '../src/frameunits.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};
const eq = (name: string, a: unknown, b: unknown) =>
    check(name, JSON.stringify(a) === JSON.stringify(b), `${JSON.stringify(a)} ≠ ${JSON.stringify(b)}`);

// ------------------------------------------------------------- exprDim
const cols = new Map<string, string | null>([
    ['want', 'lb'],
    ['qty', 'lb'],
    ['price', 'usd/lb'],
    ['customer', null],
]);
const dim = (e: string) => {
    const d = exprDim(e, cols);
    return d instanceof Map ? renderDim(d) : d;
};
eq('a product joins units', dim('want * price'), 'usd');
eq('a scalar scales, not joins', dim('want * 1.1'), 'lb');
eq('division divides', dim('price / qty'), 'usd/lb^2');
eq('sum keeps the arg', dim('sum(want * price)'), 'usd');
eq('count drops the unit', dim('count()'), 'plain');
eq('a unit clash types nothing', dim('want + price'), 'any');
eq('an unknown fn types nothing', dim('to_lower(customer)'), 'any');
eq('if/else on a match', dim('if want > 1lb { want } else { qty }'), 'lb');
eq('if/else on a clash', dim('if want > 1lb { want } else { price }'), 'any');
eq('a written unit literal', dim('want * 2usd'), 'lb*usd');
eq('an outside value stays unknown', dim('want * $tip'), 'lb');

// ------------------------------------------------------- queryUnitTables
const tables = new Map<string, Map<string, string | null>>([
    ['stock', new Map([['item', null], ['qty', 'lb'], ['price', 'usd/lb']])],
    ['orders', new Map([['customer', null], ['item', null], ['want', 'lb']])],
]);
const src = `let short = query {
    orders
    join stock item
    filter want > qty
    select customer, item, want, qty
}
let bills = query {
    orders
    join stock item
    derive cost = want * price
    group customer { aggregate { total = sum(cost) } }
    sort -total
}
let s = data("stock")
`;
const q = queryUnitTables(src, tables);
eq('join+select keep declared units', [...q.get('short')!], [
    ['customer', null],
    ['item', null],
    ['want', 'lb'],
    ['qty', 'lb'],
]);
eq('derive+aggregate propagate', [...q.get('bills')!], [
    ['customer', null],
    ['total', 'usd'],
]);
eq('a data() binding takes the card units', [...q.get('s')!], [
    ['item', null],
    ['qty', 'lb'],
    ['price', 'usd/lb'],
]);
eq('usd writes as $', shownUnit('usd'), '$');
eq('usd/lb writes as $/lb', shownUnit('usd/lb'), '$/lb');

// --------------------------------------------------- the printed table
// The pipeline end to end: a chapter whose frame echoes a derived column,
// and the body.typ's units row shows $ under it, not f64.
const out = mkdtempSync(join(tmpdir(), 'frameunits-'));
execFileSync('node', ['scripts/print-chapter.ts', 'test/fixtures/frame-units.memex', out, '--no-compile'], {
    cwd: web,
    stdio: 'pipe',
});
const typ = readFileSync(join(out, 'frame-units.body.typ'), 'utf8');
check('declared unit headers print', typ.includes('#data-card([stock], ([item], [qty(lb)], [price(\\$/lb)],), (), ('), typ.slice(0, 600));
check(
    'echoed frame: declared units, $ spelling',
    typ.includes('#data-card("s", ("item", "qty", "price",), ("str", "lb", "$/lb",),'),
    typ.match(/#data-card\("s".*/)?.[0] ?? typ.slice(0, 800),
);
check(
    'derived column prints its unit, not f64',
    typ.includes('#data-card("bills", ("customer", "total",), ("str", "$",),'),
    typ.match(/#data-card\("bills".*/)?.[0] ?? typ.slice(0, 800),
);
if (failed) process.exit(1);
