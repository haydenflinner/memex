// node test/deps.test.ts. Perturbation-based dependencies on the env
// memo: nudge a constant, re-run the live scenes, see what moved.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { pageSource, web } from '../scripts/pagesrc.ts';
import { DepEngine, knobs, numericConsts, withConst, withDataScale, nudged, movers, deadKnob, diffScenes, structureKey, constString, constValueText, type Prims, type SceneDelta } from '../src/deps.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// --- pure helpers
const s = 'const A = 3\nconst B = 2.5   // x\nconst C = 0.0\nfn f() {}\nconst D = "str"\n';
const cs = numericConsts(s);
check('finds numeric consts only', cs.map((c) => c.name).join() === 'A,B,C', cs.map((c) => c.name).join());
check('int stays int', nudged(cs[0]) === 4 && withConst(s, cs[0], 4)!.includes('const A = 4\n'));
check('float keeps a point', withConst(s, cs[1], 4)!.includes('const B = 4.0   // x'));
check('zero nudges off zero', nudged(cs[2]) === 0.1);
check('unknown const is null', withConst(s, { name: 'Z', value: 1, isInt: true }, 2) === null);

// --- const string/value lookup (the picker's `G_DEEP` resolution)
const palette = [
    'const G_(DEEP, BG, PANEL) = ("#0b1020", "#0f172a", "#1e293b");',
    'const G_(EDGE, MID) = ("#334155", "#475569")   // trailing comment',
    'const G_WHITE = "#ffffff"',
    'const DIM = G_MID',
    'const FIELD_(X, Y, W, H) = (40.0, 40.0, 960.0, 720.0)',
    'const NEST_(A, SUB_(B, C)) = ("#111111", ("#222222", "#333333"))',
    'const WRAP_(P, Q) = (\n    "#abcdef",\n    "#123456",\n)',
].join('\n');
check('destructured const string', constString(palette, 'G_DEEP') === '#0b1020', String(constString(palette, 'G_DEEP')));
check('second destructure line', constString(palette, 'G_MID') === '#475569', String(constString(palette, 'G_MID')));
check('plain string const', constString(palette, 'G_WHITE') === '#ffffff');
check('alias follows to the literal', constString(palette, 'DIM') === '#475569');
check('nested prefix composes', constString(palette, 'NEST_SUB_B') === '#222222' && constString(palette, 'NEST_SUB_C') === '#333333');
check('numeric destructure reads raw', constValueText(palette, 'FIELD_W') === '960.0');
check('non-string const is null', constString(palette, 'FIELD_X') === null);
check('unknown name is null', constString(palette, 'NOPE') === null);
check('multi-line tuple rhs', constString(palette, 'WRAP_Q') === '#123456', String(constString(palette, 'WRAP_Q')));
check('alias cycle is null', constString('const X = Y\nconst Y = X', 'X') === null);

// --- data-card knobs
const arm = (name: string, csv: string) =>
    `    if name == "${name}" {\n        return "${csv.replace(/\n/g, '\\n')}"\n    }`;
const dsrc =
    `use std::polars::*;\n\nfn __card_data_text(name: str) -> str! {\n${arm('t', 'month,kwh,days\njan,7400,31\nfeb,6900,28')}\n${arm('empty', 'a,b\nx,y')}\n    raise "none"\n}`;
const ks = knobs(dsrc);
const names = ks.map((k) => k.name);
check('data card + numeric columns are knobs', names.includes('t') && names.includes('t.kwh') && names.includes('t.days'), names.join());
check('non-numeric column and empty table are not', !names.includes('t.month') && !names.includes('empty'));

const scaled = withDataScale(dsrc, 't', 'kwh', 1.25)!;
check('column scales inside the literal', scaled.includes('jan,9250,31') && scaled.includes('feb,8625,28'), scaled);
const scaledAll = withDataScale(dsrc, 't', null, 2)!;
check('null col scales every numeric column', scaledAll.includes('jan,14800,62'));
check('non-numeric column left alone', scaledAll.includes('month,kwh,days\\njan,14800'));
check('missing card is null', withDataScale(dsrc, 'zz', 'kwh', 2) === null);

// dead knobs skip the probe. A name with no uses can't move anything
check('unused const is dead', deadKnob('const UNUSED = 3\nfn f() -> int { 1 }', ks0('const UNUSED = 3\nfn f() -> int { 1 }').find((k) => k.name === 'UNUSED')!));
check('used const is live', !deadKnob('const USED = 3\nfn f() -> int { USED }', ks0('const USED = 3\nfn f() -> int { USED }').find((k) => k.name === 'USED')!));
check('unused data card is dead', deadKnob(dsrc, ks.find((k) => k.name === 't')!));
check('referenced data card is live', !deadKnob(dsrc + '\nfn go() -> DataFrame! { data("t")! }', ks.find((k) => k.name === 't')!));
function ks0(x: string) { return knobs(x); }

