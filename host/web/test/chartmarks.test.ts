// node test/chartmarks.test.ts. The four prim-path marks — waterfall,
// gantt, dumbbell, heatmap — run end to end through the real eval:
// chart cards → chartFns' generated source → liveDrawsSource scenes →
// primsToSvg. A scene with an error or too few nodes fails.
// r[verify chart.waterfall] r[verify chart.gantt]
// r[verify chart.dumbbell] r[verify chart.heatmap] r[verify chart.marks]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { web } from '../scripts/pagesrc.ts';
import { chartFns, type Cardish } from '../src/datakit.ts';
import { primsToSvg } from '../src/chartsvg.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// `from` takes a single-line expr, so each table arrives through a fn.
const helpers = `
fn steps() -> DataFrame {
    table {
        step      delta    kind
        "q1"      120.0    "step"
        "q2"      -40.0    "step"
        "q3"      60.0     "step"
        "year"    140.0    "total"
    }
}
fn tasks() -> DataFrame {
    table {
        task      start    end      done    phase
        "design"  0.0      40.0     1.0     "plan"
        "build"   30.0     90.0     0.6     "work"
        "test"    80.0     100.0    0.2     "work"
    }
}
fn pairs() -> DataFrame {
    table {
        grp       low    high
        "a"       2.0    7.0
        "b"       4.0    5.0
        "c"       1.0    9.0
    }
}
fn cells() -> DataFrame {
    table {
        day       hour   val
        "mon"     9.0    3.0
        "mon"     17.0   8.0
        "tue"     9.0    5.0
        "wed"     13.0   9.0
    }
}
`;

const cards: Cardish[] = [
    { id: 'w', kind: 'chart', text: 'from steps()\nmark waterfall\nx step\ny delta\ncolor kind' },
    { id: 'g', kind: 'chart', text: 'from tasks()\nmark gantt\nx task\nlo start\nhi end\ny done\ncolor phase' },
    { id: 'd', kind: 'chart', text: 'from pairs()\nmark dumbbell\nx grp\nlo low\nhi high' },
    { id: 'h', kind: 'chart', text: 'from cells()\nmark heatmap\nx hour\ny day\ncolor val' },
];
const kit = readFileSync(join(web, 'lessons/chart-kit.lina'), 'utf8');
const src = helpers + kit + chartFns(cards).map((f) => f.src).join('\n\n');

const page = new PageHandle();
const live = JSON.parse(page.liveDrawsSource(src));
check('page compiles', !live.compileError, String(live.compileError).split('\n')[0]);
check('four chart scenes', (live.scenes ?? []).filter((s: any) => s.name.startsWith('show_chart')).length === 4,
    (live.scenes ?? []).map((s: any) => s.name).join(','));

for (const [i, want] of ['waterfall', 'gantt', 'dumbbell', 'heatmap'].entries()) {
    const sc = (live.scenes ?? []).find((s: any) => s.name === `show_chart_${i}`);
    check(`${want}: scene exists`, !!sc);
    if (!sc) continue;
    check(`${want}: draws without error`, !sc.error, String(sc.error).split('\n')[0]);
    const kinds = new Set((sc.prims ?? []).map((p: any) => p.kind));
    check(`${want}: emits mark nodes`, (sc.prims ?? []).length > 12 && (kinds.has('rect') || kinds.has('path')),
        `${(sc.prims ?? []).length} prims, kinds ${[...kinds].join(',')}`);
    const { svg } = primsToSvg(sc.prims, 1200);
    check(`${want}: renders to svg`, /<svg/.test(svg) && /<rect|<path/.test(svg), svg.slice(0, 120));
    if (process.env.CHART_SVG_DUMP) {
        const { writeFileSync } = await import('node:fs');
        writeFileSync(`/tmp/chart_${want}.svg`, svg);
    }
}

// — the band-without-y fix rides the same path —
const bandSrc = helpers + kit + `
fn runs() -> DataFrame {
    table {
        t      low    high
        0.0    2.0    7.0
        1.0    4.0    5.0
        2.0    1.0    9.0
    }
}
` + chartFns([
    { id: 'b', kind: 'chart', text: 'from runs()\nmark band\nx t\nlo low\nhi high' },
]).map((f) => f.src).join('\n\n');
const band = JSON.parse(page.liveDrawsSource(bandSrc));
const bsc = (band.scenes ?? []).find((s: any) => s.name === 'show_chart_0');
check('band without y draws', bsc && !bsc.error && (bsc.prims ?? []).length > 0,
    String(bsc?.error ?? 'no scene').split('\n')[0]);

console.log(failed ? `${failed} failed` : 'all ok');
process.exitCode = failed ? 1 : 0;
