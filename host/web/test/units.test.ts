// node test/units.test.ts. The editor's unit list matches the compiler's,
// and constants with unit suffixes still scrub/perturb.
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { UNIT_NAMES, unitSuffix } from '../src/units.ts';
import { numericConsts, withConst, nudged } from '../src/deps.ts';
import { cacheSealed } from '../src/tablekit.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const rust = readFileSync(join(web, '../../lina/crates/shared/src/units.rs'), 'utf8');
const fn = rust.slice(rust.indexOf('pub fn lookup'), rust.indexOf('pub fn parse'));
const names = new Set([...fn.matchAll(/^\s*"([A-Za-z]+)" =>/gm)].map((m) => m[1]));
const missing = [...names].filter((n) => !UNIT_NAMES.has(n));
const extra = [...UNIT_NAMES].filter((n) => !names.has(n));
check('units.ts lists every unit lookup() knows', missing.length === 0, `missing ${missing.join(',')}`);
check('units.ts lists nothing lookup() doesn\'t', extra.length === 0, `extra ${extra.join(',')}`);

check('suffix: kW', unitSuffix('kW + 1') === 2);
check('suffix: compound', unitSuffix('usd/kWh)') === 7 && unitSuffix('m/s^2 ') === 5);
check('suffix: slash then variable stays division', unitSuffix('W/x') === 1);
check('suffix: not a unit', unitSuffix('kWhx') === 0 && unitSuffix('x') === 0);
// `unit tile;` decls: the doc's own names join the suffix scan
const custom = new Set(['tile']);
check('suffix: declared custom unit', unitSuffix('tile + 1', custom) === 4);
check('suffix: custom in compound', unitSuffix('tile/s ', custom) === 6);
check('suffix: undeclared name stays a variable', unitSuffix('tile + 1') === 0);

const src = 'const LOAD = 25.0kW\nconst PRICE = 0.14usd/kWh   // tariff\nconst N = 3\nconst PLAIN = 2.5\n';
const cs = numericConsts(src);
check('finds united consts', cs.map((c) => c.name).join() === 'LOAD,PRICE,N,PLAIN', cs.map((c) => c.name).join());
check('keeps the unit', cs[0].unit === 'kW' && cs[1].unit === 'usd/kWh' && cs[2].unit === undefined);
check('values are the numbers as written', cs[0].value === 25 && cs[1].value === 0.14);
const bumped = withConst(src, cs[0], nudged(cs[0]))!;
check('nudging a united const keeps its unit', bumped.includes('const LOAD = 31.25kW'), bumped.split('\n')[0]);
check('…including compound units', withConst(src, cs[1], 0.2)!.includes('const PRICE = 0.2usd/kWh'));

// data headers: `kwh (kWh)` / `kwh:kWh` name a unit; the frame keeps the bare column
import { unitHeader, dataSource } from '../src/datakit.ts';
const uh = unitHeader('month,kwh (kWh),price:usd/kWh,note\njan,1,2,x\n');
check('unit headers are stripped from the frame', uh.csv === 'month,kwh,price,note\njan,1,2,x\n', uh.csv);
check('…and reported', JSON.stringify(uh.units) === JSON.stringify([{ col: 'kwh', unit: 'kWh' }, { col: 'price', unit: 'usd/kWh' }]));
check('a non-unit paren is left alone', unitHeader('a (see note),b\n1,2').units.length === 0);
const gen = dataSource([{ id: '1', kind: 'data', text: 'load\nmonth,kwh (kWh)\njan,7400' }], '');
check('typed accessor generated', gen.includes('fn load_kwh() -> [kWh]!') && gen.includes('pull_as("kwh", "kWh")'), gen.split('\n').slice(-5).join('|'));
check('a page function of that name wins', !dataSource([{ id: '1', kind: 'data', text: 'load\nmonth,kwh (kWh)\njan,7400' }], 'fn load_kwh() -> int { 1 }').includes('fn load_kwh() -> [kWh]!'));
const token = 'blob:' + 'a'.repeat(64);
cacheSealed(token, ['4', '5']);
// r[verify data.table.enum]
const ENUM_PAGE = '#[ts(string_union, snake_case)]\nenum Status { Open, Done }\n';
const todo = 'todo\nitem,state: Status,maybe: Status?,load (kWh)\nmop,open,,3';
const eg = dataSource([{ id: '3', kind: 'data', text: todo }], ENUM_PAGE);
check('an enum column header leaves the plain name in the csv', eg.includes(String.raw`return "item,state,maybe,load\nmop,open,,3"`), eg);
check('`col: Status` reads each cell through Status::parse', eg.includes('fn todo_state() -> [Status]! {\n    enum_column(__card_data("todo")!.pull("state")!, |s| Status::parse(s), "data card `todo`, column `state: Status`")?\n}'), eg);
check('`col: Status?` lets a blank cell be null', eg.includes('fn todo_maybe() -> [Status?]! {\n    enum_column_opt('), eg);
check('a unit column next to them keeps pull_as', eg.includes('pull_as("load", "kWh")'), eg);
check('`Status` the page does not declare is no enum accessor', !dataSource([{ id: '3', kind: 'data', text: todo }], '').includes('enum_column'));

const sealed = dataSource([{ id: '2', kind: 'data', text: `timings\nseg ${token} 2\n12s\n6` }], '__card_data_raw("timings")');
check('a sealed single-column table keeps its name after hydration', sealed.includes('if name == "timings"'));
check('hydration keeps the numeric-looking header out of the rows', sealed.includes(String.raw`return "c12s\n4\n5\n6"`));
check('the raw accessor keeps the original header without segment markers', sealed.includes(String.raw`return "12s\n4\n5\n6"`));

process.exit(failed ? 1 : 0);