// structureKey ignores values. Const literals and table cards alike
check('data values are not structure', structureKey(dsrc) === structureKey(dsrc.replace('7400', '1')));
check('table shape is structure', structureKey(dsrc) !== structureKey(dsrc.replace('jan,7400,31\\nfeb', 'jan,7400,31')));

// --- prim matching: an inserted prim doesn't relight its neighbors
const base = new Map([['s', [{ kind: 'rect', x: 0, y: 0 }, { kind: 'rect', x: 40, y: 0 }, { kind: 'text', x: 5, y: 5, text: 'a' }]]]);
const next = new Map([['s', [{ kind: 'rect', x: -10, y: 0 }, { kind: 'rect', x: 0, y: 0 }, { kind: 'rect', x: 40, y: 0 }, { kind: 'text', x: 5, y: 5, text: 'a' }]]]);
const dd = diffScenes(base, next).get('s')!;
check('insertion lights only the new prim', dd.elems.size === 1 && dd.elems.has(0) && dd.elems.get(0) === 1, JSON.stringify([...dd.elems]));
const moved = new Map([['s', [{ kind: 'rect', x: 0, y: 0 }, { kind: 'rect', x: 44, y: 0 }, { kind: 'text', x: 5, y: 5, text: 'a' }]]]);
const dm = diffScenes(base, moved).get('s')!;
check('a move still lands on the right element', dm.elems.size === 1 && dm.elems.has(1));
const shrunk = new Map([['s', [{ kind: 'rect', x: 0, y: 0 }, { kind: 'text', x: 5, y: 5, text: 'a' }]]]);
const ds = diffScenes(base, shrunk).get('s')!;
check('deletions count toward the score', ds.elems.size === 0 && ds.score === 1);

// --- the memo
const page = new PageHandle();
const src = pageSource(join(web, 'lessons/env/factory.memex'));
const run = async (q: string) => {
    const r = JSON.parse(page.liveProbeSource(q));
    if (r.compileError) return null;
    const out = new Map<string, Prims>((r.scenes ?? []).map((sc: any) => [sc.name, sc.prims]));
    for (const n of r.envDrawAuto ?? []) if (r.envDraw?.[n]) out.set(n, r.envDraw[n]);
    return out;
};
const eng = new DepEngine(src, run);
check('memo has the const knobs', ['GRANT', 'SOLAR_KW', 'BUDGET', 'MC_RUNS'].every((k) => eng.knobs.some((c) => c.name === k)));
check('memo has the data knobs', ['baseline', 'baseline.kwh', 'sun', 'sun.days', 'sun.psh'].every((k) => eng.knobs.some((c) => c.name === k)), eng.knobs.map((k) => k.name).join());

const rows = new Map<string, Map<string, SceneDelta>>();
await eng.all((n, r) => rows.set(n, r));
check('every knob was probed', rows.size === eng.knobs.length, `${rows.size}/${eng.knobs.length}`);

const moves = (k: string, scene: string) => rows.get(k)?.has(scene) ?? false;
// chart 0 draws the metered baseline table: no *const* touches it, but
// the table itself is a knob. Nudging `kwh` redraws every bar
{
    const mv = movers(rows, 'show_baseline_chart');
    check('baseline chart moves with its table', mv.length > 0 && mv.every((m) => m.name.startsWith('baseline')), mv.map((m) => m.name).join());
    check('the kwh column alone does it', moves('baseline.kwh', 'show_baseline_chart'));
}
check('sun profile feeds the solar model', moves('sun.psh', 'show_monthly_chart') || moves('sun.psh', 'show_savings_chart') || (rows.get('sun.psh')?.size ?? 0) > 0);
check('GRANT moves the payback band', moves('GRANT', 'show_payback_chart'));
check('GRANT moves the scorecard', moves('GRANT', 'score'));
check('SOLAR_KW moves the monthly chart', moves('SOLAR_KW', 'show_monthly_chart'));
check('BULBS_TOTAL only touches the lamps check', !moves('BULBS_TOTAL', 'show_payback_chart') && moves('BULBS_TOTAL', 'score'));
check('MC_RUNS reshapes the histogram', moves('MC_RUNS', 'show_hist_chart'));
check('PAYBACK_MAX moves the histogram rule but not the savings chart', moves('PAYBACK_MAX', 'show_hist_chart') && !moves('PAYBACK_MAX', 'show_savings_chart'));
const top = movers(rows, 'show_payback_chart').slice(0, 15).map((m) => m.name);
check('payback curve is driven by the money knobs', ['GRANT', 'SOLAR_W_COST', 'KWH_PRICE'].every((k) => top.includes(k)), top.join());

// element-level: a single bar of the tornado / one hist bin
const g = rows.get('GRANT')!.get('show_payback_chart')!;
check('element deltas are per prim', g.elems.size > 0 && g.elems.size <= 200 && g.score > 0);

process.exit(failed ? 1 : 0);
